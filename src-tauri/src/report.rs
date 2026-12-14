//! Error reporting. Every `log::warn!` / `log::error!`, panic, failed command
//! and uncaught frontend error becomes a Sentry event, scrubbed of anything
//! personal, written to an outbox on disk and sent from there: reports made
//! offline or just before a crash go out on a later run.
//!
//! Without a DSN, errors are only printed to stderr.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;
use sentry::integrations::{backtrace::current_stacktrace, contexts::utils::os_context};
use sentry::protocol::{Envelope, Event, Level, Value};
use sentry::types::Dsn;

/// The project's DSN, put in at build time (see `build.rs`): official releases
/// and the maintainer's own builds have one, other builds report nothing.
/// `JELLYRUST_SENTRY_DSN` overrides it at run time (empty turns reporting off).
const DSN: &str = env!("JELLYRUST_BUILT_IN_DSN");

/// The same error is sent at most once in this long.
const REPEAT: Duration = Duration::from_secs(60 * 60);
/// Reports waiting to be sent; beyond this, new ones are dropped.
const OUTBOX_MAX: usize = 200;
const SEND_EVERY: Duration = Duration::from_secs(10);
/// Present while the app runs: found at start, the last run crashed.
const MARKER: &str = "running";

struct Reporter {
    dsn: Dsn,
    outbox: PathBuf,
    sent: Mutex<HashMap<String, Instant>>,
}

static REPORTER: OnceLock<Reporter> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(true);

fn dsn() -> Option<Dsn> {
    std::env::var("JELLYRUST_SENTRY_DSN").ok().as_deref().unwrap_or(DSN).parse().ok()
}

/// Whether this build has somewhere to send reports.
pub fn available() -> bool {
    dsn().is_some()
}

/// Print log messages, and report warnings and errors.
struct Logger;

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        let ours = m.target().starts_with("jellyrust");
        m.level() <= if ours { log::Level::Info } else { log::Level::Warn }
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let source = r.target().trim_start_matches("jellyrust_lib::");
        eprintln!("[{source}] {}", r.args());
        // Dependencies' warnings are mostly noise; their errors aren't.
        let level = match r.level() {
            log::Level::Error => Level::Error,
            log::Level::Warn if r.target().starts_with("jellyrust") => Level::Warning,
            _ => return,
        };
        capture(level, source, &r.args().to_string(), None);
    }

    fn flush(&self) {}
}

/// Route logs and panics here. Call once, before anything else.
pub fn install() {
    let _ = log::set_logger(&Logger);
    log::set_max_level(log::LevelFilter::Info);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        let what = info.payload_as_str().unwrap_or("panic");
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        // Written to disk before `panic = "abort"` ends the process.
        capture(Level::Fatal, "panic", &format!("{what} at {at}"), None);
    }));
}

/// Open the outbox in `dir` and report a previous run that didn't exit.
pub fn start(dir: &Path, enabled: bool) {
    ENABLED.store(enabled, SeqCst);
    let Some(dsn) = dsn() else { return };
    let outbox = dir.join("outbox");
    if let Err(e) = std::fs::create_dir_all(&outbox) {
        eprintln!("[report] {e}");
        return;
    }
    let _ = REPORTER.set(Reporter { dsn, outbox, sent: Default::default() });
    if !enabled {
        discard();
    }
    // Development runs are often just interrupted.
    if cfg!(debug_assertions) {
        return;
    }
    let marker = dir.join(MARKER);
    if let Ok(version) = std::fs::read_to_string(&marker) {
        let message = format!("The previous run ({version}) didn't exit cleanly: crash or forced kill");
        capture(Level::Error, "unclean-exit", &message, None);
    }
    let _ = std::fs::write(marker, env!("CARGO_PKG_VERSION"));
}

/// The app is exiting normally.
pub fn finish() {
    if let Some(dir) = REPORTER.get().and_then(|r| r.outbox.parent()) {
        let _ = std::fs::remove_file(dir.join(MARKER));
    }
}

/// The user's choice. Turning reports off also drops the unsent ones.
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, SeqCst);
    if !enabled {
        discard();
    }
}

fn queued() -> Vec<PathBuf> {
    let Some(r) = REPORTER.get() else { return Vec::new() };
    let Ok(dir) = std::fs::read_dir(&r.outbox) else { return Vec::new() };
    dir.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "envelope")).collect()
}

fn discard() {
    for path in queued() {
        let _ = std::fs::remove_file(path);
    }
}

/// Queue one report. Never logs through `log` (it would loop back here).
pub fn capture(level: Level, source: &str, message: &str, stack: Option<&str>) {
    let Some(r) = REPORTER.get() else { return };
    if !ENABLED.load(SeqCst) {
        return;
    }
    let message = scrub(message);
    let kind = fingerprint(&message);
    {
        // A panic while holding the lock must not stop the panic's report.
        let mut sent = r.sent.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let key = format!("{source}\n{kind}");
        if sent.get(&key).is_some_and(|at| now.duration_since(*at) < REPEAT) {
            return;
        }
        sent.insert(key, now);
    }
    if queued().len() >= OUTBOX_MAX {
        return;
    }

    let mut event = Event {
        level,
        message: Some(format!("{source}: {message}")),
        logger: Some(source.to_owned()),
        release: Some(concat!("jellyrust@", env!("CARGO_PKG_VERSION")).into()),
        environment: Some(if cfg!(debug_assertions) { "development" } else { "production" }.into()),
        fingerprint: vec![source.to_owned().into(), kind.into()].into(),
        ..Default::default()
    };
    event.tags.insert("os".into(), std::env::consts::OS.into());
    event.tags.insert("arch".into(), std::env::consts::ARCH.into());
    if let Some(os) = os_context() {
        event.contexts.insert("os".into(), os);
    }
    match stack {
        Some(stack) => {
            event.extra.insert("stack".into(), Value::String(scrub(stack)));
        }
        None => event.stacktrace = current_stacktrace(),
    }

    let path = r.outbox.join(event.event_id.simple().to_string());
    let mut body = Vec::new();
    // Renamed into place, so the sender never reads half a report.
    let written = Envelope::from(event)
        .to_writer(&mut body)
        .and_then(|()| std::fs::write(path.with_extension("tmp"), body))
        .and_then(|()| std::fs::rename(path.with_extension("tmp"), path.with_extension("envelope")));
    if let Err(e) = written {
        eprintln!("[report] {e}");
    }
}

/// Send queued reports, now and then as they come. Runs for the app's life.
pub async fn send_queued(http: reqwest::Client) {
    let Some(r) = REPORTER.get() else { return };
    let url = r.dsn.envelope_api_url();
    let auth = r.dsn.to_auth(Some(concat!("jellyrust/", env!("CARGO_PKG_VERSION")))).to_string();
    loop {
        for path in queued() {
            if !ENABLED.load(SeqCst) {
                break;
            }
            let Ok(body) = tokio::fs::read(&path).await else { continue };
            let res = http.post(url.clone()).header("X-Sentry-Auth", &auth).body(body).send().await;
            match res {
                // Offline, rate limited or the server is down: try again later.
                Err(_) => break,
                Ok(res) if res.status().as_u16() == 429 || res.status().is_server_error() => break,
                // Accepted, or refused for good.
                Ok(res) => {
                    if !res.status().is_success() {
                        eprintln!("[report] server refused a report: {}", res.status());
                    }
                    let _ = tokio::fs::remove_file(&path).await;
                }
            }
        }
        tokio::time::sleep(SEND_EVERY).await;
    }
}

/// What makes two errors the same: the message without its numbers and ids.
fn fingerprint(message: &str) -> String {
    static IDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9a-fA-F]{8}[0-9a-fA-F-]*|\d+").expect("regex"));
    IDS.replace_all(message, "N").into_owned()
}

/// Remove what identifies the user, their servers or their library.
fn scrub(text: &str) -> String {
    static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            // URLs: keep the scheme and path (useful), drop host, login and query.
            (r#"\b(https?|wss?)://[^/\s"'()<>?#]+([^\s"'()<>?#]*)(\?[^\s"'()<>]*)?"#, "$1://<host>$2"),
            (r"(?i)\b(api[_-]?key|token|password|passwd|secret|cookie|connect\.sid)\b([\x22']?\s*[=:]\s*[\x22']?)[^\s\x22'&,;}]+", "$1$2<redacted>"),
            (r"[\w.+-]+@[\w-]+\.[\w.-]+", "<email>"),
            (r"\b(?:\d{1,3}\.){3}\d{1,3}(?::\d+)?\b", "<ip>"),
            // Home folders and file paths under them (file names are titles).
            (r#"(/var/home/|/home/|/Users/|[A-Za-z]:\\Users\\)[^\n\x22':]+"#, "$1<path>"),
            (r#"(/media/|/mnt/|/data/|/run/media/)[^\n\x22':]+"#, "$1<path>"),
            // Media titles, as the app quotes them.
            (r"“[^”]*”", "“<title>”"),
            (r"(invalid server URL: ).+", "$1<url>"),
        ]
        .into_iter()
        .map(|(pattern, with)| (Regex::new(pattern).expect("regex"), with))
        .collect()
    });
    let mut out = text.to_owned();
    for (pattern, with) in RULES.iter() {
        out = pattern.replace_all(&out, *with).into_owned();
    }
    // Server error bodies can be whole pages.
    out.chars().take(2000).collect()
}

/// An error seen by the interface (see `src/lib/report.ts`).
#[tauri::command]
pub fn report_error(level: String, source: String, message: String, stack: Option<String>) {
    let level = match level.as_str() {
        "warning" => Level::Warning,
        _ => Level::Error,
    };
    eprintln!("[ui:{source}] {message}");
    capture(level, &format!("ui/{source}"), &message, stack.as_deref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_personal_data() {
        let cases = [
            (
                "error sending request for url (https://jf.example.org:8096/Items/12?api_key=abc)",
                "error sending request for url (https://<host>/Items/12)",
            ),
            ("bad token=abc123 for bob@example.org", "bad token=<redacted> for <email>"),
            (r#"{"Password": "hunter2"}"#, r#"{"Password": "<redacted>"}"#),
            ("connect to 192.168.1.20:8096 failed", "connect to <ip> failed"),
            ("can't open /home/bob/Films/Alien (1979).mkv: denied", "can't open /home/<path>: denied"),
            ("Couldn't play “Alien”: the file can't be read", "Couldn't play “<title>”: the file can't be read"),
            ("invalid server URL: my.server.lan", "invalid server URL: <url>"),
        ];
        for (from, to) in cases {
            assert_eq!(scrub(from), to);
        }
    }

    /// Sends one real report to the project: `cargo test -- --ignored delivers`.
    #[tokio::test]
    #[ignore]
    async fn delivers_a_report() {
        let dir = std::env::temp_dir().join(format!("jr-report-{}", std::process::id()));
        start(&dir, true);
        capture(Level::Warning, "test", "delivery test: reporting works", None);
        assert_eq!(queued().len(), 1);
        let sender = tokio::spawn(send_queued(reqwest::Client::new()));
        for _ in 0..100 {
            if queued().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        sender.abort();
        assert!(queued().is_empty(), "not delivered");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn groups_errors_that_differ_by_id() {
        assert_eq!(
            fingerprint("Items/0123456789abcdef returned 500"),
            fingerprint("Items/fedcba9876543210 returned 502")
        );
    }
}
