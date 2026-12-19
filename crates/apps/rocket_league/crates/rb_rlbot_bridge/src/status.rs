//! Low-rate status lines for a long-running bot, so a stall shows in its log.
//!
//! The hot loop only stores into atomics ([`Status`], via [`Watched`] and
//! [`Status::record_action`]); a separate thread ([`spawn_reporter`]) reads them, decides with
//! [`Cadence`] when a line is due and formats it with [`status_line`]. The hot loop never
//! allocates or locks, and the reporter keeps running when packets stop, which is the stall
//! it exists to show.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rb_domain::ControllerInput;
use rb_rlbot_client::{Agent, Outbox};
use rb_rlbot_wire::GamePacket;

/// No packet for longer than this is a stall and logs at once.
pub const STALL_AFTER: Duration = Duration::from_secs(2);
/// Wall time between ordinary status lines unless configured.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(10);
/// How often the reporter thread checks whether a line is due.
const POLL: Duration = Duration::from_millis(250);
const NO_PACKET: u64 = u64::MAX;

/// The last input a policy chose, reduced to what a status line shows (analog axes in 1/127ths).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Action {
    pub throttle: i8,
    pub steer: i8,
    pub jump: bool,
    pub boost: bool,
    pub handbrake: bool,
}

impl Action {
    fn axis(v: f32) -> i8 {
        // The clamp keeps the cast in range; NaN casts to 0.
        (v.clamp(-1.0, 1.0) * 127.0).round() as i8
    }

    pub fn of(input: &ControllerInput) -> Action {
        Action {
            throttle: Action::axis(input.throttle),
            steer: Action::axis(input.steer),
            jump: input.jump,
            boost: input.boost,
            handbrake: input.handbrake,
        }
    }

    fn pack(self) -> u32 {
        u32::from(self.throttle as u8)
            | u32::from(self.steer as u8) << 8
            | u32::from(self.jump) << 16
            | u32::from(self.boost) << 17
            | u32::from(self.handbrake) << 18
    }

    fn unpack(bits: u32) -> Action {
        Action {
            throttle: bits as u8 as i8,
            steer: (bits >> 8) as u8 as i8,
            jump: bits >> 16 & 1 == 1,
            boost: bits >> 17 & 1 == 1,
            handbrake: bits >> 18 & 1 == 1,
        }
    }
}

/// One status line: tick, packets received, last action and seconds since the last packet
/// (`None`: none yet).
pub fn status_line(
    tick: u32,
    packets: u64,
    action: Action,
    since_packet: Option<Duration>,
) -> String {
    let flags: String = [
        (action.jump, 'J'),
        (action.boost, 'B'),
        (action.handbrake, 'H'),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, c)| *c)
    .collect();
    let since = since_packet.map_or_else(
        || "no packet yet".to_string(),
        |d| format!("last packet {:.1}s ago", d.as_secs_f64()),
    );
    format!(
        "chaser bot status: tick {tick}, packets {packets}, action throttle {:.2} steer {:.2}{}{flags}, {since}",
        f32::from(action.throttle) / 127.0,
        f32::from(action.steer) / 127.0,
        if flags.is_empty() { "" } else { " " },
    )
}

/// What the hot loop publishes. Shared between the bot and the reporter thread.
#[derive(Debug)]
pub struct Status {
    start: Instant,
    tick: AtomicU32,
    packets: AtomicU64,
    action: AtomicU32,
    /// Microseconds from `start` to the last packet; [`NO_PACKET`] before the first.
    last_packet: AtomicU64,
}

impl Status {
    pub fn new() -> Arc<Status> {
        Arc::new(Status {
            start: Instant::now(),
            tick: AtomicU32::new(0),
            packets: AtomicU64::new(0),
            action: AtomicU32::new(0),
            last_packet: AtomicU64::new(NO_PACKET),
        })
    }

    pub fn record_packet(&self, frame_num: u32) {
        self.tick.store(frame_num, Ordering::Relaxed);
        self.packets.fetch_add(1, Ordering::Relaxed);
        let micros = u64::try_from(self.start.elapsed().as_micros()).unwrap_or(NO_PACKET - 1);
        self.last_packet.store(micros, Ordering::Relaxed);
    }

    pub fn record_action(&self, input: &ControllerInput) {
        self.action
            .store(Action::of(input).pack(), Ordering::Relaxed);
    }

    /// (tick, packets, action, time since the last packet).
    pub fn read(&self) -> (u32, u64, Action, Option<Duration>) {
        let last = self.last_packet.load(Ordering::Relaxed);
        let since = (last != NO_PACKET).then(|| {
            self.start
                .elapsed()
                .saturating_sub(Duration::from_micros(last))
        });
        (
            self.tick.load(Ordering::Relaxed),
            self.packets.load(Ordering::Relaxed),
            Action::unpack(self.action.load(Ordering::Relaxed)),
            since,
        )
    }
}

/// When a line is due: every `interval`, and at once when a stall begins (once per stall).
#[derive(Debug)]
pub struct Cadence {
    interval: Duration,
    stalled_logged: bool,
}

impl Cadence {
    pub fn new(interval: Duration) -> Cadence {
        Cadence {
            interval,
            stalled_logged: false,
        }
    }

    /// `since_line`: time since the last line was logged. `since_packet`: `None` before the
    /// first packet, which is not a stall (the match may still be loading).
    pub fn due(&mut self, since_line: Duration, since_packet: Option<Duration>) -> bool {
        let stalled = since_packet.is_some_and(|d| d > STALL_AFTER);
        let stall_begins = stalled && !self.stalled_logged;
        self.stalled_logged = stalled;
        stall_begins || since_line >= self.interval
    }
}

/// `RB_CHASER_STATUS_SECS`: seconds between lines. Unset or empty is [`DEFAULT_INTERVAL`], `0`
/// turns the lines off (`Ok(None)`), anything else that is not a positive number is an error.
pub fn interval_from(value: Option<&str>) -> Result<Option<Duration>, String> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(Some(DEFAULT_INTERVAL)),
        Some(v) => match v.parse::<f64>() {
            Ok(0.0) => Ok(None),
            Ok(s) if s.is_finite() && s > 0.0 => Ok(Some(Duration::from_secs_f64(s))),
            _ => Err(format!(
                "RB_CHASER_STATUS_SECS must be a number of seconds, not `{v}`"
            )),
        },
    }
}

/// Prints a status line from a background thread whenever `Cadence` says one is due. The
/// thread ends with the process.
pub fn spawn_reporter(status: Arc<Status>, interval: Duration) {
    thread::spawn(move || {
        let mut cadence = Cadence::new(interval);
        let mut last_line = Instant::now();
        loop {
            thread::sleep(POLL);
            let (tick, packets, action, since) = status.read();
            if cadence.due(last_line.elapsed(), since) {
                println!("{}", status_line(tick, packets, action, since));
                last_line = Instant::now();
            }
        }
    });
}

/// An [`Agent`] that counts the packets it is ticked with, then hands them to `inner`.
pub struct Watched<A> {
    inner: A,
    status: Arc<Status>,
}

impl<A> Watched<A> {
    pub fn new(inner: A, status: Arc<Status>) -> Watched<A> {
        Watched { inner, status }
    }
}

impl<A: Agent> Agent for Watched<A> {
    fn tick(&mut self, packet: &GamePacket, out: &mut Outbox) {
        self.status.record_packet(packet.match_info.frame_num);
        self.inner.tick(packet, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn status_line_shows_tick_packets_action_and_packet_age() {
        let action = Action {
            throttle: 127,
            steer: -64,
            boost: true,
            ..Action::default()
        };
        let line = status_line(1200, 1198, action, Some(Duration::from_millis(400)));
        assert_eq!(
            line,
            "chaser bot status: tick 1200, packets 1198, action throttle 1.00 steer -0.50 B, last packet 0.4s ago"
        );
    }

    #[test]
    fn status_line_before_any_packet_says_so() {
        let line = status_line(0, 0, Action::default(), None);
        assert!(line.ends_with("no packet yet"), "{line}");
        assert!(line.contains("throttle 0.00 steer 0.00,"), "{line}");
    }

    #[test]
    fn action_survives_packing() {
        let input = ControllerInput {
            throttle: -1.0,
            steer: 0.3,
            jump: true,
            handbrake: true,
            ..ControllerInput::default()
        };
        let action = Action::of(&input);
        assert_eq!(Action::unpack(action.pack()), action);
        assert_eq!((action.throttle, action.steer), (-127, 38));
    }

    #[test]
    fn a_line_is_due_each_interval_and_not_between() {
        let mut c = Cadence::new(S(10));
        assert!(!c.due(S(9), Some(Duration::from_millis(10))));
        assert!(c.due(S(10), Some(Duration::from_millis(10))));
    }

    #[test]
    fn a_stall_logs_at_once_and_only_once() {
        let mut c = Cadence::new(S(10));
        assert!(!c.due(S(1), Some(S(2))), "exactly 2 s is not a stall");
        assert!(c.due(S(1), Some(Duration::from_millis(2100))));
        assert!(!c.due(S(2), Some(S(3))), "same stall, not yet an interval");
        assert!(!c.due(S(1), Some(Duration::from_millis(10))), "recovered");
        assert!(c.due(S(1), Some(S(3))), "a new stall logs again");
    }

    #[test]
    fn no_packet_yet_is_not_a_stall() {
        assert!(!Cadence::new(S(10)).due(S(5), None));
    }

    #[test]
    fn interval_defaults_disables_and_rejects() {
        assert_eq!(interval_from(None), Ok(Some(DEFAULT_INTERVAL)));
        assert_eq!(interval_from(Some("")), Ok(Some(DEFAULT_INTERVAL)));
        assert_eq!(
            interval_from(Some("2.5")),
            Ok(Some(Duration::from_millis(2500)))
        );
        assert_eq!(interval_from(Some("0")), Ok(None));
        for bad in ["-1", "soon", "NaN", "inf"] {
            assert!(interval_from(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn status_reads_back_what_the_hot_loop_stored() {
        let status = Status::new();
        assert_eq!(status.read().3, None);
        status.record_packet(7);
        status.record_packet(8);
        status.record_action(&ControllerInput {
            boost: true,
            ..ControllerInput::default()
        });
        let (tick, packets, action, since) = status.read();
        assert_eq!((tick, packets, action.boost), (8, 2, true));
        assert!(since.is_some());
    }
}
