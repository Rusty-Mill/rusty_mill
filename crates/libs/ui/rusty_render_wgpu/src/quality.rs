//! The quality step: glass costs the most of anything drawn here, so a
//! renderer that cannot keep up draws the translucent fallback instead.

use std::time::Duration;

/// How glass is drawn. Each step costs less than the one before it, and the
/// opt-in see-through content panels (D1142) are given up first: the renderer
/// cannot tell a panel from chrome, so a caller that draws one reads
/// [`Quality::panels`] and draws it opaque once it is `false`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// The backdrop blurred and bent behind each glass shape.
    Glass,
    /// Chrome glass as above; content panels are the caller's to draw opaque.
    ChromeOnly,
    /// The CPU painter's translucent fill and rim: no backdrop pass.
    Fallback,
}

impl Quality {
    /// The next step down, which `Fallback` is the last of.
    pub fn lower(self) -> Self {
        match self {
            Self::Glass => Self::ChromeOnly,
            Self::ChromeOnly | Self::Fallback => Self::Fallback,
        }
    }

    /// Whether a content panel may still be glass at this step.
    pub fn panels(self) -> bool {
        self == Self::Glass
    }

    /// Whether chrome is still drawn with the backdrop pass at this step.
    pub fn blurs(self) -> bool {
        self != Self::Fallback
    }
}

/// Steps [`Quality`] down after frames that run over a time limit.
///
/// Three slow frames in a row, so one hitch (a first frame, a window drag)
/// does not cost the look. It never steps back up by itself: a renderer that
/// flips between the two would flicker, so the caller decides when to retry.
#[derive(Clone, Copy, Debug)]
pub struct Governor {
    limit: Duration,
    slow: u32,
}

/// Slow frames in a row before glass is dropped.
const STREAK: u32 = 3;

impl Default for Governor {
    /// A 60 Hz frame with a little room.
    fn default() -> Self {
        Self::new(Duration::from_micros(18_000))
    }
}

impl Governor {
    /// A governor that calls a frame slow past `limit`.
    pub fn new(limit: Duration) -> Self {
        Self { limit, slow: 0 }
    }

    /// Note one frame's time; `true` when glass should be dropped now.
    pub fn frame(&mut self, took: Duration) -> bool {
        self.slow = if took > self.limit { self.slow + 1 } else { 0 };
        self.slow >= STREAK
    }

    /// Forget the streak, as when the caller retries glass.
    pub fn reset(&mut self) {
        self.slow = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn panels_are_given_up_before_chrome() {
        assert!(Quality::Glass.panels() && Quality::Glass.blurs());
        let one = Quality::Glass.lower();
        assert_eq!(one, Quality::ChromeOnly);
        assert!(!one.panels() && one.blurs(), "panels go, chrome stays");
        let two = one.lower();
        assert_eq!(two, Quality::Fallback);
        assert!(!two.panels() && !two.blurs());
        assert_eq!(two.lower(), Quality::Fallback, "the last step is the last");
    }

    #[test]
    fn three_slow_frames_in_a_row_drop_glass() {
        let mut g = Governor::new(MS(16));
        assert!(!g.frame(MS(30)));
        assert!(!g.frame(MS(30)));
        assert!(g.frame(MS(30)));
    }

    #[test]
    fn one_fast_frame_breaks_the_streak() {
        let mut g = Governor::new(MS(16));
        assert!(!g.frame(MS(30)));
        assert!(!g.frame(MS(30)));
        assert!(!g.frame(MS(5)));
        assert!(!g.frame(MS(30)));
        assert!(!g.frame(MS(30)));
    }

    #[test]
    fn a_frame_at_the_limit_is_not_slow() {
        let mut g = Governor::new(MS(16));
        for _ in 0..10 {
            assert!(!g.frame(MS(16)));
        }
    }

    #[test]
    fn reset_forgets_the_streak() {
        let mut g = Governor::new(MS(16));
        g.frame(MS(30));
        g.frame(MS(30));
        g.reset();
        assert!(!g.frame(MS(30)));
    }
}
