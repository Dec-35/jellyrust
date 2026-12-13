//! Jellyfin REST client (targets server 10.10+ routes).

pub mod models;

use reqwest::{Method, RequestBuilder};
use serde::de::DeserializeOwned;
use url::Url;

use crate::error::{AppError, Result};
use models::*;

const CLIENT_NAME: &str = "JellyRust";
const ITEM_FIELDS: &str = "PrimaryImageAspectRatio,Overview,ProductionYear";

#[derive(Clone)]
pub struct JellyfinClient {
    http: reqwest::Client,
    base: Url,
    device_id: String,
    token: Option<String>,
    user_id: Option<String>,
}

/// Accepts `host`, `host/path`, `https://host/path/`; returns `https://host/path`.
pub fn normalize_server_url(input: &str) -> Result<String> {
    let s = input.trim();
    let with_scheme = if s.contains("://") { s.to_owned() } else { format!("https://{s}") };
    let url = Url::parse(&with_scheme).map_err(|e| AppError::BadUrl(e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(AppError::BadUrl(input.to_owned()));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

impl JellyfinClient {
    pub fn new(http: reqwest::Client, server_url: &str, device_id: &str) -> Result<Self> {
        // Trailing slash so relative joins keep any reverse-proxy sub-path.
        let base = Url::parse(&format!("{}/", normalize_server_url(server_url)?))
            .map_err(|e| AppError::BadUrl(e.to_string()))?;
        Ok(Self { http, base, device_id: device_id.to_owned(), token: None, user_id: None })
    }

    pub fn with_session(mut self, user_id: &str, token: &str) -> Self {
        self.user_id = Some(user_id.to_owned());
        self.token = Some(token.to_owned());
        self
    }

    fn user_id(&self) -> Result<&str> {
        self.user_id.as_deref().ok_or(AppError::NotLoggedIn)
    }

    pub fn url(&self, path: &str) -> Result<Url> {
        self.base.join(path.trim_start_matches('/')).map_err(|e| AppError::BadUrl(e.to_string()))
    }

    pub fn auth_header(&self) -> String {
        let device = std::env::consts::OS;
        let version = env!("CARGO_PKG_VERSION");
        let mut h = format!(
            r#"MediaBrowser Client="{CLIENT_NAME}", Device="{device}", DeviceId="{}", Version="{version}""#,
            self.device_id
        );
        if let Some(t) = &self.token {
            h.push_str(&format!(r#", Token="{t}""#));
        }
        h
    }

    fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        Ok(self.http.request(method, self.url(path)?).header("Authorization", self.auth_header()))
    }

    async fn send(rb: RequestBuilder) -> Result<reqwest::Response> {
        let resp = rb.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let mut body = resp.text().await.unwrap_or_default();
            body.truncate(300);
            return Err(AppError::Status { status: status.as_u16(), body });
        }
        Ok(resp)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        Ok(Self::send(self.request(Method::GET, path)?.query(query)).await?.json().await?)
    }

    pub async fn public_info(&self) -> Result<PublicSystemInfo> {
        self.get("System/Info/Public", &[]).await
    }

    pub async fn authenticate(&mut self, username: &str, password: &str) -> Result<AuthResult> {
        let body = serde_json::json!({ "Username": username, "Pw": password });
        let auth: AuthResult =
            Self::send(self.request(Method::POST, "Users/AuthenticateByName")?.json(&body)).await?.json().await?;
        self.token = Some(auth.access_token.clone());
        self.user_id = Some(auth.user.id.clone());
        Ok(auth)
    }

    /// The signed-in account, with its current rights.
    pub async fn me(&self) -> Result<AuthUser> {
        self.get("Users/Me", &[]).await
    }

    /// Approve another client's Quick Connect code for this account.
    pub async fn quick_connect_authorize(&self, code: &str) -> Result<()> {
        let request = self.request(Method::POST, "QuickConnect/Authorize")?.query(&[("code", code)]);
        Self::send(request).await?;
        Ok(())
    }

    pub async fn logout(&self) -> Result<()> {
        Self::send(self.request(Method::POST, "Sessions/Logout")?).await?;
        Ok(())
    }

    /// Libraries ("views") visible to the user.
    pub async fn views(&self) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let page: ItemsPage = self.get("UserViews", &[("userId", uid)]).await?;
        Ok(page.items)
    }

    /// Full item (people, genres, media sources/streams included by default).
    pub async fn item(&self, id: &str) -> Result<BaseItem> {
        let uid = self.user_id()?;
        self.get(&format!("Items/{id}"), &[("userId", uid)]).await
    }

    pub async fn seasons(&self, series_id: &str) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let page: ItemsPage = self
            .get(&format!("Shows/{series_id}/Seasons"), &[("userId", uid), ("fields", ITEM_FIELDS)])
            .await?;
        Ok(page.items)
    }

    pub async fn episodes(&self, series_id: &str, season_id: &str) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let page: ItemsPage = self
            .get(
                &format!("Shows/{series_id}/Episodes"),
                &[("userId", uid), ("seasonId", season_id), ("fields", ITEM_FIELDS)],
            )
            .await?;
        Ok(page.items)
    }

    /// Episodes of a series starting at `start_item_id` (inclusive), across seasons.
    pub async fn episodes_from(&self, series_id: &str, start_item_id: &str, limit: u32) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let limit = limit.to_string();
        let page: ItemsPage = self
            .get(
                &format!("Shows/{series_id}/Episodes"),
                &[("userId", uid), ("startItemId", start_item_id), ("limit", &limit), ("fields", ITEM_FIELDS)],
            )
            .await?;
        Ok(page.items)
    }

    /// Next episode to watch in one series (resume point or first unwatched).
    pub async fn series_next_up(&self, series_id: &str) -> Result<Option<BaseItem>> {
        let uid = self.user_id()?;
        let page: ItemsPage = self
            .get("Shows/NextUp", &[("userId", uid), ("seriesId", series_id), ("limit", "1"), ("fields", ITEM_FIELDS)])
            .await?;
        Ok(page.items.into_iter().next())
    }

    pub async fn similar(&self, id: &str, limit: u32) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let limit = limit.to_string();
        let page: ItemsPage = self
            .get(&format!("Items/{id}/Similar"), &[("userId", uid), ("limit", &limit), ("fields", ITEM_FIELDS)])
            .await?;
        Ok(page.items)
    }

    /// Every movie and show in the library by TMDB id (`movie:<id>` /
    /// `tv:<id>` → Jellyfin item id), to tell which TMDB titles are here.
    pub async fn owned_tmdb_ids(&self) -> Result<std::collections::HashMap<String, String>> {
        let uid = self.user_id()?;
        let page: ItemsPage = self
            .get(
                "Items",
                &[
                    ("userId", uid),
                    ("recursive", "true"),
                    ("includeItemTypes", "Movie,Series"),
                    ("fields", "ProviderIds"),
                    ("enableImages", "false"),
                    ("enableUserData", "false"),
                ],
            )
            .await?;
        Ok(page
            .items
            .into_iter()
            .filter_map(|i| {
                let id = i.provider_ids.get("Tmdb")?;
                Some((format!("{}:{id}", if i.item_type == "Series" { "tv" } else { "movie" }), i.id))
            })
            .collect())
    }

    /// Watched movies and shows with their TMDB ids and last watch date,
    /// for the app's own history. Episodes count as their series; only the
    /// `episode_limit` most recent episodes are scanned.
    pub async fn played_titles(&self, episode_limit: u32) -> Result<Vec<crate::history::Entry>> {
        use crate::history::{Entry, parse_iso};
        let uid = self.user_id()?;
        let limit = episode_limit.to_string();
        let base = [("userId", uid), ("recursive", "true"), ("filters", "IsPlayed"), ("enableImages", "false")];
        let movies = async {
            let q = [&base[..], &[("includeItemTypes", "Movie"), ("fields", "ProviderIds")]].concat();
            self.get::<ItemsPage>("Items", &q).await
        };
        let episodes = async {
            let q = [&base[..], &[("includeItemTypes", "Episode"), ("sortBy", "DatePlayed"), ("sortOrder", "Descending"), ("limit", limit.as_str())]].concat();
            self.get::<ItemsPage>("Items", &q).await
        };
        let (movies, episodes) = tokio::try_join!(movies, episodes)?;
        let date = |i: &BaseItem| i.user_data.as_ref().and_then(|u| u.last_played_date.as_deref()).and_then(parse_iso).unwrap_or(0);
        let mut out: Vec<Entry> = movies
            .items
            .iter()
            .filter_map(|m| {
                let tmdb = m.provider_ids.get("Tmdb")?.parse().ok()?;
                Some(Entry { media_type: "movie".into(), tmdb_id: tmdb, title: m.name.clone(), last_watched: date(m) })
            })
            .collect();
        // Latest watch per series, then the series' own TMDB ids.
        let mut series: std::collections::HashMap<String, i64> = Default::default();
        for e in &episodes.items {
            if let Some(sid) = &e.series_id {
                let t = series.entry(sid.clone()).or_insert(0);
                *t = (*t).max(date(e));
            }
        }
        if !series.is_empty() {
            let ids: Vec<&str> = series.keys().map(String::as_str).collect();
            for chunk in ids.chunks(100) {
                let ids = chunk.join(",");
                let q = [("userId", uid), ("ids", ids.as_str()), ("fields", "ProviderIds"), ("enableImages", "false")];
                for s in self.get::<ItemsPage>("Items", &q).await?.items {
                    let Some(tmdb) = s.provider_ids.get("Tmdb").and_then(|t| t.parse().ok()) else { continue };
                    let when = series.get(&s.id).copied().unwrap_or(0);
                    out.push(Entry { media_type: "tv".into(), tmdb_id: tmdb, title: s.name.clone(), last_watched: when });
                }
            }
        }
        Ok(out)
    }

    /// Favourite movies and shows as (title, "movie"/"tv", TMDB id).
    pub async fn favourite_titles(&self) -> Result<Vec<(String, String, u64)>> {
        let uid = self.user_id()?;
        let q = [
            ("userId", uid),
            ("recursive", "true"),
            ("filters", "IsFavorite"),
            ("includeItemTypes", "Movie,Series"),
            ("fields", "ProviderIds"),
            ("enableImages", "false"),
            ("limit", "50"),
        ];
        Ok(self
            .get::<ItemsPage>("Items", &q)
            .await?
            .items
            .into_iter()
            .filter_map(|i| {
                let tmdb = i.provider_ids.get("Tmdb")?.parse().ok()?;
                Some((i.name, if i.item_type == "Series" { "tv" } else { "movie" }.to_owned(), tmdb))
            })
            .collect())
    }

    pub async fn search(&self, term: &str, limit: u32) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let limit = limit.to_string();
        let page: ItemsPage = self
            .get(
                "Items",
                &[
                    ("userId", uid),
                    ("searchTerm", term),
                    ("recursive", "true"),
                    ("includeItemTypes", "Movie,Series,Episode"),
                    ("fields", ITEM_FIELDS),
                    ("enableImageTypes", "Primary,Backdrop,Thumb"),
                    ("imageTypeLimit", "1"),
                    ("limit", &limit),
                ],
            )
            .await?;
        Ok(page.items)
    }

    /// Top-level movies/series of a library, paged.
    pub async fn library_items(&self, parent_id: &str, start: u32, limit: u32) -> Result<ItemsPage> {
        let uid = self.user_id()?;
        let (start, limit) = (start.to_string(), limit.to_string());
        self.get(
            "Items",
            &[
                ("userId", uid),
                ("parentId", parent_id),
                ("recursive", "true"),
                ("includeItemTypes", "Movie,Series,MusicVideo,Video"),
                ("sortBy", "SortName"),
                ("sortOrder", "Ascending"),
                ("fields", ITEM_FIELDS),
                ("enableImageTypes", "Primary,Backdrop,Thumb"),
                ("imageTypeLimit", "1"),
                ("startIndex", &start),
                ("limit", &limit),
            ],
        )
        .await
    }

    pub async fn resume(&self, limit: u32) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let limit = limit.to_string();
        let page: ItemsPage = self
            .get(
                "UserItems/Resume",
                &[
                    ("userId", uid),
                    ("mediaTypes", "Video"),
                    ("fields", ITEM_FIELDS),
                    ("enableImageTypes", "Primary,Backdrop,Thumb"),
                    ("imageTypeLimit", "1"),
                    ("limit", &limit),
                ],
            )
            .await?;
        Ok(page.items)
    }

    pub async fn next_up(&self, limit: u32) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let limit = limit.to_string();
        let page: ItemsPage = self
            .get(
                "Shows/NextUp",
                &[
                    ("userId", uid),
                    ("fields", ITEM_FIELDS),
                    ("enableImageTypes", "Primary,Backdrop,Thumb"),
                    ("imageTypeLimit", "1"),
                    ("limit", &limit),
                ],
            )
            .await?;
        Ok(page.items)
    }

    pub async fn latest(&self, parent_id: Option<&str>, limit: u32) -> Result<Vec<BaseItem>> {
        let uid = self.user_id()?;
        let limit = limit.to_string();
        let mut q = vec![
            ("userId", uid),
            ("fields", ITEM_FIELDS),
            ("enableImageTypes", "Primary,Backdrop,Thumb"),
            ("imageTypeLimit", "1"),
            ("limit", limit.as_str()),
            // Movies and shows only (no music, books, photos): new episodes
            // come back grouped under their series/season.
            ("includeItemTypes", "Movie,Episode"),
        ];
        if let Some(p) = parent_id {
            q.push(("parentId", p));
        }
        let items: Vec<BaseItem> = self.get("Items/Latest", &q).await?;
        Ok(items.into_iter().filter(|i| matches!(i.item_type.as_str(), "Movie" | "Series" | "Season" | "Episode")).collect())
    }

    /// Fetch an image as WebP. Returns the encoded bytes.
    pub async fn image(&self, item_id: &str, image_type: &str, max_width: u32, tag: Option<&str>) -> Result<Vec<u8>> {
        let w = max_width.to_string();
        let mut q = vec![("maxWidth", w.as_str()), ("quality", "90"), ("format", "Webp")];
        if let Some(t) = tag {
            q.push(("tag", t));
        }
        let rb = self.request(Method::GET, &format!("Items/{item_id}/Images/{image_type}"))?.query(&q);
        Ok(Self::send(rb).await?.bytes().await?.to_vec())
    }

    async fn post_json(&self, path: &str, body: &serde_json::Value) -> Result<()> {
        Self::send(self.request(Method::POST, path)?.json(body)).await?;
        Ok(())
    }

    pub async fn report_start(&self, p: &PlaybackReport) -> Result<()> {
        self.post_json("Sessions/Playing", &p.body(None)).await
    }

    pub async fn report_progress(&self, p: &PlaybackReport, event: &str) -> Result<()> {
        self.post_json("Sessions/Playing/Progress", &p.body(Some(event))).await
    }

    /// Final position: Jellyfin stores it as the resume point (or marks the
    /// item played past the server's max-resume threshold).
    pub async fn report_stopped(&self, p: &PlaybackReport) -> Result<()> {
        self.post_json("Sessions/Playing/Stopped", &p.body(None)).await
    }

    pub async fn set_played(&self, item_id: &str, played: bool) -> Result<()> {
        let uid = self.user_id()?;
        let method = if played { Method::POST } else { Method::DELETE };
        Self::send(self.request(method, &format!("UserPlayedItems/{item_id}"))?.query(&[("userId", uid)])).await?;
        Ok(())
    }

    /// Rescan one item's files (e.g. to pick up a new external subtitle).
    /// Needs an administrator account.
    pub async fn refresh_item(&self, item_id: &str) -> Result<()> {
        let q = [
            ("metadataRefreshMode", "Default"),
            ("imageRefreshMode", "None"),
            ("replaceAllMetadata", "false"),
            ("replaceAllImages", "false"),
        ];
        Self::send(self.request(Method::POST, &format!("Items/{item_id}/Refresh"))?.query(&q)).await?;
        Ok(())
    }

    /// Clear the resume point, which also drops the item from Continue Watching.
    pub async fn reset_progress(&self, item_id: &str) -> Result<()> {
        let uid = self.user_id()?;
        let body = serde_json::json!({ "PlaybackPositionTicks": 0 });
        let rb = self.request(Method::POST, &format!("UserItems/{item_id}/UserData"))?.query(&[("userId", uid)]);
        Self::send(rb.json(&body)).await?;
        Ok(())
    }

    /// Intro/Outro media segments. Empty unless the server has a segment
    /// provider plugin (e.g. Intro Skipper).
    pub async fn segments(&self, item_id: &str) -> Result<Vec<MediaSegment>> {
        #[derive(serde::Deserialize, Default)]
        #[serde(rename_all = "PascalCase", default)]
        struct Segments {
            items: Vec<MediaSegment>,
        }
        let segs: Segments = self
            .get(&format!("MediaSegments/{item_id}"), &[("includeSegmentTypes", "Intro"), ("includeSegmentTypes", "Outro")])
            .await?;
        Ok(segs.items)
    }

    /// External subtitle file (served as-is in its own format).
    pub fn subtitle_url(&self, item_id: &str, media_source_id: &str, index: i32, codec: &str) -> Result<Url> {
        let ext = match codec {
            "subrip" | "" => "srt",
            "webvtt" => "vtt",
            "pgssub" => "sup",
            other => other,
        };
        self.url(&format!("Videos/{item_id}/{media_source_id}/Subtitles/{index}/0/Stream.{ext}"))
    }

    /// Direct-play (static) stream URL. Auth goes in an HTTP header, not the URL.
    pub fn stream_url(&self, item_id: &str, media_source_id: &str) -> Result<Url> {
        let mut u = self.url(&format!("Videos/{item_id}/stream"))?;
        u.query_pairs_mut().append_pair("static", "true").append_pair("mediaSourceId", media_source_id);
        Ok(u)
    }

    /// Transcoded HLS stream (H.264 + AAC) capped at `max_height` and
    /// `video_bitrate`, with one audio track. `burn_subtitle`: an image
    /// subtitle stream drawn into the picture. Stopping the play session
    /// (`report_stopped` with the same id) ends the transcode.
    pub fn hls_url(&self, hls: &HlsRequest) -> Result<Url> {
        let mut u = self.url(&format!("Videos/{}/master.m3u8", hls.item_id))?;
        {
            let mut q = u.query_pairs_mut();
            q.append_pair("mediaSourceId", &hls.media_source_id)
                .append_pair("deviceId", &self.device_id)
                .append_pair("playSessionId", &hls.play_session_id)
                .append_pair("videoCodec", "h264")
                .append_pair("audioCodec", "aac")
                .append_pair("maxHeight", &hls.max_height.to_string())
                .append_pair("videoBitRate", &hls.video_bitrate.to_string())
                .append_pair("audioBitRate", "192000")
                .append_pair("maxAudioChannels", "6")
                .append_pair("segmentContainer", "ts")
                .append_pair("breakOnNonKeyFrames", "true")
                // Copying the video would skip the bitrate cap.
                .append_pair("allowVideoStreamCopy", "false");
            if let Some(a) = hls.audio_index {
                q.append_pair("audioStreamIndex", &a.to_string());
            }
            if let Some(s) = hls.burn_subtitle {
                q.append_pair("subtitleStreamIndex", &s.to_string()).append_pair("subtitleMethod", "Encode");
            }
        }
        Ok(u)
    }
}

/// What `hls_url` transcodes.
#[derive(Debug, Clone)]
pub struct HlsRequest {
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: String,
    pub max_height: u32,
    pub video_bitrate: u32,
    pub audio_index: Option<i32>,
    pub burn_subtitle: Option<i32>,
}

/// State shared by the Sessions/Playing* reports of one playback.
#[derive(Debug, Clone)]
pub struct PlaybackReport {
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: String,
    pub position_ticks: i64,
    pub is_paused: bool,
}

impl PlaybackReport {
    fn body(&self, event: Option<&str>) -> serde_json::Value {
        let mut b = serde_json::json!({
            "ItemId": self.item_id,
            "MediaSourceId": self.media_source_id,
            "PlaySessionId": self.play_session_id,
            "PositionTicks": self.position_ticks,
            "IsPaused": self.is_paused,
            "CanSeek": true,
            "PlayMethod": "DirectPlay",
        });
        if let Some(e) = event {
            b["EventName"] = e.into();
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_server_urls() {
        assert_eq!(normalize_server_url("movies.example.fr").unwrap(), "https://movies.example.fr");
        assert_eq!(normalize_server_url(" http://h:8096/jf/ ").unwrap(), "http://h:8096/jf");
        assert!(normalize_server_url("ftp://h").is_err());
        assert!(normalize_server_url("").is_err());
    }

    #[test]
    fn joins_keep_reverse_proxy_subpath() {
        let c = JellyfinClient::new(reqwest::Client::new(), "https://h/jf", "dev").unwrap();
        assert_eq!(c.url("/Items/abc").unwrap().as_str(), "https://h/jf/Items/abc");
        let s = c.stream_url("abc", "abc").unwrap();
        assert_eq!(s.as_str(), "https://h/jf/Videos/abc/stream?static=true&mediaSourceId=abc");
    }

    #[test]
    fn hls_url_caps_and_carries_the_session() {
        let c = JellyfinClient::new(reqwest::Client::new(), "https://h/jf", "dev").unwrap();
        let req = HlsRequest {
            item_id: "abc".into(),
            media_source_id: "ms".into(),
            play_session_id: "ps".into(),
            max_height: 720,
            video_bitrate: 4_000_000,
            audio_index: Some(2),
            burn_subtitle: Some(3),
        };
        let u = c.hls_url(&req).unwrap();
        assert_eq!(u.path(), "/jf/Videos/abc/master.m3u8");
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        for (k, v) in [
            ("mediaSourceId", "ms"),
            ("deviceId", "dev"),
            ("playSessionId", "ps"),
            ("maxHeight", "720"),
            ("videoBitRate", "4000000"),
            ("audioStreamIndex", "2"),
            ("subtitleStreamIndex", "3"),
            ("subtitleMethod", "Encode"),
            ("allowVideoStreamCopy", "false"),
        ] {
            assert_eq!(q.get(k).map(String::as_str), Some(v), "{k}");
        }
        let plain = c.hls_url(&HlsRequest { audio_index: None, burn_subtitle: None, ..req }).unwrap();
        assert!(!plain.as_str().contains("audioStreamIndex") && !plain.as_str().contains("subtitleMethod"));
    }

    #[test]
    fn auth_header_includes_token_only_when_logged_in() {
        let c = JellyfinClient::new(reqwest::Client::new(), "h", "dev1").unwrap();
        assert!(!c.auth_header().contains("Token="));
        let c = c.with_session("u", "t0k");
        assert!(c.auth_header().contains(r#"DeviceId="dev1""#));
        assert!(c.auth_header().ends_with(r#"Token="t0k""#));
    }

    #[test]
    fn deserializes_jellyfin_items_and_serializes_camel_case() {
        let raw = r#"{"Items":[{"Id":"1","Name":"Ep","Type":"Episode","SeriesName":"Show",
            "ImageTags":{"Primary":"abc"},"UserData":{"PlaybackPositionTicks":600000000,"Played":false},
            "Unknown":42}],"TotalRecordCount":1}"#;
        let page: ItemsPage = serde_json::from_str(raw).unwrap();
        assert_eq!(page.items[0].item_type, "Episode");
        assert_eq!(page.items[0].user_data.as_ref().unwrap().playback_position_ticks, 600_000_000);
        let out = serde_json::to_value(&page).unwrap();
        assert_eq!(out["items"][0]["type"], "Episode");
        assert_eq!(out["items"][0]["seriesName"], "Show");
        assert_eq!(out["totalRecordCount"], 1);
    }
}
