//! Streaming quality presets. `Original` plays the file as it is (direct
//! play); the others ask Jellyfin to transcode to H.264/AAC over HLS, capped
//! in height and bitrate, for slow links or remote servers.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    #[default]
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "1080p-20")]
    P1080High,
    #[serde(rename = "1080p-8")]
    P1080,
    #[serde(rename = "720p-4")]
    P720,
    #[serde(rename = "480p-1.5")]
    P480,
}

/// A preset as the player's settings menu lists it.
#[derive(Debug, Clone, Serialize)]
pub struct Preset {
    pub key: Quality,
    pub label: &'static str,
    pub detail: &'static str,
}

impl Quality {
    pub const ALL: [Quality; 5] = [Quality::Original, Quality::P1080High, Quality::P1080, Quality::P720, Quality::P480];

    /// (max height, video bitrate in bit/s); `None` for direct play.
    pub fn limits(self) -> Option<(u32, u32)> {
        match self {
            Quality::Original => None,
            Quality::P1080High => Some((1080, 20_000_000)),
            Quality::P1080 => Some((1080, 8_000_000)),
            Quality::P720 => Some((720, 4_000_000)),
            Quality::P480 => Some((480, 1_500_000)),
        }
    }

    pub fn preset(self) -> Preset {
        let (label, detail) = match self {
            Quality::Original => ("Original", "Direct play"),
            Quality::P1080High => ("1080p", "20 Mbps"),
            Quality::P1080 => ("1080p", "8 Mbps"),
            Quality::P720 => ("720p", "4 Mbps"),
            Quality::P480 => ("480p", "1.5 Mbps"),
        };
        Preset { key: self, label, detail }
    }

    pub fn presets() -> Vec<Preset> {
        Self::ALL.iter().map(|q| q.preset()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_only_original_is_direct() {
        for q in Quality::ALL {
            let key = serde_json::to_string(&q).unwrap();
            assert_eq!(serde_json::from_str::<Quality>(&key).unwrap(), q);
            assert_eq!(q.limits().is_none(), q == Quality::Original);
        }
        assert_eq!(serde_json::to_string(&Quality::P720).unwrap(), "\"720p-4\"");
    }
}
