use std::time::Duration;

/// When the shell should draw next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Draw now.
    Now,
    /// Sleep until this time on the shell's clock, then ask again.
    At(Duration),
    /// Nothing to draw: sleep until an event arrives. An idle window costs no frames.
    Idle,
}

impl Next {
    /// What several windows need together: the most urgent of them.
    pub fn soonest(flows: impl IntoIterator<Item = Next>) -> Next {
        flows.into_iter().fold(Next::Idle, |a, b| match (a, b) {
            (Next::Now, _) | (_, Next::Now) => Next::Now,
            (Next::At(x), Next::At(y)) => Next::At(x.min(y)),
            (Next::At(x), Next::Idle) | (Next::Idle, Next::At(x)) => Next::At(x),
            (Next::Idle, Next::Idle) => Next::Idle,
        })
    }
}

/// On-demand frame scheduling. A frame is due when something changed, an
/// animation is running, or a timer has fired; otherwise the host is idle.
/// Times are on the shell's own monotonic clock, so tests inject them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frames {
    dirty: bool,
    animating: bool,
    wake: Option<Duration>,
}

impl Default for Frames {
    /// A new window needs its first frame.
    fn default() -> Self {
        Self {
            dirty: true,
            animating: false,
            wake: None,
        }
    }
}

impl Frames {
    /// Something changed: draw once.
    pub fn request(&mut self) {
        self.dirty = true;
    }

    /// While `on`, draw every frame (a spring or a transition is moving).
    pub fn animating(&mut self, on: bool) {
        self.animating = on;
    }

    /// Draw at `at` even if nothing else asks (a blink, a toast timeout).
    /// The earliest request wins.
    pub fn wake_at(&mut self, at: Duration) {
        self.wake = Some(self.wake.map_or(at, |w| w.min(at)));
    }

    pub fn next(&self, now: Duration) -> Next {
        match self.wake {
            _ if self.dirty || self.animating => Next::Now,
            Some(at) if at <= now => Next::Now,
            Some(at) => Next::At(at),
            None => Next::Idle,
        }
    }

    /// The app is about to run at `now`: spend a due timer, keeping its frame
    /// owed, so a timer the app arms in this callback survives `drawn`.
    pub fn fire(&mut self, now: Duration) {
        if self.wake.is_some_and(|at| at <= now) {
            self.wake = None;
            self.dirty = true;
        }
    }

    /// A frame was drawn at `now`: the change is shown and a due timer is spent.
    pub fn drawn(&mut self, now: Duration) {
        self.dirty = false;
        self.wake = self.wake.filter(|&at| at > now);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn several_windows_wake_for_the_most_urgent() {
        let at = |ms| Next::At(Duration::from_millis(ms));
        assert_eq!(Next::soonest([]), Next::Idle);
        assert_eq!(Next::soonest([Next::Idle, at(300), at(100)]), at(100));
        assert_eq!(Next::soonest([at(5), Next::Now, Next::Idle]), Next::Now);
        assert_eq!(Next::soonest([Next::Idle, Next::Idle]), Next::Idle);
    }

    use super::*;

    const T0: Duration = Duration::ZERO;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_new_window_draws_once_then_goes_idle() {
        let mut f = Frames::default();
        assert_eq!(f.next(T0), Next::Now);
        f.drawn(T0);
        assert_eq!(f.next(ms(10_000)), Next::Idle);
    }

    #[test]
    fn a_request_draws_exactly_one_frame() {
        let mut f = Frames::default();
        f.drawn(T0);
        f.request();
        assert_eq!(f.next(ms(1)), Next::Now);
        f.drawn(ms(1));
        assert_eq!(f.next(ms(2)), Next::Idle);
    }

    #[test]
    fn an_animation_draws_every_frame_until_it_stops() {
        let mut f = Frames::default();
        f.animating(true);
        f.drawn(T0);
        assert_eq!(f.next(ms(16)), Next::Now);
        f.animating(false);
        assert_eq!(f.next(ms(32)), Next::Idle);
    }

    #[test]
    fn a_timer_sleeps_until_due_then_draws_once_and_the_earliest_wins() {
        let mut f = Frames::default();
        f.drawn(T0);
        f.wake_at(ms(500));
        f.wake_at(ms(300));
        f.wake_at(ms(900));
        assert_eq!(f.next(ms(100)), Next::At(ms(300)));
        assert_eq!(f.next(ms(300)), Next::Now);
        f.drawn(ms(300));
        assert_eq!(
            f.next(ms(301)),
            Next::Idle,
            "the earlier requests collapsed into one timer"
        );
    }
}
