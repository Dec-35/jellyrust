//! Keep the display on while embedded video plays. mpv does this itself for
//! a window of its own; with the render API there is no such window, so on
//! macOS and Linux the app has to ask. Windows' embedded mpv draws into a
//! window and handles it.

use serde_json::Value;

/// Follows one embedded mpv's messages; holds the display awake from the
/// first loaded file until pause. Dropping it releases the display.
#[derive(Default)]
pub struct KeepAwake {
    active: bool,
    paused: bool,
    /// The last file played to its end: the player stays awake through the
    /// next-episode countdown, then plays on or is closed.
    eof: bool,
    held: Option<Activity>,
}

impl KeepAwake {
    pub fn update(&mut self, v: &Value) {
        match v.get("event").and_then(Value::as_str) {
            Some("file-loaded") => self.active = true,
            Some("end-file") => self.eof = v.get("reason").and_then(Value::as_str) == Some("eof"),
            Some("property-change") => {
                let on = v.get("data").and_then(Value::as_bool) == Some(true);
                match v.get("name").and_then(Value::as_str) {
                    Some("pause") => self.paused = on,
                    // Idle after an error or a stop: nothing left to watch.
                    Some("idle-active") if on && !self.eof => self.active = false,
                    _ => return,
                }
            }
            _ => return,
        }
        let wanted = self.active && !self.paused;
        if wanted != self.held.is_some() {
            self.held = wanted.then(Activity::begin);
        }
    }
}

#[cfg(target_os = "macos")]
struct Activity(objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>);

#[cfg(target_os = "macos")]
impl Activity {
    fn begin() -> Self {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        let options = NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled;
        let reason = NSString::from_str("Playing video");
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason))
    }
}

#[cfg(target_os = "macos")]
impl Drop for Activity {
    fn drop(&mut self) {
        // SAFETY: the token comes from beginActivity and is ended only here.
        unsafe { objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.0) }
    }
}

/// An inhibit request on the desktop portal (works inside the Flatpak),
/// held until closed. `None` where there is no portal.
#[cfg(all(target_os = "linux", not(test)))]
struct Activity(Option<(gtk::gio::DBusConnection, String)>);

#[cfg(all(target_os = "linux", not(test)))]
const PORTAL: &str = "org.freedesktop.portal.Desktop";

#[cfg(all(target_os = "linux", not(test)))]
impl Activity {
    fn begin() -> Self {
        Self(Self::inhibit().map_err(|e| eprintln!("[keep-awake] {e}")).ok())
    }

    fn inhibit() -> std::result::Result<(gtk::gio::DBusConnection, String), gtk::glib::Error> {
        use gtk::gio;
        use gtk::glib::prelude::*;

        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let options = std::collections::HashMap::from([("reason", "Playing video".to_variant())]);
        // No parent window; 8 = don't let the session go idle.
        let args = ("", 8u32, options).to_variant();
        let reply = bus.call_sync(
            Some(PORTAL),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Inhibit",
            "Inhibit",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        )?;
        let request = reply.child_value(0).str().unwrap_or_default().to_owned();
        Ok((bus, request))
    }
}

#[cfg(all(target_os = "linux", not(test)))]
impl Drop for Activity {
    fn drop(&mut self) {
        use gtk::gio;

        let Some((bus, request)) = &self.0 else { return };
        if let Err(e) = bus.call_sync(
            Some(PORTAL),
            request,
            "org.freedesktop.portal.Request",
            "Close",
            None,
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        ) {
            eprintln!("[keep-awake] {e}");
        }
    }
}

/// Nothing to ask for on Windows, and tests leave the desktop alone.
#[cfg(any(windows, all(target_os = "linux", test)))]
struct Activity;

#[cfg(any(windows, all(target_os = "linux", test)))]
impl Activity {
    fn begin() -> Self {
        Self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn holds_only_while_something_plays() {
        let mut k = KeepAwake::default();
        let mut after = |v: Value| {
            k.update(&v);
            k.held.is_some()
        };
        let prop = |name: &str, data: bool| json!({ "event": "property-change", "name": name, "data": data });
        let loaded = || json!({ "event": "file-loaded" });
        let end = |reason: &str| json!({ "event": "end-file", "reason": reason });

        assert!(!after(prop("idle-active", true)));
        assert!(!after(prop("pause", false)));
        assert!(after(loaded()));
        assert!(!after(prop("pause", true)));
        assert!(after(prop("pause", false)));
        // Next-episode countdown on the idle player.
        assert!(after(end("eof")));
        assert!(after(prop("idle-active", true)));
        assert!(after(loaded()));
        assert!(after(end("error")));
        assert!(!after(prop("idle-active", true)));
    }
}
