//! Seerr: the catalogue of titles (it passes TMDB's data on) and media
//! requests. The app signs in with the user's Jellyfin account and keeps only
//! the session cookie, in the keyring. Seerr's API key is an admin key and is
//! never used here.

pub mod api;
pub mod commands;
pub mod parse;

use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};
use tokio::sync::{Mutex, RwLock, Semaphore};
use url::Url;

use crate::error::{AppError, Result};
use crate::jellyfin::JellyfinClient;
use crate::secrets;
use crate::state::AppState;

/// Permission bits (Seerr's `Permission` enum).
const ADMIN: u64 = 2;
const MANAGE_REQUESTS: u64 = 16;
const REQUEST: u64 = 32;
const REQUEST_ADVANCED: u64 = 8192;
const REQUEST_MOVIE: u64 = 262_144;
const REQUEST_TV: u64 = 524_288;

/// Requests in flight at once: Seerr's public address allows 10 a second.
const PARALLEL: usize = 4;
/// After a failed connection, don't try again (and don't sign in) for this long.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// The Seerr account signed in.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct User {
    pub id: i64,
    pub permissions: u64,
}

impl User {
    fn has(self, bits: u64) -> bool {
        self.permissions & (ADMIN | bits) != 0
    }

    pub fn can_request(self, media_type: &str) -> bool {
        self.has(REQUEST | if media_type == "movie" { REQUEST_MOVIE } else { REQUEST_TV })
    }

    /// May pick the server, quality profile and folder of a request.
    pub fn can_choose_options(self) -> bool {
        self.has(MANAGE_REQUESTS | REQUEST_ADVANCED)
    }

    fn parse(v: &Value) -> Option<Self> {
        Some(Self { id: v.get("id")?.as_i64()?, permissions: v.get("permissions")?.as_u64()? })
    }
}

/// Why there is no Seerr to talk to.
#[derive(Debug, Clone, PartialEq)]
pub enum Unavailable {
    /// Turned off in Settings.
    Off,
    /// No default address for this Jellyfin URL, and none typed.
    NoUrl,
    Unreachable(String),
    /// Quick Connect didn't work: the Jellyfin password is needed once.
    Password(String),
}

impl Unavailable {
    pub fn message(&self) -> String {
        match self {
            Self::Off => "Requests are turned off in Settings".into(),
            Self::NoUrl => "Set the requests (Seerr) address in Settings".into(),
            Self::Unreachable(e) => format!("Seerr: {e}"),
            Self::Password(_) => "Sign in to Seerr in Settings with your Jellyfin password".into(),
        }
    }
}

impl From<Unavailable> for AppError {
    fn from(u: Unavailable) -> Self {
        AppError::Other(u.message())
    }
}

/// `https://requests.<registrable domain of the Jellyfin URL>`. `None` for
/// plain http, IP addresses and hosts without a public suffix: the Jellyfin
/// sign-in must never go to a domain that isn't the server owner's, so the
/// public suffix list decides (`a.duckdns.org` is its own domain).
pub fn default_url(jellyfin_url: &str) -> Option<String> {
    let url = Url::parse(jellyfin_url).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let url::Host::Domain(host) = url.host()? else { return None };
    let host = host.trim_end_matches('.');
    let domain = psl::domain(host.as_bytes())?;
    if !domain.suffix().is_known() {
        return None;
    }
    let domain = std::str::from_utf8(domain.as_bytes()).ok()?;
    Some(format!("https://requests.{domain}"))
}

/// A typed address: `https://` unless it says otherwise, no trailing slash.
pub fn normalize_url(raw: &str) -> Result<String> {
    let raw = raw.trim().trim_end_matches('/');
    let with_scheme = if raw.contains("://") { raw.to_owned() } else { format!("https://{raw}") };
    let url = Url::parse(&with_scheme).map_err(|e| AppError::BadUrl(e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(AppError::BadUrl(raw.to_owned()));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// The address to use. `custom`: unset = the default, empty = off.
pub fn effective_url(custom: Option<&str>, jellyfin_url: &str) -> std::result::Result<String, Unavailable> {
    match custom {
        Some("") => Err(Unavailable::Off),
        Some(u) => Ok(u.to_owned()),
        None => default_url(jellyfin_url).ok_or(Unavailable::NoUrl),
    }
}

/// No redirects: a redirected sign-in would send the password elsewhere.
fn http() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("JellyRust/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .build()?)
}

struct Reply {
    status: StatusCode,
    body: Value,
    cookie: Option<String>,
}

/// One call, no retries.
async fn call(
    http: &reqwest::Client,
    method: Method,
    url: String,
    cookie: Option<&str>,
    body: Option<&Value>,
) -> Result<Reply> {
    let mut req = http.request(method, url);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    if let Some(b) = body {
        req = req.json(b);
    }
    let res = req.send().await?;
    let status = res.status();
    let cookie = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("connect.sid="))
        .and_then(|v| v.split(';').next())
        .map(str::to_owned);
    let body = res.json().await.unwrap_or(Value::Null);
    Ok(Reply { status, body, cookie })
}

/// Seerr's error text, or the status.
fn error_of(status: StatusCode, body: &Value) -> AppError {
    let message = body.get("message").or_else(|| body.get("error")).and_then(Value::as_str);
    match (status, message) {
        (StatusCode::TOO_MANY_REQUESTS, _) => AppError::Other("Seerr: too many attempts, wait a minute".into()),
        (_, Some(m)) => AppError::Other(format!("Seerr: {m}")),
        (s, None) => AppError::Other(format!("Seerr error {s}")),
    }
}

fn signed_in(reply: Reply) -> Result<(String, User)> {
    if !reply.status.is_success() {
        return Err(error_of(reply.status, &reply.body));
    }
    let cookie = reply.cookie.ok_or_else(|| AppError::Other("Seerr sent no session".into()))?;
    let user = User::parse(&reply.body).ok_or_else(|| AppError::Other("unexpected Seerr answer".into()))?;
    Ok((cookie, user))
}

/// Seerr starts a Quick Connect on Jellyfin, this app (already signed in
/// there) approves its code, and Seerr signs the user in.
pub async fn quick_connect(http: &reqwest::Client, base: &str, jellyfin: &JellyfinClient) -> Result<(String, User)> {
    let url = |p: &str| format!("{base}/api/v1/auth/jellyfin/quickconnect/{p}");
    let started = call(http, Method::POST, url("initiate"), None, None).await?;
    if !started.status.is_success() {
        return Err(error_of(started.status, &started.body));
    }
    let field = |k: &str| started.body.get(k).and_then(Value::as_str);
    let (Some(code), Some(secret)) = (field("code"), field("secret")) else {
        return Err(AppError::Other("unexpected Seerr answer".into()));
    };
    jellyfin.quick_connect_authorize(code).await?;
    let done = call(http, Method::POST, url("authenticate"), None, Some(&json!({ "secret": secret }))).await?;
    signed_in(done)
}

async fn password_sign_in(http: &reqwest::Client, base: &str, username: &str, password: &str) -> Result<(String, User)> {
    let body = json!({ "username": username, "password": password });
    signed_in(call(http, Method::POST, format!("{base}/api/v1/auth/jellyfin"), None, Some(&body)).await?)
}

/// A signed-in connection.
pub struct Seerr {
    http: reqwest::Client,
    pub base: String,
    jellyfin: JellyfinClient,
    /// Keyring entry of the session cookie.
    account: String,
    session: RwLock<(String, User)>,
    /// Held while signing in again; the time it last failed.
    renewing: Mutex<Option<Instant>>,
    limit: Semaphore,
}

fn cookie_account(user_id: &str, base: &str) -> String {
    format!("seerr:{user_id}@{base}")
}

impl Seerr {
    pub async fn user(&self) -> User {
        self.session.read().await.1
    }

    /// Whether Seerr still knows this session; picks up changed permissions.
    async fn alive(&self, cookie: &str) -> Result<bool> {
        let url = format!("{}/api/v1/auth/me", self.base);
        let me = call(&self.http, Method::GET, url, Some(cookie), None).await?;
        let user = me.status.is_success().then(|| User::parse(&me.body)).flatten();
        if let Some(user) = user {
            let mut session = self.session.write().await;
            if session.0 == cookie {
                session.1 = user;
            }
        }
        Ok(user.is_some())
    }

    /// Check the session, signing in again if it ran out.
    pub async fn verify(&self) -> Result<()> {
        let cookie = self.session.read().await.0.clone();
        if self.alive(&cookie).await? { Ok(()) } else { self.renew(&cookie).await }
    }

    /// The session ran out (30 days): sign in again, once.
    async fn renew(&self, stale: &str) -> Result<()> {
        let mut failed = self.renewing.lock().await;
        if self.session.read().await.0 != stale {
            return Ok(()); // another call already did
        }
        if failed.is_some_and(|at| at.elapsed() < RETRY_AFTER) {
            return Err(AppError::Other("Seerr: the session has ended".into()));
        }
        let fresh = match quick_connect(&self.http, &self.base, &self.jellyfin).await {
            Ok(s) => s,
            Err(e) => {
                *failed = Some(Instant::now());
                return Err(e);
            }
        };
        if let Err(e) = secrets::set_api_key(&self.account, Some(&fresh.0)).await {
            eprintln!("[seerr] keyring: {e}");
        }
        *self.session.write().await = fresh;
        Ok(())
    }

    /// `path` is below `/api/v1`, query included.
    pub async fn send(&self, method: Method, path: &str, body: Option<&Value>) -> Result<(StatusCode, Value)> {
        let _slot = self.limit.acquire().await.map_err(|e| AppError::Other(e.to_string()))?;
        let url = format!("{}/api/v1{path}", self.base);
        let (mut renewed, mut waits) = (false, 0);
        loop {
            let cookie = self.session.read().await.0.clone();
            let reply = call(&self.http, method.clone(), url.clone(), Some(&cookie), body).await?;
            match reply.status {
                // Seerr answers 403 both to a session it no longer knows and
                // to a missing permission: only the first is worth a sign-in.
                status @ (StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) if !renewed => {
                    if self.alive(&cookie).await? {
                        return Ok((status, reply.body));
                    }
                    self.renew(&cookie).await?;
                    renewed = true;
                }
                StatusCode::TOO_MANY_REQUESTS if method == Method::GET && waits < 3 => {
                    waits += 1;
                    tokio::time::sleep(Duration::from_secs(waits)).await;
                }
                status => return Ok((status, reply.body)),
            }
        }
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        let (status, body) = self.send(Method::GET, path, None).await?;
        if status.is_success() { Ok(body) } else { Err(error_of(status, &body)) }
    }
}

/// The app's one connection, and the last failure to make it.
#[derive(Default)]
pub struct Slot {
    seerr: Option<Arc<Seerr>>,
    failed: Option<(Instant, Unavailable)>,
}

/// The signed-in connection, made on first use. `password` (used only when
/// there's no saved session) is the Jellyfin password, never stored.
pub async fn connect(state: &AppState, password: Option<&str>) -> std::result::Result<Arc<Seerr>, Unavailable> {
    // Held throughout, so only one sign-in runs.
    let mut slot = state.seerr.lock().await;
    if let Some(s) = &slot.seerr {
        return Ok(s.clone());
    }
    if password.is_none()
        && let Some((at, why)) = &slot.failed
        && at.elapsed() < RETRY_AFTER
    {
        return Err(why.clone());
    }
    match open(state, password).await {
        Ok(s) => {
            let s = Arc::new(s);
            *slot = Slot { seerr: Some(s.clone()), failed: None };
            Ok(s)
        }
        Err(why) => {
            eprintln!("[seerr] {why:?}");
            slot.failed = Some((Instant::now(), why.clone()));
            Err(why)
        }
    }
}

async fn open(state: &AppState, password: Option<&str>) -> std::result::Result<Seerr, Unavailable> {
    let unreachable = |e: AppError| Unavailable::Unreachable(e.to_string());
    let (session, custom) = {
        let cfg = state.config.lock().await;
        (cfg.session.clone(), cfg.requests_url.clone())
    };
    let session = session.ok_or_else(|| unreachable(AppError::NotLoggedIn))?;
    let base = effective_url(custom.as_deref(), &session.server_url)?;
    let jellyfin = state.client().await.map_err(unreachable)?;
    let http = http().map_err(unreachable)?;

    // Is it a Seerr at all, before it gets anything of the user's.
    let status = call(&http, Method::GET, format!("{base}/api/v1/status"), None, None).await.map_err(unreachable)?;
    if !status.status.is_success() || status.body.get("version").and_then(Value::as_str).is_none() {
        return Err(Unavailable::Unreachable(format!("no Seerr at {base}")));
    }

    let account = cookie_account(&session.user_id, &base);
    let mut signed = None;
    if let Ok(Some(cookie)) = secrets::get_api_key(&account).await {
        let me = call(&http, Method::GET, format!("{base}/api/v1/auth/me"), Some(&cookie), None)
            .await
            .map_err(unreachable)?;
        if me.status.is_success() {
            signed = User::parse(&me.body).map(|u| (cookie, u));
        }
    }
    let signed = match signed {
        Some(s) => s,
        None => {
            let new = match password {
                Some(p) => password_sign_in(&http, &base, &session.user_name, p)
                    .await
                    .map_err(|e| Unavailable::Password(e.to_string()))?,
                None => quick_connect(&http, &base, &jellyfin)
                    .await
                    .map_err(|e| Unavailable::Password(e.to_string()))?,
            };
            if let Err(e) = secrets::set_api_key(&account, Some(&new.0)).await {
                eprintln!("[seerr] keyring: {e}");
            }
            new
        }
    };
    Ok(Seerr {
        http,
        base,
        jellyfin,
        account,
        session: RwLock::new(signed),
        renewing: Mutex::new(None),
        limit: Semaphore::new(PARALLEL),
    })
}

/// Drop the connection (settings or account changed); the next use reconnects.
pub async fn reset(state: &AppState) {
    *state.seerr.lock().await = Slot::default();
    *state.recommendations.lock().await = None;
    state.trending.lock().await.clear();
}

/// End the Seerr session and forget its cookie (app sign-out).
pub async fn sign_out(state: &AppState) {
    let (session, custom) = {
        let cfg = state.config.lock().await;
        (cfg.session.clone(), cfg.requests_url.clone())
    };
    let open = state.seerr.lock().await.seerr.take();
    if let Some(s) = open {
        let cookie = s.session.read().await.0.clone();
        let url = format!("{}/api/v1/auth/logout", s.base);
        // Best effort: it may be unreachable.
        let _ = call(&s.http, Method::POST, url, Some(&cookie), None).await;
        let _ = secrets::set_api_key(&s.account, None).await;
    } else if let Some(session) = session
        && let Ok(base) = effective_url(custom.as_deref(), &session.server_url)
    {
        let _ = secrets::set_api_key(&cookie_account(&session.user_id, &base), None).await;
    }
    reset(state).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_address_stays_on_the_owners_domain() {
        let of = |u| default_url(u);
        let want = Some("https://requests.example.com".to_owned());
        assert_eq!(of("https://movies.example.com"), want);
        assert_eq!(of("https://movies.home.example.com:8920/jellyfin"), want);
        assert_eq!(of("https://example.com"), want);
        assert_eq!(of("https://media.example.co.uk"), Some("https://requests.example.co.uk".into()));
        // A shared dynamic-DNS domain: stay under the user's own name.
        assert_eq!(of("https://me.duckdns.org"), Some("https://requests.me.duckdns.org".into()));
        assert_eq!(of("http://movies.example.com"), None);
        assert_eq!(of("https://192.168.1.10:8096"), None);
        assert_eq!(of("https://localhost:8096"), None);
        assert_eq!(of("https://jellyfin.lan"), None);
    }

    #[test]
    fn typed_and_disabled_addresses() {
        assert_eq!(normalize_url(" requests.example.com/ ").unwrap(), "https://requests.example.com");
        assert_eq!(normalize_url("http://192.168.1.10:5055").unwrap(), "http://192.168.1.10:5055");
        assert!(normalize_url("ftp://x").is_err());
        assert_eq!(effective_url(Some(""), "https://m.example.com"), Err(Unavailable::Off));
        assert_eq!(effective_url(Some("http://a"), "https://m.example.com"), Ok("http://a".into()));
        assert_eq!(effective_url(None, "http://10.0.0.1"), Err(Unavailable::NoUrl));
    }

    #[test]
    fn permissions() {
        let user = |permissions| User { id: 1, permissions };
        assert!(user(REQUEST).can_request("movie") && user(REQUEST).can_request("tv"));
        assert!(user(REQUEST_TV).can_request("tv") && !user(REQUEST_TV).can_request("movie"));
        assert!(!user(REQUEST).can_choose_options());
        assert!(user(ADMIN).can_request("movie") && user(ADMIN).can_choose_options());
        assert!(!user(0).can_request("movie"));
    }

    /// The whole sign-in against a real server. Run by hand:
    /// `JELLYRUST_TEST_SERVER=… JELLYRUST_TEST_USER=… JELLYRUST_TEST_PASSWORD=…
    /// cargo test live_quick_connect -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live_quick_connect() {
        let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
        let server = var("JELLYRUST_TEST_SERVER");
        let base = default_url(&server).expect("no default requests address for this server");
        let http = http().unwrap();
        let mut jf = JellyfinClient::new(http.clone(), &server, "jellyrust-live-test").unwrap();
        jf.authenticate(&var("JELLYRUST_TEST_USER"), &var("JELLYRUST_TEST_PASSWORD")).await.expect("Jellyfin sign-in");
        let result = quick_connect(&http, &base, &jf).await;
        let _ = jf.logout().await;
        let (cookie, user) = result.expect("Quick Connect sign-in to Seerr");
        println!("Signed in to {base}: user {}, permissions {}", user.id, user.permissions);
        println!("can request movies: {}, shows: {}", user.can_request("movie"), user.can_request("tv"));
        let found = call(&http, Method::GET, format!("{base}/api/v1/search?query=the%20matrix"), Some(&cookie), None)
            .await
            .unwrap();
        println!("search: {} with {} results", found.status, parse::results(&found.body, None).len());
        let _ = call(&http, Method::POST, format!("{base}/api/v1/auth/logout"), Some(&cookie), None).await;
    }
}
