//! What the app asks Seerr for: catalogue and requests.

use std::collections::HashMap;

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::parse::{self, Entry};
use super::{Seerr, error_of};
use crate::error::{AppError, Result};
use crate::tmdb::{TmdbDetails, TmdbItem};

/// Requests listed at once.
const PAGE: usize = 100;

/// Seerr rejects reserved characters in a query, `+` for a space included.
fn encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>().replace('+', "%20").replace('*', "%2A")
}

fn kind(media_type: &str) -> Result<&str> {
    match media_type {
        "movie" | "tv" => Ok(media_type),
        _ => Err(AppError::Other("unknown media type".into())),
    }
}

/// Where an admin's request goes.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub server_id: i64,
    pub profile_id: i64,
    pub root_folder: String,
}

/// A Radarr/Sonarr server as Seerr offers it, with its choices.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub id: i64,
    pub name: String,
    pub is_default: bool,
    pub profile_id: Option<i64>,
    pub root_folder: Option<String>,
    pub profiles: Vec<crate::arr::NamedId>,
    pub root_folders: Vec<String>,
}

impl Seerr {
    pub async fn search(&self, query: &str) -> Result<Vec<TmdbItem>> {
        Ok(parse::results(&self.get(&format!("/search?query={}", encode(query))).await?, None))
    }

    /// Without recommendations; `me` decides what can be cancelled.
    pub async fn details(&self, media_type: &str, id: u64) -> Result<TmdbDetails> {
        let v = self.get(&format!("/{}/{id}", kind(media_type)?)).await?;
        parse::details(media_type, &v, self.user().await.id).ok_or_else(|| AppError::Other("unexpected Seerr answer".into()))
    }

    pub async fn recommendations(&self, media_type: &str, id: u64) -> Result<Vec<TmdbItem>> {
        let v = self.get(&format!("/{}/{id}/recommendations", kind(media_type)?)).await?;
        Ok(parse::results(&v, Some(media_type)))
    }

    /// Trending movies and shows, `window` = "day" or "week".
    pub async fn trending(&self, window: &str) -> Result<Vec<TmdbItem>> {
        if window != "day" && window != "week" {
            return Err(AppError::Other("window must be day or week".into()));
        }
        Ok(parse::results(&self.get(&format!("/discover/trending?timeWindow={window}")).await?, None))
    }

    pub async fn season_stills(&self, tv_id: u64, season: i32) -> Result<HashMap<i32, String>> {
        Ok(parse::stills(&self.get(&format!("/tv/{tv_id}/season/{season}")).await?))
    }

    /// Ask for a movie, or for seasons of a show. Returns the request's id
    /// and whether it still waits for approval.
    pub async fn request(
        &self,
        media_type: &str,
        tmdb_id: u64,
        seasons: Option<&[i64]>,
        options: Option<&Options>,
    ) -> Result<(i64, bool)> {
        let mut body = json!({ "mediaType": kind(media_type)?, "mediaId": tmdb_id });
        if media_type == "tv" {
            body["seasons"] = seasons.map_or_else(|| json!("all"), |s| json!(s));
        }
        if let Some(o) = options {
            body["serverId"] = o.server_id.into();
            body["profileId"] = o.profile_id.into();
            body["rootFolder"] = o.root_folder.as_str().into();
        }
        let (status, reply) = self.send(Method::POST, "/request", Some(&body)).await?;
        match (status.as_u16(), reply.get("id").and_then(Value::as_i64)) {
            (201, Some(id)) => Ok((id, reply.get("status").and_then(Value::as_i64) == Some(parse::PENDING))),
            (202, _) => Err(AppError::Other("Nothing left to request: those seasons are already requested or here".into())),
            (409, _) => Err(AppError::Other("Already requested".into())),
            _ => Err(error_of(status, &reply)),
        }
    }

    /// The signed-in user's own requests, newest first; the flag says the
    /// list is complete.
    pub async fn my_requests(&self) -> Result<(Vec<Entry>, bool)> {
        let me = self.user().await.id;
        let v = self.get(&format!("/request?take={PAGE}&sort=added&requestedBy={me}")).await?;
        let total = v.pointer("/pageInfo/results").and_then(Value::as_u64).unwrap_or(u64::MAX);
        Ok((parse::entries(&v), total <= PAGE as u64))
    }

    /// Withdraw a request that isn't approved yet.
    pub async fn cancel(&self, id: i64) -> Result<()> {
        let (status, reply) = self.send(Method::DELETE, &format!("/request/{id}"), None).await?;
        if status.is_success() { Ok(()) } else { Err(error_of(status, &reply)) }
    }

    /// The servers a request can go to (non-4K).
    pub async fn servers(&self, media_type: &str) -> Result<Vec<Server>> {
        let service = if kind(media_type)? == "movie" { "radarr" } else { "sonarr" };
        let list = self.get(&format!("/service/{service}")).await?;
        let mut servers = Vec::new();
        for s in list.as_array().into_iter().flatten() {
            if s.get("is4k").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let Some(id) = s.get("id").and_then(Value::as_i64) else { continue };
            let v = self.get(&format!("/service/{service}/{id}")).await?;
            servers.push(Server {
                id,
                name: s.get("name").and_then(Value::as_str).unwrap_or(service).to_owned(),
                is_default: s.get("isDefault").and_then(Value::as_bool).unwrap_or(false),
                profile_id: s.get("activeProfileId").and_then(Value::as_i64),
                root_folder: s.get("activeDirectory").and_then(Value::as_str).map(str::to_owned),
                profiles: serde_json::from_value(v.get("profiles").cloned().unwrap_or_else(|| json!([])))?,
                root_folders: v
                    .get("rootFolders")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|f| f.get("path")?.as_str().map(str::to_owned))
                    .collect(),
            });
        }
        Ok(servers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_has_no_reserved_characters() {
        assert_eq!(encode("spy x family"), "spy%20x%20family");
        assert_eq!(encode("m*a*s*h + 1&2"), "m%2Aa%2As%2Ah%20%2B%201%262");
    }
}
