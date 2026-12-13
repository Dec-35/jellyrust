//! Subset of the Jellyfin DTOs we use. Deserialized from Jellyfin's PascalCase,
//! serialized to the front end as camelCase.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"))]
pub struct PublicSystemInfo {
    pub server_name: String,
    pub version: String,
    pub id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthResult {
    pub user: AuthUser,
    pub access_token: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthUser {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub policy: UserPolicy,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserPolicy {
    pub is_administrator: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct UserData {
    pub played: bool,
    pub playback_position_ticks: i64,
    pub played_percentage: Option<f64>,
    pub unplayed_item_count: Option<u32>,
    pub is_favorite: bool,
    /// ISO 8601, UTC.
    pub last_played_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct BaseItem {
    pub id: String,
    pub name: String,
    #[serde(rename(deserialize = "Type", serialize = "type"))]
    pub item_type: String,
    pub media_type: Option<String>,
    pub collection_type: Option<String>,
    pub overview: Option<String>,
    pub production_year: Option<i32>,
    pub run_time_ticks: Option<i64>,
    pub community_rating: Option<f64>,
    pub official_rating: Option<String>,
    pub index_number: Option<i32>,
    pub parent_index_number: Option<i32>,
    pub series_id: Option<String>,
    pub series_name: Option<String>,
    pub series_primary_image_tag: Option<String>,
    pub image_tags: HashMap<String, String>,
    pub backdrop_image_tags: Vec<String>,
    pub parent_backdrop_item_id: Option<String>,
    pub parent_backdrop_image_tags: Vec<String>,
    pub parent_thumb_item_id: Option<String>,
    pub parent_thumb_image_tag: Option<String>,
    pub parent_logo_item_id: Option<String>,
    pub parent_logo_image_tag: Option<String>,
    pub primary_image_aspect_ratio: Option<f64>,
    pub user_data: Option<UserData>,
    pub season_id: Option<String>,
    pub season_name: Option<String>,
    pub child_count: Option<u32>,
    pub premiere_date: Option<String>,
    pub end_date: Option<String>,
    pub status: Option<String>,
    pub genres: Vec<String>,
    pub taglines: Vec<String>,
    pub studios: Vec<NameId>,
    pub people: Vec<Person>,
    pub media_sources: Vec<MediaSource>,
    pub chapters: Vec<Chapter>,
    /// Trailer links from metadata providers (usually YouTube).
    pub remote_trailers: Vec<RemoteTrailer>,
    /// External ids ("Tmdb", "Imdb", "Tvdb"...).
    pub provider_ids: std::collections::HashMap<String, String>,
    /// TMDB still (file name) for episodes, when a TMDB key is set: Jellyfin's
    /// own episode images are often generic. Filled by `stills::enrich`.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub tmdb_still: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct Chapter {
    pub start_position_ticks: i64,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaSegment {
    #[serde(rename = "Type")]
    pub segment_type: String,
    pub start_ticks: i64,
    pub end_ticks: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct NameId {
    pub name: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub role: Option<String>,
    #[serde(rename(deserialize = "Type", serialize = "type"))]
    pub person_type: Option<String>,
    pub primary_image_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct MediaSource {
    pub id: String,
    pub name: Option<String>,
    pub container: Option<String>,
    pub size: Option<i64>,
    pub bitrate: Option<i64>,
    pub default_audio_stream_index: Option<i32>,
    pub default_subtitle_stream_index: Option<i32>,
    pub media_streams: Vec<MediaStream>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct MediaStream {
    pub index: i32,
    #[serde(rename(deserialize = "Type", serialize = "type"))]
    pub stream_type: String,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub display_title: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub is_external: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_range: Option<String>,
    pub video_range_type: Option<String>,
    pub channels: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct ItemsPage {
    pub items: Vec<BaseItem>,
    pub total_record_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"), default)]
pub struct RemoteTrailer {
    pub url: String,
    pub name: Option<String>,
}
