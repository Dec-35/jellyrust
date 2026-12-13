//! One playback from start to finish: resolve what to play, map the chosen
//! Jellyfin audio/subtitle streams onto mpv tracks, report start / progress /
//! stopped to Jellyfin (resume points, watch history, recommendations), then
//! autoplay the next episode or close the player.

use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::broadcast::{Receiver, error::RecvError};

use crate::error::{AppError, Result};
use crate::jellyfin::models::{BaseItem, MediaSource, MediaStream};
use crate::jellyfin::{HlsRequest, JellyfinClient, PlaybackReport};
use crate::quality::Quality;
use crate::player::{ButtonKind, PlayRequest, Player, PlayerEvent, Track};
use crate::state::{AppState, ExternalSubtitle, NowPlaying};
use crate::subtitles;

const TICKS_PER_SECOND: f64 = 10_000_000.0;
const PROGRESS_EVERY: Duration = Duration::from_secs(10);
/// Positions this close to the start aren't worth resuming from.
const MIN_RESUME_SECONDS: f64 = 5.0;

/// Track choice, as Jellyfin stream indices. `None` = server default
/// (the user's language preferences); subtitle `-1` = off.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayOptions {
    pub audio_index: Option<i32>,
    pub subtitle_index: Option<i32>,
    /// Start here instead of Jellyfin's resume point (quality switch).
    pub start_seconds: Option<f64>,
}

#[derive(Debug, PartialEq)]
pub struct TrackPlan {
    pub audio: Track,
    pub subtitle: Track,
    /// External subtitle streams, as (Jellyfin index, codec), in the order
    /// they are handed to mpv (after the embedded tracks).
    pub external_subs: Vec<(i32, String)>,
    /// The choice in Jellyfin's stream indexes (`None`: left to the player;
    /// subtitle `-1`: off).
    pub audio_index: Option<i32>,
    pub subtitle_index: Option<i32>,
}

/// How a transcoded (HLS) stream carries subtitles: text ones as separate
/// files (Jellyfin extracts embedded ones too), so they stay switchable; an
/// image one, if chosen, burned into the picture.
#[derive(Debug, PartialEq)]
pub struct TranscodedSubs {
    pub files: Vec<(i32, String)>,
    pub subtitle: Track,
    pub burn: Option<i32>,
}

pub fn plan_transcoded_subs(source: &MediaSource, subtitle_index: Option<i32>) -> TranscodedSubs {
    let mut subs: Vec<_> = source.media_streams.iter().filter(|s| s.stream_type == "Subtitle").collect();
    subs.sort_by_key(|s| s.index);
    let image = |s: &&MediaStream| s.codec.as_deref().is_some_and(subtitles::is_image_codec);
    let files: Vec<(i32, String)> =
        subs.iter().filter(|s| !image(s)).map(|s| (s.index, s.codec.clone().unwrap_or_default())).collect();
    let (subtitle, burn) = match subtitle_index {
        None => (Track::Auto, None),
        Some(-1) => (Track::Off, None),
        Some(i) => match files.iter().position(|(idx, _)| *idx == i) {
            Some(p) => (Track::Id(p as i64 + 1), None),
            None if subs.iter().any(|s| s.index == i && image(s)) => (Track::Off, Some(i)),
            None => (Track::Auto, None),
        },
    };
    TranscodedSubs { files, subtitle, burn }
}

/// ISO 639-1 (two letters, what mpv reports for many files) → 639-2/B (three,
/// what Jellyfin reports).
const TWO_TO_THREE: [(&str, &str); 184] = [
    ("aa", "aar"), ("ab", "abk"), ("ae", "ave"), ("af", "afr"), ("ak", "aka"), ("am", "amh"),
    ("an", "arg"), ("ar", "ara"), ("as", "asm"), ("av", "ava"), ("ay", "aym"), ("az", "aze"),
    ("ba", "bak"), ("be", "bel"), ("bg", "bul"), ("bh", "bih"), ("bi", "bis"), ("bm", "bam"),
    ("bn", "ben"), ("bo", "tib"), ("br", "bre"), ("bs", "bos"), ("ca", "cat"), ("ce", "che"),
    ("ch", "cha"), ("co", "cos"), ("cr", "cre"), ("cs", "cze"), ("cu", "chu"), ("cv", "chv"),
    ("cy", "wel"), ("da", "dan"), ("de", "ger"), ("dv", "div"), ("dz", "dzo"), ("ee", "ewe"),
    ("el", "gre"), ("en", "eng"), ("eo", "epo"), ("es", "spa"), ("et", "est"), ("eu", "baq"),
    ("fa", "per"), ("ff", "ful"), ("fi", "fin"), ("fj", "fij"), ("fo", "fao"), ("fr", "fre"),
    ("fy", "fry"), ("ga", "gle"), ("gd", "gla"), ("gl", "glg"), ("gn", "grn"), ("gu", "guj"),
    ("gv", "glv"), ("ha", "hau"), ("he", "heb"), ("hi", "hin"), ("ho", "hmo"), ("hr", "hrv"),
    ("ht", "hat"), ("hu", "hun"), ("hy", "arm"), ("hz", "her"), ("ia", "ina"), ("id", "ind"),
    ("ie", "ile"), ("ig", "ibo"), ("ii", "iii"), ("ik", "ipk"), ("io", "ido"), ("is", "ice"),
    ("it", "ita"), ("iu", "iku"), ("ja", "jpn"), ("jv", "jav"), ("ka", "geo"), ("kg", "kon"),
    ("ki", "kik"), ("kj", "kua"), ("kk", "kaz"), ("kl", "kal"), ("km", "khm"), ("kn", "kan"),
    ("ko", "kor"), ("kr", "kau"), ("ks", "kas"), ("ku", "kur"), ("kv", "kom"), ("kw", "cor"),
    ("ky", "kir"), ("la", "lat"), ("lb", "ltz"), ("lg", "lug"), ("li", "lim"), ("ln", "lin"),
    ("lo", "lao"), ("lt", "lit"), ("lu", "lub"), ("lv", "lav"), ("mg", "mlg"), ("mh", "mah"),
    ("mi", "mao"), ("mk", "mac"), ("ml", "mal"), ("mn", "mon"), ("mr", "mar"), ("ms", "may"),
    ("mt", "mlt"), ("my", "bur"), ("na", "nau"), ("nb", "nob"), ("nd", "nde"), ("ne", "nep"),
    ("ng", "ndo"), ("nl", "dut"), ("nn", "nno"), ("no", "nor"), ("nr", "nbl"), ("nv", "nav"),
    ("ny", "nya"), ("oc", "oci"), ("oj", "oji"), ("om", "orm"), ("or", "ori"), ("os", "oss"),
    ("pa", "pan"), ("pi", "pli"), ("pl", "pol"), ("ps", "pus"), ("pt", "por"), ("qu", "que"),
    ("rm", "roh"), ("rn", "run"), ("ro", "rum"), ("ru", "rus"), ("rw", "kin"), ("sa", "san"),
    ("sc", "srd"), ("sd", "snd"), ("se", "sme"), ("sg", "sag"), ("si", "sin"), ("sk", "slo"),
    ("sl", "slv"), ("sm", "smo"), ("sn", "sna"), ("so", "som"), ("sq", "alb"), ("sr", "srp"),
    ("ss", "ssw"), ("st", "sot"), ("su", "sun"), ("sv", "swe"), ("sw", "swa"), ("ta", "tam"),
    ("te", "tel"), ("tg", "tgk"), ("th", "tha"), ("ti", "tir"), ("tk", "tuk"), ("tl", "tgl"),
    ("tn", "tsn"), ("to", "ton"), ("tr", "tur"), ("ts", "tso"), ("tt", "tat"), ("tw", "twi"),
    ("ty", "tah"), ("ug", "uig"), ("uk", "ukr"), ("ur", "urd"), ("uz", "uzb"), ("ve", "ven"),
    ("vi", "vie"), ("vo", "vol"), ("wa", "wln"), ("wo", "wol"), ("xh", "xho"), ("yi", "yid"),
    ("yo", "yor"), ("za", "zha"), ("zh", "chi"), ("zu", "zul"),
];

/// ISO 639-2/T → /B, the other spelling a file may use.
const TERMINOLOGIC: [(&str, &str); 20] = [
    ("deu", "ger"), ("fra", "fre"), ("zho", "chi"), ("ces", "cze"), ("nld", "dut"), ("ell", "gre"),
    ("isl", "ice"), ("mkd", "mac"), ("msa", "may"), ("fas", "per"), ("ron", "rum"), ("slk", "slo"),
    ("bod", "tib"), ("cym", "wel"), ("hye", "arm"), ("eus", "baq"), ("mya", "bur"), ("kat", "geo"),
    ("sqi", "alb"), ("mri", "mao"),
];

/// A language tag as one comparable code (lowercase, ISO 639-2/B), so "ja",
/// "jpn", "ja-JP", and "deu"/"ger" all match their equivalents. `None` for no
/// usable language ("und", empty).
pub fn canonical_language(tag: &str) -> Option<String> {
    let tag = tag.trim().to_ascii_lowercase();
    // Drop a region or script ("pt-BR", "zh_Hant").
    let code = tag.split(['-', '_']).next().unwrap_or_default();
    if code.is_empty() || matches!(code, "und" | "unk" | "zxx" | "mul") {
        return None;
    }
    let code = TWO_TO_THREE.iter().find(|(two, _)| *two == code).map_or(code, |(_, three)| *three);
    let code = TERMINOLOGIC.iter().find(|(t, _)| *t == code).map_or(code, |(_, b)| *b);
    Some(code.to_owned())
}

/// Jellyfin index of the first embedded audio stream in `language`.
pub fn audio_stream_in(source: &MediaSource, language: &str) -> Option<i32> {
    let want = canonical_language(language)?;
    let mut audio: Vec<_> = source.media_streams.iter().filter(|s| s.stream_type == "Audio" && !s.is_external).collect();
    audio.sort_by_key(|s| s.index);
    audio.iter().find(|s| s.language.as_deref().and_then(canonical_language).as_deref() == Some(&want)).map(|s| s.index)
}

/// Map Jellyfin stream indices to mpv track ids. mpv numbers embedded tracks
/// per type in container order (the order of Jellyfin's indices), and
/// numbers `sub-files` after the embedded subtitles. The audio track is, in
/// order: the explicit choice, the first track in `language` (what the user
/// last picked for this show), the server's default.
pub fn plan_tracks(source: &MediaSource, opts: PlayOptions, language: Option<&str>) -> TrackPlan {
    let mut streams: Vec<_> = source.media_streams.iter().collect();
    streams.sort_by_key(|s| s.index);
    let audio: Vec<_> = streams.iter().filter(|s| s.stream_type == "Audio" && !s.is_external).collect();
    let subs_embedded: Vec<_> = streams.iter().filter(|s| s.stream_type == "Subtitle" && !s.is_external).collect();
    let subs_external: Vec<_> = streams.iter().filter(|s| s.stream_type == "Subtitle" && s.is_external).collect();

    let in_language = language.and_then(|l| audio_stream_in(source, l));
    let audio_index = opts.audio_index.or(in_language).or(source.default_audio_stream_index);
    let subtitle_index = opts.subtitle_index.or(source.default_subtitle_stream_index);
    let audio_track = match audio_index {
        Some(i) => audio.iter().position(|s| s.index == i).map_or(Track::Auto, |p| Track::Id(p as i64 + 1)),
        None => Track::Auto,
    };
    let subtitle_track = match subtitle_index {
        Some(-1) => Track::Off,
        Some(i) => {
            if let Some(p) = subs_embedded.iter().position(|s| s.index == i) {
                Track::Id(p as i64 + 1)
            } else if let Some(p) = subs_external.iter().position(|s| s.index == i) {
                Track::Id((subs_embedded.len() + p) as i64 + 1)
            } else {
                Track::Auto
            }
        }
        None => Track::Auto,
    };
    TrackPlan {
        audio: audio_track,
        subtitle: subtitle_track,
        external_subs: subs_external.iter().map(|s| (s.index, s.codec.clone().unwrap_or_default())).collect(),
        audio_index,
        subtitle_index,
    }
}

fn title_of(item: &BaseItem) -> String {
    match (&item.series_name, item.parent_index_number, item.index_number) {
        (Some(series), Some(s), Some(e)) => format!("{series} – S{s:02}E{e:02} – {}", item.name),
        _ => item.name.clone(),
    }
}

/// Series → its next-up episode (or the very first one).
async fn resolve_playable(client: &JellyfinClient, item_id: &str) -> Result<BaseItem> {
    let item = client.item(item_id).await?;
    let item = if item.item_type == "Series" {
        let next = match client.series_next_up(&item.id).await? {
            Some(ep) => Some(ep),
            None => match client.seasons(&item.id).await?.first() {
                Some(season) => client.episodes(&item.id, &season.id).await?.into_iter().next(),
                None => None,
            },
        };
        let ep = next.ok_or_else(|| AppError::Other(format!("“{}” has no episodes", item.name)))?;
        client.item(&ep.id).await?
    } else {
        item
    };
    if item.media_type.as_deref() != Some("Video") {
        return Err(AppError::Other(format!("“{}” is not directly playable yet", item.name)));
    }
    Ok(item)
}

/// Start playing `item_id` in the player and spawn its Jellyfin reporter.
/// Boxed: `start` and `report` (autoplay) call each other.
pub fn start<R: Runtime>(
    app: AppHandle<R>,
    item_id: String,
    opts: PlayOptions,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
    Box::pin(start_inner(app, item_id, opts))
}

async fn start_inner<R: Runtime>(app: AppHandle<R>, item_id: String, opts: PlayOptions) -> Result<()> {
    let state = app.state::<AppState>();
    let client = state.client().await?;
    let item = resolve_playable(&client, &item_id).await?;

    // Resume point stored by Jellyfin (ours, reported below, or another
    // client's), unless the caller says where (switching quality).
    let start_seconds = match opts.start_seconds {
        Some(s) => Some(s).filter(|s| *s > 0.0),
        None => item
            .user_data
            .as_ref()
            .map(|u| u.playback_position_ticks as f64 / TICKS_PER_SECOND)
            .filter(|s| *s > MIN_RESUME_SECONDS),
    };
    let source = item.media_sources.first().cloned().unwrap_or_default();
    let media_source_id = if source.id.is_empty() { item.id.clone() } else { source.id.clone() };
    let key = subtitles::delay_key(&item);
    let saved_language = state.config.lock().await.audio_languages.get(&key).cloned();
    let plan = plan_tracks(&source, opts, saved_language.as_deref());
    // Picking a track on the details page is a choice for the whole show too.
    if let Some(chosen) = opts.audio_index.and_then(|i| source.media_streams.iter().find(|s| s.index == i && s.stream_type == "Audio")) {
        if let Some(lang) = chosen.language.as_deref().and_then(canonical_language) {
            save_audio_language(&state, &key, &lang).await;
        }
    }
    let (style, embedded_wanted, quality) = {
        let cfg = state.config.lock().await;
        (cfg.subtitle_style(), cfg.embedded_player(), cfg.quality.unwrap_or_default())
    };
    let play_session_id = uuid::Uuid::new_v4().simple().to_string();

    // Direct play: the file, its embedded tracks, external subtitle files.
    // Transcoded: Jellyfin's HLS with the chosen audio track, subtitles as
    // files (or burned in).
    let (url, audio, subtitle, sub_list) = match quality.limits() {
        None => (client.stream_url(&item.id, &media_source_id)?, plan.audio, plan.subtitle, plan.external_subs.clone()),
        Some((max_height, video_bitrate)) => {
            let subs = plan_transcoded_subs(&source, plan.subtitle_index);
            let url = client.hls_url(&HlsRequest {
                item_id: item.id.clone(),
                media_source_id: media_source_id.clone(),
                play_session_id: play_session_id.clone(),
                max_height,
                video_bitrate,
                audio_index: plan.audio_index,
                burn_subtitle: subs.burn,
            })?;
            (url, Track::Auto, subs.subtitle, subs.files)
        }
    };
    let sub_files = sub_list
        .iter()
        .map(|(index, codec)| client.subtitle_url(&item.id, &media_source_id, *index, codec).map(|u| u.to_string()))
        .collect::<Result<Vec<_>>>()?;
    let external_subs = external_subtitles(&source, &sub_list, &sub_files);
    let choice = TrackChoice { quality, audio_index: plan.audio_index, subtitle_index: plan.subtitle_index };

    // HDR plays in the app where its video surface can show HDR; elsewhere
    // (Linux without a colour-managed Wayland compositor) in mpv's own
    // window. A transcode is SDR H.264.
    let hdr = source.media_streams.iter().any(|s| {
        s.stream_type == "Video" && s.video_range.as_deref().is_some_and(|r| r.eq_ignore_ascii_case("HDR"))
    });
    let embedded = embedded_wanted
        && crate::player::embed::available()
        && (!hdr || quality.limits().is_some() || crate::player::embed::hdr_capable().await);
    let events = state.player.subscribe();
    state
        .player
        .play(PlayRequest {
            url: url.to_string(),
            http_headers: vec![format!("Authorization: {}", client.auth_header())],
            title: title_of(&item),
            start_seconds,
            audio,
            subtitle,
            sub_files,
            options: style.mpv_properties(),
            embedded,
        })
        .await?;
    let markers = server_markers(&client, &item).await;
    tokio::spawn(report(
        app.clone(),
        client,
        events,
        item,
        media_source_id,
        start_seconds.unwrap_or(0.0),
        markers,
        Started { play_session_id, external_subs, choice },
    ));
    Ok(())
}

/// What `start` hands its reporter.
struct Started {
    /// Shared with the HLS URL, so stopping the session ends the transcode.
    play_session_id: String,
    external_subs: Vec<ExternalSubtitle>,
    choice: TrackChoice,
}

/// Quality and tracks this playback started with.
struct TrackChoice {
    quality: Quality,
    audio_index: Option<i32>,
    subtitle_index: Option<i32>,
}

/// Jellyfin's language and title for each subtitle file given to mpv
/// (`subs` as (Jellyfin index, codec), in the same order as `urls`).
fn external_subtitles(source: &MediaSource, subs: &[(i32, String)], urls: &[String]) -> Vec<ExternalSubtitle> {
    subs.iter()
        .zip(urls)
        .map(|((index, _), url)| {
            let stream = source.media_streams.iter().find(|s| s.index == *index);
            ExternalSubtitle {
                index: *index,
                url: url.clone(),
                language: stream.and_then(|s| s.language.clone()).filter(|l| !l.is_empty()),
                title: stream.and_then(|s| s.title.clone()).filter(|t| !t.is_empty()),
                forced: stream.is_some_and(|s| s.is_forced),
            }
        })
        .collect()
}

/// Where the intro and the credits are, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Markers {
    pub intro: Option<(f64, f64)>,
    pub credits: Option<f64>,
}

impl Markers {
    /// Fill whatever is still unknown from `other`.
    fn or(self, other: Markers) -> Markers {
        Markers { intro: self.intro.or(other.intro), credits: self.credits.or(other.credits) }
    }
    fn complete(&self) -> bool {
        self.intro.is_some() && self.credits.is_some()
    }
}

/// Markers from the server: Intro/Outro media segments (needs a segment
/// provider plugin), then Jellyfin's chapters. Gaps are filled later from the
/// file's own chapters, read by the player.
async fn server_markers(client: &JellyfinClient, item: &BaseItem) -> Markers {
    let Some(runtime) = item.run_time_ticks.map(|t| t as f64 / TICKS_PER_SECOND) else { return Markers::default() };
    let mut m = Markers::default();
    for seg in client.segments(&item.id).await.unwrap_or_default() {
        let (start, end) = (seg.start_ticks as f64 / TICKS_PER_SECOND, seg.end_ticks as f64 / TICKS_PER_SECOND);
        match seg.segment_type.as_str() {
            "Intro" if end > start && start < runtime * 0.5 => m.intro = m.intro.or(Some((start, end))),
            "Outro" if start > runtime * 0.5 && start < runtime => m.credits = m.credits.or(Some(start)),
            _ => {}
        }
    }
    let chapters: Vec<_> = item
        .chapters
        .iter()
        .map(|c| (c.name.clone(), c.start_position_ticks as f64 / TICKS_PER_SECOND))
        .collect();
    m.or(markers_from_chapters(&chapters, runtime))
}

pub fn markers_from_chapters(chapters: &[(Option<String>, f64)], runtime: f64) -> Markers {
    Markers { intro: intro_from_chapters(chapters, runtime), credits: credits_from_chapters(chapters, runtime) }
}

fn is_intro_chapter(name: &str) -> bool {
    let n = name.to_lowercase();
    ["opening", "intro", "générique de début", "generique de debut"].iter().any(|k| n.contains(k))
        || n.split(|c: char| !c.is_alphanumeric()).any(|w| w == "op")
}

/// Intro from chapters: one named like an opening, else (generic names) the
/// first chapter starting in the first 5 minutes that lasts 55–125 s — a
/// typical opening song / title sequence, with or without a cold open before.
pub fn intro_from_chapters(chapters: &[(Option<String>, f64)], runtime: f64) -> Option<(f64, f64)> {
    let mut sorted: Vec<_> = chapters.iter().collect();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let spans: Vec<(Option<&str>, f64, f64)> = sorted
        .iter()
        .enumerate()
        .map(|(i, (name, t))| (name.as_deref(), *t, sorted.get(i + 1).map_or(runtime, |n| n.1)))
        .collect();
    let early = |start: f64| start <= 300.0_f64.min(runtime * 0.25);
    spans
        .iter()
        .find(|(name, start, end)| name.is_some_and(is_intro_chapter) && early(*start) && end > start)
        .or_else(|| spans.iter().find(|(_, start, end)| early(*start) && (55.0..=125.0).contains(&(end - start))))
        .map(|(_, start, end)| (*start, *end))
}

/// Words that mark an ending/credits chapter. "ed" must match a whole word.
fn is_credits_chapter(name: &str) -> bool {
    let n = name.to_lowercase();
    ["credit", "outro", "générique", "generique", "ending", "end titles"].iter().any(|k| n.contains(k))
        || n.split(|c: char| !c.is_alphanumeric()).any(|w| w == "ed")
}

/// Credits start from chapters: a chapter named like credits, else (generic
/// names like "Chapter 05") the earliest chapter starting in the last 4
/// minutes and after 80% of the runtime — e.g. anime ED before the preview.
pub fn credits_from_chapters(chapters: &[(Option<String>, f64)], runtime: f64) -> Option<f64> {
    let plausible = |t: f64| t > runtime * 0.5 && t < runtime - 5.0;
    let named = chapters
        .iter()
        .filter(|(name, t)| name.as_deref().is_some_and(is_credits_chapter) && plausible(*t))
        .map(|(_, t)| *t)
        .reduce(f64::min);
    named.or_else(|| {
        chapters
            .iter()
            .map(|(_, t)| *t)
            .filter(|t| *t >= runtime - 240.0 && *t >= runtime * 0.8 && plausible(*t))
            .reduce(f64::min)
    })
}

const AUTOPLAY_SECONDS: f64 = 5.0;
const MSG_NOW: &str = "jellyrust-next-now";
const MSG_DISMISS: &str = "jellyrust-next-dismiss";
const MSG_SKIP_INTRO: &str = "jellyrust-skip-intro";
// Fill animation frame rate.
const TICK: Duration = Duration::from_millis(100);

/// Episode after `item` in its series, if any.
async fn next_episode(client: &JellyfinClient, item: &BaseItem) -> Option<BaseItem> {
    if item.item_type != "Episode" {
        return None;
    }
    let series_id = item.series_id.as_deref()?;
    client.episodes_from(series_id, &item.id, 2).await.ok()?.into_iter().nth(1)
}

/// The on-screen "Next Episode" countdown.
struct Countdown {
    deadline: Instant,
}

async fn show_countdown(state: &AppState, cd: &Countdown) {
    let left = cd.deadline.saturating_duration_since(Instant::now()).as_secs_f64();
    let fill = 1.0 - left / AUTOPLAY_SECONDS;
    let _ = state.player.show_button(ButtonKind::NextEpisode, Some(fill)).await;
}

async fn begin_countdown(state: &AppState) -> Countdown {
    let _ = state.player.bind_key("ENTER", MSG_NOW).await;
    let _ = state.player.bind_key("ESC", MSG_DISMISS).await;
    let _ = state.player.bind_click(true).await;
    let cd = Countdown { deadline: Instant::now() + Duration::from_secs_f64(AUTOPLAY_SECONDS) };
    show_countdown(state, &cd).await;
    cd
}

async fn end_countdown(state: &AppState) {
    let _ = state.player.show_button(ButtonKind::NextEpisode, None).await;
    let _ = state.player.bind_click(false).await;
    // mpv defaults: Esc leaves fullscreen, Enter is unbound.
    let _ = state.player.rebind_key("ESC", "set fullscreen no").await;
    let _ = state.player.rebind_key("ENTER", "ignore").await;
}

async fn hide_skip_intro(state: &AppState) {
    let _ = state.player.show_button(ButtonKind::SkipIntro, None).await;
    let _ = state.player.bind_click(false).await;
    let _ = state.player.rebind_key("ENTER", "ignore").await;
}

/// Tell the UI what's playing (`None` once nothing is).
async fn publish_now_playing<R: Runtime>(app: &AppHandle<R>, np: Option<NowPlaying>) {
    let state = app.state::<AppState>();
    *state.now_playing.lock().await = np.clone();
    let _ = app.emit("now-playing", np);
}

async fn save_delay(state: &AppState, key: &str, seconds: f64) {
    let mut cfg = state.config.lock().await;
    if seconds == 0.0 {
        cfg.subtitle_delays.remove(key);
    } else {
        cfg.subtitle_delays.insert(key.to_owned(), seconds);
    }
    if let Err(e) = cfg.save(&state.config_dir) {
        eprintln!("[playback] saving subtitle delay failed: {e}");
    }
}

async fn save_audio_language(state: &AppState, key: &str, language: &str) {
    let mut cfg = state.config.lock().await;
    if cfg.audio_languages.get(key).map(String::as_str) == Some(language) {
        return;
    }
    cfg.audio_languages.insert(key.to_owned(), language.to_owned());
    if let Err(e) = cfg.save(&state.config_dir) {
        eprintln!("[playback] saving audio language failed: {e}");
    }
}

/// Track changes this soon after the file loads are the player's own
/// selection, not the user's.
const AUDIO_SETTLE: Duration = Duration::from_secs(2);

#[derive(PartialEq)]
enum Outcome {
    /// User stopped / replaced / closed the player.
    Stopped,
    /// File reached its end.
    Ended,
    /// Countdown finished or "play now": go to the next episode.
    Next,
}

#[allow(clippy::too_many_arguments)]
async fn report<R: Runtime>(
    app: AppHandle<R>,
    client: JellyfinClient,
    mut events: Receiver<PlayerEvent>,
    item: BaseItem,
    media_source_id: String,
    start_seconds: f64,
    markers: Markers,
    started: Started,
) {
    let Started { play_session_id, external_subs, choice } = started;
    let state = app.state::<AppState>();
    let mut markers = markers;
    let mut intro_shown = false;
    // Latest chapter list from the player; may arrive just before FileLoaded.
    let mut file_chapters: Option<Vec<(Option<String>, f64)>> = None;
    let runtime = item.run_time_ticks.map(|t| t as f64 / TICKS_PER_SECOND);
    let mut r = PlaybackReport {
        item_id: item.id.clone(),
        media_source_id,
        play_session_id,
        position_ticks: (start_seconds * TICKS_PER_SECOND) as i64,
        is_paused: false,
    };
    let autoplay = state.config.lock().await.autoplay_next();
    let mut next: Option<BaseItem> = None;
    let mut loaded = false;
    let mut last_progress = Instant::now();
    let mut countdown: Option<Countdown> = None;
    let mut dismissed = false;
    let mut outcome = Outcome::Stopped;
    let mut load_failed = false;
    // Subtitle track codec; may change before FileLoaded.
    let mut sub_codec: Option<String> = None;
    // Language of the audio track playing, and when our file loaded.
    let mut audio_lang: Option<String> = None;
    let mut loaded_at = Instant::now();
    let mut now = NowPlaying {
        session: r.play_session_id.clone(),
        title: title_of(&item),
        delay_title: item.series_name.clone().unwrap_or_else(|| item.name.clone()),
        delay_key: subtitles::delay_key(&item),
        delay: 0.0,
        subtitles_on: false,
        image_subtitles: false,
        item_id: item.id.clone(),
        series_id: item.series_id.clone(),
        season_id: item.season_id.clone(),
        next_id: None,
        external_subs,
        quality: choice.quality,
        qualities: crate::quality::Quality::presets(),
        audio_index: choice.audio_index,
        subtitle_index: choice.subtitle_index,
    };
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let log = |what: &str, res: Result<()>| {
        if let Err(e) = res {
            eprintln!("[playback] {what} report failed: {e}");
        }
    };

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if !loaded { continue; }
                if last_progress.elapsed() >= PROGRESS_EVERY {
                    log("progress", client.report_progress(&r, "TimeUpdate").await);
                    last_progress = Instant::now();
                }
                if let Some(cd) = countdown.as_ref() {
                    if Instant::now() >= cd.deadline {
                        outcome = Outcome::Next;
                        break;
                    }
                    show_countdown(&state, cd).await;
                }
            }
            ev = events.recv() => {
                let ev = match ev {
                    Ok(ev) => ev,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => PlayerEvent::Exited,
                };
                match ev {
                    // Events before our file is loaded belong to the previous file.
                    PlayerEvent::FileLoaded if !loaded => {
                        loaded = true;
                        loaded_at = Instant::now();
                        state.playing.fetch_add(1, SeqCst);
                        // Per-title delay, set now that the previous file's
                        // reporter has finished (it would save it as its own).
                        now.delay = state.config.lock().await.subtitle_delay(&now.delay_key);
                        let _ = state.player.set_property("sub-delay", serde_json::json!(now.delay)).await;
                        now.subtitles_on = sub_codec.is_some();
                        now.image_subtitles = sub_codec.as_deref().is_some_and(subtitles::is_image_codec);
                        // The player's Next button needs it even without autoplay.
                        let following = next_episode(&client, &item).await;
                        now.next_id = following.as_ref().map(|e| e.id.clone());
                        publish_now_playing(&app, Some(now.clone())).await;
                        log("start", client.report_start(&r).await);
                        last_progress = Instant::now();
                        if autoplay {
                            next = following;
                        }
                        if !markers.complete() {
                            if let (Some(ch), Some(rt)) = (file_chapters.as_ref(), runtime) {
                                markers = markers.or(markers_from_chapters(ch, rt));
                            }
                        }
                        eprintln!(
                            "[playback] {}: {markers:?}, next: {:?}",
                            title_of(&item),
                            next.as_ref().map(title_of)
                        );
                    }
                    PlayerEvent::Position(secs) if loaded => {
                        r.position_ticks = (secs * TICKS_PER_SECOND) as i64;
                        // "Skip Intro" while inside the intro.
                        if let Some((start, end)) = markers.intro {
                            let inside = secs >= start && secs < end - 1.0;
                            if inside && !intro_shown {
                                intro_shown = true;
                                let _ = state.player.bind_key("ENTER", MSG_SKIP_INTRO).await;
                                let _ = state.player.bind_click(true).await;
                                let _ = state.player.show_button(ButtonKind::SkipIntro, Some(0.0)).await;
                            } else if !inside && intro_shown {
                                intro_shown = false;
                                hide_skip_intro(&state).await;
                            }
                        }
                        match (markers.credits, countdown.is_some()) {
                            // Credits reached: show the card (playback continues).
                            (Some(c), false) if secs >= c && !dismissed => {
                                if next.is_some() {
                                    countdown = Some(begin_countdown(&state).await);
                                }
                            }
                            // Seeked back before the credits: hide it again.
                            (Some(c), true) if secs < c - 2.0 => {
                                countdown = None;
                                end_countdown(&state).await;
                            }
                            _ => {}
                        }
                    }
                    // File chapters (often missing from Jellyfin's metadata).
                    PlayerEvent::Chapters(ch) => {
                        if loaded && !markers.complete() {
                            if let Some(rt) = runtime {
                                markers = markers.or(markers_from_chapters(&ch, rt));
                                eprintln!("[playback] markers with file chapters: {markers:?}");
                            }
                        }
                        file_chapters = Some(ch);
                    }
                    PlayerEvent::SubDelay(d) if loaded => {
                        let d = subtitles::round_delay(d);
                        if d != now.delay {
                            now.delay = d;
                            save_delay(&state, &now.delay_key, d).await;
                            publish_now_playing(&app, Some(now.clone())).await;
                        }
                    }
                    // The user switched audio track in the player: remember the
                    // language for this show's next episodes.
                    PlayerEvent::AudioLang(l) => {
                        let l = l.as_deref().and_then(canonical_language);
                        if loaded && l != audio_lang && loaded_at.elapsed() >= AUDIO_SETTLE {
                            if let Some(lang) = l.as_deref() {
                                save_audio_language(&state, &now.delay_key, lang).await;
                            }
                        }
                        audio_lang = l;
                    }
                    PlayerEvent::SubCodec(c) => {
                        sub_codec = c;
                        if loaded {
                            now.subtitles_on = sub_codec.is_some();
                            now.image_subtitles = sub_codec.as_deref().is_some_and(subtitles::is_image_codec);
                            publish_now_playing(&app, Some(now.clone())).await;
                        }
                    }
                    PlayerEvent::Click(x, y) if countdown.is_some() && state.player.hits_button(x, y) => {
                        outcome = Outcome::Next;
                        break;
                    }
                    PlayerEvent::Click(x, y) if intro_shown && state.player.hits_button(x, y) => {
                        if let Some((_, end)) = markers.intro {
                            let _ = state.player.seek(end).await;
                        }
                        intro_shown = false;
                        hide_skip_intro(&state).await;
                    }
                    PlayerEvent::Message(m) if intro_shown && m == MSG_SKIP_INTRO => {
                        if let Some((_, end)) = markers.intro {
                            let _ = state.player.seek(end).await;
                        }
                        intro_shown = false;
                        hide_skip_intro(&state).await;
                    }
                    PlayerEvent::Paused(p) if loaded && p != r.is_paused => {
                        r.is_paused = p;
                        log("progress", client.report_progress(&r, if p { "Pause" } else { "Unpause" }).await);
                        last_progress = Instant::now();
                    }
                    PlayerEvent::Message(m) if countdown.is_some() && m == MSG_NOW => {
                        outcome = Outcome::Next;
                        break;
                    }
                    PlayerEvent::Message(m) if countdown.is_some() && m == MSG_DISMISS => {
                        countdown = None;
                        dismissed = true;
                        end_countdown(&state).await;
                    }
                    PlayerEvent::EndFile { reason } if loaded => {
                        outcome = match reason.as_str() {
                            // Credits shorter than the countdown: just go on.
                            "eof" if countdown.is_some() => Outcome::Next,
                            "eof" => Outcome::Ended,
                            _ => Outcome::Stopped,
                        };
                        break;
                    }
                    // Our file failed to open (a replaced file ends with "stop").
                    PlayerEvent::EndFile { reason } if !loaded && reason == "error" => {
                        load_failed = true;
                        break;
                    }
                    PlayerEvent::FileLoaded if loaded => break,
                    PlayerEvent::Exited => break,
                    _ => {}
                }
            }
        }
    }

    if countdown.is_some() {
        end_countdown(&state).await;
    }
    if loaded {
        let ours = state.now_playing.lock().await.as_ref().is_some_and(|n| n.session == now.session);
        if ours {
            publish_now_playing(&app, None).await;
        }
    }
    if intro_shown {
        hide_skip_intro(&state).await;
    }
    if load_failed {
        let msg = format!("Couldn't play “{}”: the file can't be read", title_of(&item));
        eprintln!("[playback] {msg}");
        let _ = app.emit("playback-error", &msg);
        let _ = state.player.show_message(&msg, 4000).await;
        tokio::time::sleep(Duration::from_secs(4)).await;
        if state.playing.load(SeqCst) == 0 {
            let _ = state.player.stop().await;
            if state.quit_when_idle.load(SeqCst) {
                app.exit(0);
            }
        }
        return;
    }
    if !loaded {
        return;
    }
    log("stopped", client.report_stopped(&r).await);

    // Watched (finished, reached the credits, or most of it): remember it in
    // the app's history so recommendations keep it after the file is deleted.
    let pos = r.position_ticks as f64 / TICKS_PER_SECOND;
    let watched = outcome != Outcome::Stopped
        || markers.credits.is_some_and(|c| pos >= c)
        || runtime.is_some_and(|rt| rt > 0.0 && pos >= rt * 0.85);
    if watched {
        crate::discover::record_watched(&state, &client, &item).await;
    }

    // No credits marker: show the card on the (idle) player once the file ends.
    if outcome == Outcome::Ended && !dismissed && markers.credits.is_none() {
        if next.is_some() {
            outcome = idle_countdown(&state, &mut events).await;
        }
    }

    let mut continuing = false;
    if outcome == Outcome::Next {
        if let Some(n) = next.take() {
            // Skipping the credits still counts as watched.
            log("mark played", client.set_played(&item.id, true).await);
            match start(app.clone(), n.id.clone(), PlayOptions::default()).await {
                Ok(()) => continuing = true,
                Err(e) => eprintln!("[playback] autoplay failed: {e}"),
            }
        }
    }
    if !continuing && outcome != Outcome::Stopped {
        let _ = state.player.stop().await;
    }

    let still_playing = state.playing.fetch_sub(1, SeqCst) > 1 || continuing;
    // Window was closed mid-playback: now that it's over, quit for real.
    if !still_playing && state.quit_when_idle.load(SeqCst) {
        let _ = state.player.stop().await;
        app.exit(0);
        return;
    }
    let _ = app.emit("playback-stopped", &item.id);
}

/// Countdown on the idle player after the file ended (no credits marker).
async fn idle_countdown(state: &AppState, events: &mut Receiver<PlayerEvent>) -> Outcome {
    let cd = begin_countdown(state).await;
    let mut ticker = tokio::time::interval(TICK);
    let outcome = loop {
        tokio::select! {
            _ = ticker.tick() => {
                if Instant::now() >= cd.deadline { break Outcome::Next; }
                show_countdown(state, &cd).await;
            }
            ev = events.recv() => match ev {
                Ok(PlayerEvent::Message(m)) if m == MSG_NOW => break Outcome::Next,
                Ok(PlayerEvent::Click(x, y)) if state.player.hits_button(x, y) => break Outcome::Next,
                Ok(PlayerEvent::Message(m)) if m == MSG_DISMISS => break Outcome::Ended,
                Ok(PlayerEvent::Exited) | Err(RecvError::Closed) => break Outcome::Stopped,
                Ok(PlayerEvent::EndFile { reason }) if reason == "quit" => break Outcome::Stopped,
                _ => {}
            },
        }
    };
    end_countdown(state).await;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jellyfin::models::MediaStream;

    fn stream(index: i32, kind: &str, external: bool, codec: &str) -> MediaStream {
        MediaStream {
            index,
            stream_type: kind.into(),
            is_external: external,
            codec: Some(codec.into()),
            ..Default::default()
        }
    }

    fn source() -> MediaSource {
        MediaSource {
            id: "ms".into(),
            media_streams: vec![
                stream(0, "Video", false, "hevc"),
                stream(1, "Audio", false, "eac3"),
                stream(2, "Audio", false, "aac"),
                stream(3, "Subtitle", false, "pgssub"),
                stream(4, "Subtitle", false, "subrip"),
                stream(5, "Subtitle", true, "subrip"),
            ],
            default_audio_stream_index: Some(2),
            default_subtitle_stream_index: Some(-1),
            ..Default::default()
        }
    }

    #[test]
    fn transcode_keeps_text_subtitles_switchable_and_burns_images() {
        // 3: PGS (embedded), 4: SRT (embedded), 5: SRT (external).
        let text = plan_transcoded_subs(&source(), Some(5));
        assert_eq!(text.files, vec![(4, "subrip".to_string()), (5, "subrip".to_string())]);
        assert_eq!((text.subtitle, text.burn), (Track::Id(2), None));
        assert_eq!(plan_transcoded_subs(&source(), Some(3)).subtitle, Track::Off);
        assert_eq!(plan_transcoded_subs(&source(), Some(3)).burn, Some(3));
        assert_eq!(plan_transcoded_subs(&source(), Some(-1)).subtitle, Track::Off);
        assert_eq!(plan_transcoded_subs(&source(), None).subtitle, Track::Auto);
    }

    #[test]
    fn names_external_subtitles_from_jellyfin() {
        let mut src = source();
        src.media_streams[5].language = Some("fre".into());
        src.media_streams[5].is_forced = true;
        let plan = plan_tracks(&src, PlayOptions::default(), None);
        let subs = external_subtitles(&src, &plan.external_subs, &["http://s/5/Stream.srt".into()]);
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].url, "http://s/5/Stream.srt");
        assert_eq!(subs[0].language.as_deref(), Some("fre"));
        assert_eq!(subs[0].title, None);
        assert!(subs[0].forced);
    }

    #[test]
    fn finds_credits_in_generic_anime_chapters() {
        // Hunter x Hunter S01E04: OP, A, B, ED (22:00), preview (23:20), end 23:36.
        let ch: Vec<_> = [0.0, 34.0, 114.0, 779.0, 1320.0, 1400.0]
            .iter()
            .enumerate()
            .map(|(i, t)| (Some(format!("Chapter {:02}", i + 1)), *t))
            .collect();
        assert_eq!(credits_from_chapters(&ch, 1416.0), Some(1320.0));
        // A named chapter wins over position.
        let named = vec![(Some("Intro".into()), 0.0), (Some("Ending".into()), 1300.0), (None, 1390.0)];
        assert_eq!(credits_from_chapters(&named, 1416.0), Some(1300.0));
        // Nothing near the end: unknown.
        assert_eq!(credits_from_chapters(&[(None, 0.0), (None, 600.0)], 1416.0), None);
    }

    fn generic(times: &[f64]) -> Vec<(Option<String>, f64)> {
        times.iter().enumerate().map(|(i, t)| (Some(format!("Chapter {:02}", i + 1)), *t)).collect()
    }

    #[test]
    fn finds_intro_with_and_without_cold_open() {
        // HxH S1E1: opening first (0:00–1:19).
        let e1 = generic(&[0.0, 79.0, 649.0, 1319.0, 1399.0]);
        assert_eq!(intro_from_chapters(&e1, 1415.0), Some((0.0, 79.0)));
        // HxH S1E2: 34 s cold open, then the opening (0:34–1:54).
        let e2 = generic(&[0.0, 34.0, 114.0, 802.0, 1320.0, 1400.0]);
        assert_eq!(intro_from_chapters(&e2, 1416.0), Some((34.0, 114.0)));
        let m = markers_from_chapters(&e2, 1416.0);
        assert_eq!(m, Markers { intro: Some((34.0, 114.0)), credits: Some(1320.0) });
        // Named opening wins; no plausible chapter → none.
        let named = vec![(Some("Prologue".into()), 0.0), (Some("Opening".into()), 200.0), (None, 230.0)];
        assert_eq!(intro_from_chapters(&named, 2400.0), Some((200.0, 230.0)));
        assert_eq!(intro_from_chapters(&generic(&[0.0, 600.0]), 2400.0), None);
    }

    #[test]
    fn recognises_credits_chapters() {
        assert!(is_credits_chapter("ED"));
        assert!(!is_credits_chapter("Bedroom"));
        assert!(is_credits_chapter("End Credits"));
        assert!(is_credits_chapter("Générique de fin"));
        assert!(is_credits_chapter("Outro"));
        assert!(!is_credits_chapter("Chapter 12"));
    }

    #[test]
    fn uses_server_defaults() {
        let p = plan_tracks(&source(), PlayOptions::default(), None);
        assert_eq!(p.audio, Track::Id(2));
        assert_eq!(p.subtitle, Track::Off);
        assert_eq!(p.external_subs, vec![(5, "subrip".to_string())]);
    }

    #[test]
    fn maps_explicit_choices_to_mpv_ids() {
        let embedded = plan_tracks(&source(), PlayOptions { audio_index: Some(1), subtitle_index: Some(4), ..Default::default() }, None);
        assert_eq!((embedded.audio, embedded.subtitle), (Track::Id(1), Track::Id(2)));
        // External subs come after the 2 embedded ones.
        let external = plan_tracks(&source(), PlayOptions { audio_index: None, subtitle_index: Some(5), ..Default::default() }, None);
        assert_eq!(external.subtitle, Track::Id(3));
        let unknown = plan_tracks(&source(), PlayOptions { audio_index: Some(9), subtitle_index: Some(9), ..Default::default() }, None);
        assert_eq!((unknown.audio, unknown.subtitle), (Track::Auto, Track::Auto));
    }

    #[test]
    fn starts_in_the_saved_language() {
        let mut src = source();
        for (i, lang) in [(1, "eng"), (2, "jpn")] {
            src.media_streams.iter_mut().find(|s| s.index == i).unwrap().language = Some(lang.into());
        }
        src.default_audio_stream_index = Some(1); // the server prefers English
        // The saved language beats the server default (even as mpv's "ja")...
        assert_eq!(plan_tracks(&src, PlayOptions::default(), Some("ja")).audio, Track::Id(2));
        assert_eq!(plan_tracks(&src, PlayOptions::default(), Some("jpn")).audio, Track::Id(2));
        // ...an explicit choice beats both...
        let explicit = PlayOptions { audio_index: Some(1), ..Default::default() };
        assert_eq!(plan_tracks(&src, explicit, Some("jpn")).audio, Track::Id(1));
        // ...and a language this file lacks falls back to the default.
        assert_eq!(plan_tracks(&src, PlayOptions::default(), Some("fre")).audio, Track::Id(1));
    }

    #[test]
    fn languages_compare_across_spellings() {
        assert_eq!(canonical_language("DEU"), canonical_language("ger"));
        // mpv says "ja" where Jellyfin says "jpn".
        assert_eq!(canonical_language("ja"), canonical_language("jpn"));
        assert_eq!(canonical_language("pt-BR"), Some("por".into()));
        assert_eq!(canonical_language("zh_Hant"), canonical_language("zho"));
        assert_eq!(canonical_language(" jpn "), Some("jpn".into()));
        assert_eq!(canonical_language("und"), None);
        assert_eq!(canonical_language(""), None);
    }
}
