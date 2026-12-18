//! Vsync that steps aside while presents are throttled.
//!
//! A window the compositor isn't showing may still be asked for frames:
//! Xwayland, for one, then answers a vsynced present only about once a
//! second, and says nothing about the window being hidden. The loop waits
//! on each present, so a hidden game would crawl at 1 frame a second
//! (its `dt` capped, its world nearly paused). When a vsynced present
//! blocks far longer than any refresh, this turns vsync off (a present
//! then never waits; under a compositor nothing tears), and tries it again
//! when the window gets focus, or after a while, waiting longer each time
//! it is still throttled.

use std::time::Duration;

use web_time::Instant;

/// A present this slow is a throttled window, not a slow refresh.
const BLOCKED: Duration = Duration::from_millis(250);
/// First wait before trying vsync again; doubles up to `LONGEST`.
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(crate) struct VsyncFallback {
    /// Vsync asked for (the window's option).
    wanted: bool,
    /// Off for now, since this time.
    off_since: Option<Instant>,
    retry: Duration,
}

impl VsyncFallback {
    pub fn new(wanted: bool) -> Self {
        Self { wanted, off_since: None, retry: FIRST_RETRY }
    }

    /// Vsync on now?
    #[cfg(test)]
    pub fn on(&self) -> bool {
        self.wanted && self.off_since.is_none()
    }

    /// After a present that took `took`: Some(vsync) if the surface should
    /// be configured again with it.
    pub fn presented(&mut self, took: Duration, now: Instant) -> Option<bool> {
        if !self.wanted {
            return None;
        }
        match self.off_since {
            None if took > BLOCKED => {
                self.off_since = Some(now);
                Some(false)
            }
            None => {
                // Vsync held: the next throttling starts from the first wait.
                self.retry = FIRST_RETRY;
                None
            }
            Some(since) if now.saturating_duration_since(since) >= self.retry => {
                // Try again; if still throttled, the next present turns it
                // off again and the wait doubles.
                self.off_since = None;
                self.retry = (self.retry * 2).min(LONGEST);
                Some(true)
            }
            Some(_) => None,
        }
    }

    /// The window got focus: it's likely shown, so vsync again now.
    pub fn focused(&mut self) -> Option<bool> {
        if self.wanted && self.off_since.take().is_some() {
            self.retry = FIRST_RETRY;
            return Some(true);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: Duration = Duration::from_millis(16);
    const STUCK: Duration = Duration::from_millis(1000);

    #[test]
    fn steps_aside_while_throttled_and_comes_back() {
        let t0 = Instant::now();
        let at = |s: f32| t0 + Duration::from_secs_f32(s);
        let mut v = VsyncFallback::new(true);
        assert_eq!(v.presented(FAST, at(0.0)), None);
        // Hidden: a present blocks a second, vsync goes off.
        assert_eq!(v.presented(STUCK, at(1.0)), Some(false));
        assert!(!v.on());
        // Fast presents without vsync change nothing until the retry.
        assert_eq!(v.presented(FAST, at(3.0)), None);
        assert_eq!(v.presented(FAST, at(6.1)), Some(true));
        // Still hidden: off again, and the next try waits twice as long.
        assert_eq!(v.presented(STUCK, at(7.1)), Some(false));
        assert_eq!(v.presented(FAST, at(12.2)), None);
        assert_eq!(v.presented(FAST, at(17.2)), Some(true));
        // Shown again: vsync holds, and the wait starts over.
        assert_eq!(v.presented(FAST, at(17.3)), None);
        assert_eq!(v.presented(STUCK, at(20.0)), Some(false));
        // Focus brings it back at once.
        assert_eq!(v.focused(), Some(true));
        assert!(v.on());
        assert_eq!(v.focused(), None);
    }

    #[test]
    fn leaves_a_window_without_vsync_alone() {
        let mut v = VsyncFallback::new(false);
        assert_eq!(v.presented(STUCK, Instant::now()), None);
        assert_eq!(v.focused(), None);
        assert!(!v.on());
    }
}
