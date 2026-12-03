//! Subtitle appearance (saved per user) and delay (saved per title), mapped
//! onto mpv options. Text subtitles (SRT, WebVTT, ASS) take the whole style;
//! image subtitles (PGS, VobSub, DVB) can only be scaled and moved.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::jellyfin::models::BaseItem;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Background {
    /// Outline only (plus a faint shadow).
    #[default]
    None,
    /// A box behind each line.
    Box,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleStyle {
    /// Size multiplier (`sub-scale`).
    pub scale: f64,
    /// Text colour, `#RRGGBB`.
    pub color: String,
    /// Outline thickness (`sub-outline-size`); 0 = none.
    pub outline: f64,
    pub outline_color: String,
    pub background: Background,
    /// Box opacity, 0..=1.
    pub background_opacity: f64,
    /// Vertical position, 0 = top, 100 = bottom (`sub-pos`).
    pub position: f64,
    /// Apply this style to ASS subtitles too, replacing their own styling
    /// (signs and karaoke lose their look). Off: ASS keeps its styles and
    /// only follows the size.
    pub override_ass: bool,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            scale: 1.0,
            color: "#FFFFFF".into(),
            outline: 2.5,
            outline_color: "#000000".into(),
            background: Background::None,
            background_opacity: 0.6,
            position: 100.0,
            override_ass: false,
        }
    }
}

/// `#RRGGBB` (any case), else `fallback`.
fn hex_color(s: &str, fallback: &str) -> String {
    let ok = s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit());
    if ok { s.to_ascii_uppercase() } else { fallback.into() }
}

impl SubtitleStyle {
    /// Clamp everything into the ranges the UI offers.
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        let num = |v: f64, lo: f64, hi: f64, def: f64| if v.is_finite() { v.clamp(lo, hi) } else { def };
        self.scale = num(self.scale, 0.5, 3.0, d.scale);
        self.outline = num(self.outline, 0.0, 8.0, d.outline);
        self.background_opacity = num(self.background_opacity, 0.0, 1.0, d.background_opacity);
        self.position = num(self.position, 0.0, 100.0, d.position);
        self.color = hex_color(&self.color, &d.color);
        self.outline_color = hex_color(&self.outline_color, &d.outline_color);
        self
    }

    /// mpv properties for this style, ready for `set_property`.
    pub fn mpv_properties(&self) -> Vec<(&'static str, Value)> {
        // mpv colours are #AARRGGBB.
        let alpha = (self.background_opacity * 255.0).round() as u8;
        let (border_style, back_color) = match self.background {
            Background::Box => ("background-box", format!("#{alpha:02X}000000")),
            // Default soft shadow behind the outline.
            Background::None => ("outline-and-shadow", "#80000000".to_owned()),
        };
        vec![
            ("sub-scale", json!(self.scale)),
            ("sub-color", json!(self.color)),
            ("sub-outline-size", json!(self.outline)),
            ("sub-outline-color", json!(self.outline_color)),
            ("sub-border-style", json!(border_style)),
            ("sub-back-color", json!(back_color)),
            ("sub-pos", json!(self.position)),
            ("sub-ass-override", json!(if self.override_ass { "force" } else { "scale" })),
        ]
    }
}

/// Key under which a title's delay is saved: the series for episodes
/// (releases of one show usually share their timing), else the item.
pub fn delay_key(item: &BaseItem) -> String {
    match (item.item_type.as_str(), item.series_id.as_deref()) {
        ("Episode", Some(series)) => series.to_owned(),
        _ => item.id.clone(),
    }
}

/// Bitmap subtitle codecs (as named by Jellyfin or mpv/ffmpeg).
pub fn is_image_codec(codec: &str) -> bool {
    let c = codec.to_ascii_lowercase();
    ["pgs", "dvd_subtitle", "dvdsub", "vobsub", "dvb_subtitle", "dvbsub", "xsub"].iter().any(|k| c.contains(k))
}

/// Delays are kept in milliseconds precision; tiny ones count as none.
pub fn round_delay(seconds: f64) -> f64 {
    if !seconds.is_finite() { 0.0 } else { (seconds * 1000.0).round() / 1000.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_maps_to_mpv_properties() {
        let style = SubtitleStyle {
            color: "#ffff00".into(),
            background: Background::Box,
            background_opacity: 0.5,
            override_ass: true,
            ..Default::default()
        };
        let props: std::collections::HashMap<_, _> = style.sanitized().mpv_properties().into_iter().collect();
        assert_eq!(props["sub-color"], json!("#FFFF00"));
        assert_eq!(props["sub-border-style"], json!("background-box"));
        assert_eq!(props["sub-back-color"], json!("#80000000"));
        assert_eq!(props["sub-ass-override"], json!("force"));
        assert_eq!(props["sub-pos"], json!(100.0));
    }

    #[test]
    fn sanitize_clamps_and_rejects_bad_colors() {
        let s = SubtitleStyle { scale: 40.0, position: -3.0, color: "red".into(), outline: f64::NAN, ..Default::default() }
            .sanitized();
        assert_eq!((s.scale, s.position, s.outline), (3.0, 0.0, 2.5));
        assert_eq!(s.color, "#FFFFFF");
    }

    #[test]
    fn image_codecs() {
        assert!(is_image_codec("PGSSUB") && is_image_codec("hdmv_pgs_subtitle") && is_image_codec("dvd_subtitle"));
        assert!(!is_image_codec("subrip") && !is_image_codec("ass") && !is_image_codec("webvtt"));
    }
}
