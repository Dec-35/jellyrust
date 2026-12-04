//! Download speed. Radarr/Sonarr don't report one, so it's worked out from how
//! fast "size left" shrinks between reads of their queue.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// No progress for this long means the download has stalled.
const STALL_AFTER: Duration = Duration::from_secs(20);
/// Changes seen closer together than this are too noisy to measure.
const MIN_SPAN: Duration = Duration::from_secs(1);

struct Sample {
    left: f64,
    /// When `left` was first seen.
    at: Instant,
    /// `at` is when the figure changed. The very first reading may already be
    /// old, so nothing is measured from it.
    fresh: bool,
    /// Bytes per second.
    speed: Option<f64>,
}

#[derive(Default)]
pub struct SpeedMeter {
    samples: HashMap<String, Sample>,
}

impl SpeedMeter {
    /// Record `left` bytes remaining for a download; returns bytes per second
    /// once it can be told.
    pub fn update(&mut self, key: &str, left: f64, now: Instant) -> Option<f64> {
        let Some(s) = self.samples.get_mut(key) else {
            self.samples.insert(key.to_owned(), Sample { left, at: now, fresh: false, speed: None });
            return None;
        };
        let span = now.saturating_duration_since(s.at);
        if left < s.left {
            if s.fresh {
                if span < MIN_SPAN {
                    return s.speed;
                }
                let current = (s.left - left) / span.as_secs_f64();
                // Smoothed, so the figure doesn't jump around.
                s.speed = Some(match s.speed {
                    Some(old) if old > 0.0 => (old + current) / 2.0,
                    _ => current,
                });
            }
            (s.left, s.at, s.fresh) = (left, now, true);
        } else if left > s.left {
            // Restarted or re-checked: measure afresh.
            *s = Sample { left, at: now, fresh: false, speed: None };
        } else if span >= STALL_AFTER && s.speed.is_some() {
            (s.speed, s.fresh) = (Some(0.0), false);
        }
        s.speed
    }

    /// Forget downloads that are no longer active.
    pub fn retain(&mut self, active: &[String]) {
        self.samples.retain(|k, _| active.contains(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_between_changes_and_notices_stalls() {
        let (mut m, t) = (SpeedMeter::default(), Instant::now());
        let at = |s| t + Duration::from_secs(s);
        assert_eq!(m.update("a", 1000.0, at(0)), None);
        // First change only sets the starting point.
        assert_eq!(m.update("a", 900.0, at(1)), None);
        assert_eq!(m.update("a", 600.0, at(4)), Some(100.0));
        // Unchanged for a moment: keep the figure.
        assert_eq!(m.update("a", 600.0, at(7)), Some(100.0));
        assert_eq!(m.update("a", 0.0, at(10)), Some(100.0));
        assert_eq!(m.update("a", 0.0, at(40)), Some(0.0));
        assert_eq!(m.update("a", 500.0, at(41)), None);
    }

    #[test]
    fn forgets_finished_downloads() {
        let (mut m, t) = (SpeedMeter::default(), Instant::now());
        m.update("a", 10.0, t);
        m.retain(&[]);
        assert!(m.samples.is_empty());
    }
}
