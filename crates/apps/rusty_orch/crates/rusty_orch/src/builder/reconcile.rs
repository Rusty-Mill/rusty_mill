//! `builder reconcile` (#1635, design §6 step 0, D~lel:1635:reconciler-command-and-mux-key):
//! one pass over the board's launch records that ends the sessions a crash
//! left stuck, then exits. It is a one-shot: no loop, no long-lived process
//! (D398). The decisions are `orch_lens::launch::reconcile`'s; this is their
//! effects over the store and the mux, each a compare-and-set under the
//! store lock, so a launcher that resumes afterwards finds its generation
//! stale and stops.
//!
//! Absence is never proof. An opened session whose key the mux does not know
//! is left as it is: the launch may predate keys, or be paused before its
//! open. Only a session that never reached the authorized open is aborted
//! without asking, and only a block that exists (ended) resolves one that
//! did.
//!
//! What an abort frees: the row ends `aborted`, so admission stops counting
//! it, and the launch's generation moves on, so the launcher's next fenced
//! step or save is refused. The BBP slot and the credentials the launch
//! held die with its process (the slot lock is the process's descriptor, and
//! a token is revoked when its process ends). A launcher that is alive but
//! hung is sent SIGTERM after its row is aborted, when the launch recorded
//! its pid and start time (`builder_pids`); a bare pid is never signalled, and
//! the fence stops one that survives the signal.

use orch_bbp::mux::{Ctl, Keyed};
use orch_lens::builder::{End, Phase};
use orch_lens::launch::{self, Launch, Verdict};
use orch_store::Store;
use rusty_bbp::MsgId;

use super::launcher::{Os, Procs, Stopped};
use super::{with_store, ReconcileOptions};

/// Where a launch's key is looked up: the mux, or a double in a test.
pub trait Lookup {
    /// # Errors
    /// When the mux cannot be asked, so the answer is unknown, not "none".
    fn find(&mut self, key: &str) -> Result<Keyed, String>;
}

impl Lookup for Ctl {
    fn find(&mut self, key: &str) -> Result<Keyed, String> {
        self.lookup(key).map_err(|e| e.to_string())
    }
}

/// Reconcile the board's launches at `now`, one line per decision.
///
/// # Errors
/// When the store cannot be read or written.
pub fn pass(
    store: &mut Store,
    board: &str,
    now: u64,
    mux: &mut dyn Lookup,
    procs: &mut dyn Procs,
) -> Result<Vec<String>, String> {
    let sessions = store
        .load_builder_sessions(board)
        .map_err(|e| e.to_string())?;
    let launches = store
        .load_builder_launches(board)
        .map_err(|e| e.to_string())?;
    let keyed = store.load_builder_keyed(board).map_err(|e| e.to_string())?;
    let verdicts = launch::reconcile(&sessions, &launches, now);
    let mut lines = Vec::new();
    for verdict in verdicts {
        let (claim, n, found) = match &verdict {
            Verdict::Abort { claim, n } => (*claim, *n, None),
            Verdict::LookUp { claim, n } => {
                let Some(l) = find(&launches, *claim, *n) else {
                    continue;
                };
                let key = launch::key(board, *claim, *n, l.generation);
                match mux.find(&key) {
                    Ok(found) => (*claim, *n, Some(found)),
                    Err(why) => {
                        lines.push(line(
                            claim,
                            *n,
                            "left",
                            &format!("the mux was not reachable: {why}"),
                        ));
                        continue;
                    }
                }
            }
        };
        lines.push(apply(
            store,
            board,
            (claim, n),
            found,
            keyed.contains(&(claim, n)),
            now,
        )?);
    }
    lines.extend(sweep(store, board, procs)?);
    Ok(lines)
}

/// Apply one decision as a compare-and-set on the row and record just read.
fn apply(
    store: &mut Store,
    board: &str,
    (claim, n): (MsgId, u32),
    found: Option<Keyed>,
    keyed: bool,
    now: u64,
) -> Result<String, String> {
    let sessions = store
        .load_builder_sessions(board)
        .map_err(|e| e.to_string())?;
    let launches = store
        .load_builder_launches(board)
        .map_err(|e| e.to_string())?;
    let (Some(session), Some(l)) = (
        sessions.iter().find(|s| s.claim == claim && s.n == n),
        find(&launches, claim, n),
    ) else {
        return Ok(line(&claim, n, "left", "the row or its record is gone"));
    };
    let generation = l.generation;
    let bound = match &found {
        Some(Keyed::Live(block)) => {
            return Ok(line(
                &claim,
                n,
                "left",
                &format!("block {block} is live; adopting it is not built"),
            ));
        }
        Some(Keyed::Ended(block)) => Some(block.clone()),
        // No block under the key proves nothing for a launch that predates
        // keys (it has no row in the keyed table): such a row is left for a
        // human. For a keyed launch it is the answer for one that never
        // reached the mux, so the row is aborted; a launcher that was only
        // paused finds its running save fenced and runs no turn.
        Some(Keyed::None) if !keyed => {
            return Ok(line(
                &claim,
                n,
                "left",
                "it predates launch keys, so no block under its key proves nothing",
            ));
        }
        Some(Keyed::None) | None => None,
    };
    let (ended, record) = match launch::abort(session.clone(), l.clone(), generation, now) {
        Ok(pair) => pair,
        Err(stopped) => return Ok(line(&claim, n, "left", &stopped.to_string())),
    };
    let record = match &bound {
        Some(block) => record.bind(block.clone()),
        None => record,
    };
    let mut sessions = sessions;
    let mut launches = launches;
    if let Some(s) = sessions.iter_mut().find(|s| s.claim == claim && s.n == n) {
        *s = ended;
    }
    if let Some(r) = launches.iter_mut().find(|r| r.claim == claim && r.n == n) {
        *r = record;
    }
    store
        .save_builder_sessions(board, &sessions)
        .map_err(|e| e.to_string())?;
    store
        .save_builder_launches(board, &launches)
        .map_err(|e| e.to_string())?;
    let why = match bound {
        Some(block) => format!("its block {block} had already ended"),
        None if found.is_some() => "the mux holds no block under its key".to_owned(),
        None => "it was never opened and passed launch_by".to_owned(),
    };
    Ok(line(&claim, n, "aborted", &why))
}

/// Stop the recorded launcher of every aborted session, after the abort is
/// saved, so a launcher that wakes finds its generation stale either way.
/// The record is kept until the launcher is confirmed gone, so a pass cut
/// short, a failed signal or a launcher that outlives its SIGTERM is retried
/// by the next pass; a signal failure is reported, never fatal.
fn sweep(store: &mut Store, board: &str, procs: &mut dyn Procs) -> Result<Vec<String>, String> {
    let sessions = store
        .load_builder_sessions(board)
        .map_err(|e| e.to_string())?;
    let pids = store.load_builder_pids(board).map_err(|e| e.to_string())?;
    let mut lines = Vec::new();
    let mut kept = Vec::new();
    for l in pids {
        let aborted = sessions.iter().any(|s| {
            s.claim == l.claim
                && s.n == l.n
                && matches!(
                    s.phase,
                    Phase::Ended {
                        end: End::Aborted,
                        ..
                    }
                )
        });
        if !aborted {
            kept.push(l);
            continue;
        }
        let (claim, n) = (l.claim, l.n);
        match procs.stop(&l) {
            // Gone is the quiet end: the record is dropped, nothing to report.
            Ok(Stopped::Gone) => {}
            Ok(Stopped::Signalled) => {
                lines.push(line(&claim, n, "stopped", "its launcher was sent SIGTERM"));
                kept.push(l);
            }
            Err(why) => {
                lines.push(line(
                    &claim,
                    n,
                    "left",
                    &format!("its launcher could not be signalled: {why}"),
                ));
                kept.push(l);
            }
        }
    }
    store
        .save_builder_pids(board, &kept)
        .map_err(|e| e.to_string())?;
    Ok(lines)
}

fn find(launches: &[Launch], claim: MsgId, n: u32) -> Option<&Launch> {
    launches.iter().find(|l| l.claim == claim && l.n == n)
}

fn line(claim: &MsgId, n: u32, what: &str, why: &str) -> String {
    format!("claim {} session {n}: {what}: {why}", claim.0)
}

/// Run `builder reconcile`: the board's launches once, under the store lock.
///
/// # Errors
/// When the config or board is unreadable, or the store fails.
pub fn run(o: &ReconcileOptions) -> Result<String, String> {
    let text = std::fs::read_to_string(&o.config)
        .map_err(|e| format!("cannot read {}: {e}", o.config.display()))?;
    orch_lens::LensConfig::parse(&text).map_err(|e| format!("{}: {e}", o.config.display()))?;
    let board = crate::lens::run::board(&o.dir, &o.task)?;
    let mut ctl = Ctl {
        bin: o.mux_ctl.clone(),
        socket: o.mux_socket.clone(),
    };
    let lines = with_store(&o.state, |store| {
        pass(store, &board, super::live::now_ms()?, &mut ctl, &mut Os)
    })?;
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::fence;
    use orch_bbp::builder::Step;
    use orch_lens::builder::{End, Phase, Session};

    const BOARD: &str = "b";
    const WALL: u64 = 1_000;

    struct Mux(Result<Keyed, String>, Vec<String>);

    impl Lookup for Mux {
        fn find(&mut self, key: &str) -> Result<Keyed, String> {
            self.1.push(key.to_owned());
            self.0.clone()
        }
    }

    fn admitted() -> Session {
        Session {
            claim: MsgId(7),
            n: 1,
            started: 100,
            phase: Phase::Admitted,
            tokens_in: 0,
            tokens_out: 0,
            run: None,
        }
    }

    /// A store holding admitted session 1 and its record (`launch_by` 1_100);
    /// with `opened`, its open was authorized at 1_000 (`open_by` 1_500).
    fn store(tag: &str, opened: bool) -> (Store, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("orch-reconcile-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        let mut store =
            crate::test_lock::retry_locked(|| Store::open(&d).map_err(|e| e.to_string()))
                .expect("store");
        let s = admitted();
        store
            .save_builder_sessions(BOARD, std::slice::from_ref(&s))
            .expect("row");
        fence::record(&mut store, BOARD, &s, 100, WALL).expect("record");
        if opened {
            fence::step(&mut store, BOARD, (MsgId(7), 1), 1, Step::Open, 500, || {
                Ok(1_000)
            })
            .expect("open");
        }
        (store, d)
    }

    fn row(store: &Store) -> (Session, Launch) {
        (
            store.load_builder_sessions(BOARD).expect("rows").remove(0),
            store
                .load_builder_launches(BOARD)
                .expect("records")
                .remove(0),
        )
    }

    /// Nothing is recorded as running, so nothing is signalled.
    struct NoProcs;
    impl Procs for NoProcs {
        fn stop(&mut self, _: &orch_store::Launcher) -> Result<Stopped, String> {
            Ok(Stopped::Gone)
        }
    }

    /// Records every launcher it is asked to stop.
    struct Spy(Vec<(u32, u64)>, Result<Stopped, String>);
    impl Procs for Spy {
        fn stop(&mut self, l: &orch_store::Launcher) -> Result<Stopped, String> {
            self.0.push((l.pid, l.start));
            self.1.clone()
        }
    }

    fn launcher() -> orch_store::Launcher {
        orch_store::Launcher {
            claim: MsgId(7),
            n: 1,
            pid: 4242,
            start: 777,
            boot: "boot".to_owned(),
        }
    }

    #[test]
    fn an_aborted_launch_has_its_recorded_launcher_stopped() {
        let (mut store, d) = store("kill", false);
        store.save_builder_pids(BOARD, &[launcher()]).expect("pids");
        let mut spy = Spy(Vec::new(), Ok(Stopped::Signalled));
        let lines = pass(
            &mut store,
            BOARD,
            1_101,
            &mut mux(Ok(Keyed::None)),
            &mut spy,
        )
        .expect("pass");
        assert_eq!(spy.0, [(4242, 777)]);
        assert!(
            lines[0].contains("aborted") && lines[1].contains("SIGTERM"),
            "{lines:?}"
        );
        assert!(!row(&store).0.live());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_launcher_that_cannot_be_signalled_is_reported_and_the_row_stays_aborted() {
        let (mut store, d) = store("killfail", false);
        store.save_builder_pids(BOARD, &[launcher()]).expect("pids");
        let mut spy = Spy(Vec::new(), Err("denied".into()));
        let lines = pass(
            &mut store,
            BOARD,
            1_101,
            &mut mux(Ok(Keyed::None)),
            &mut spy,
        )
        .expect("pass");
        assert!(lines[1].contains("could not be signalled"), "{lines:?}");
        // The record survives another pass (and the next restart): the stop is retried.
        pass(
            &mut store,
            BOARD,
            1_102,
            &mut mux(Ok(Keyed::None)),
            &mut spy,
        )
        .expect("pass");
        assert_eq!(spy.0.len(), 2);
        assert_eq!(store.load_builder_pids(BOARD).expect("pids").len(), 1);
        assert!(!row(&store).0.live());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_launcher_not_yet_gone_is_retried_by_the_next_pass_then_forgotten() {
        let (mut store, d) = store("retry", false);
        store.save_builder_pids(BOARD, &[launcher()]).expect("pids");
        let mut spy = Spy(Vec::new(), Ok(Stopped::Signalled));
        pass(
            &mut store,
            BOARD,
            1_101,
            &mut mux(Ok(Keyed::None)),
            &mut spy,
        )
        .expect("pass");
        // Still there after the SIGTERM: the record stays and the next pass asks again.
        pass(
            &mut store,
            BOARD,
            1_102,
            &mut mux(Ok(Keyed::None)),
            &mut spy,
        )
        .expect("pass");
        assert_eq!(spy.0.len(), 2);
        spy.1 = Ok(Stopped::Gone);
        pass(
            &mut store,
            BOARD,
            1_103,
            &mut mux(Ok(Keyed::None)),
            &mut spy,
        )
        .expect("pass");
        assert!(store.load_builder_pids(BOARD).expect("pids").is_empty());
        pass(
            &mut store,
            BOARD,
            1_104,
            &mut mux(Ok(Keyed::None)),
            &mut spy,
        )
        .expect("pass");
        assert_eq!(spy.0.len(), 3);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_row_left_alone_stops_nothing() {
        let (mut store, d) = store("keepkill", false);
        store.save_builder_pids(BOARD, &[launcher()]).expect("pids");
        let mut spy = Spy(Vec::new(), Ok(Stopped::Signalled));
        // Before launch_by: nothing to decide, nothing to stop.
        pass(
            &mut store,
            BOARD,
            1_100,
            &mut mux(Ok(Keyed::None)),
            &mut spy,
        )
        .expect("pass");
        assert!(spy.0.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    fn mux(found: Result<Keyed, String>) -> Mux {
        Mux(found, Vec::new())
    }

    #[test]
    fn an_unopened_session_past_launch_by_is_aborted_and_its_generation_moves() {
        let (mut store, d) = store("unopened", false);
        let mut m = mux(Ok(Keyed::None));
        let lines = pass(&mut store, BOARD, 1_101, &mut m, &mut NoProcs).expect("pass");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("aborted"), "{lines:?}");
        assert!(m.1.is_empty(), "no lookup for a launch that never opened");
        let (s, l) = row(&store);
        assert!(matches!(
            s.phase,
            Phase::Ended {
                end: End::Aborted,
                at: 1_101
            }
        ));
        assert_eq!(l.generation, 2);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_session_before_its_deadline_is_untouched() {
        let (mut store, d) = store("young", false);
        let lines = pass(
            &mut store,
            BOARD,
            1_100,
            &mut mux(Ok(Keyed::None)),
            &mut NoProcs,
        )
        .expect("pass");
        assert!(lines.is_empty());
        assert!(row(&store).0.live());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_late_launcher_is_refused_after_the_abort() {
        let (mut store, d) = store("late", false);
        pass(
            &mut store,
            BOARD,
            1_101,
            &mut mux(Ok(Keyed::None)),
            &mut NoProcs,
        )
        .expect("pass");
        let late = admitted();
        let err = fence::save(&mut store, BOARD, &late, 1, None).expect_err("fenced");
        assert!(err.contains("fenced"), "{err}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_opened_legacy_row_with_no_block_under_its_key_is_left_never_aborted() {
        // A launch from before keys has no row in the keyed table, so a
        // key-capable mux answering none proves nothing.
        let (mut store, d) = store("legacy", true);
        store.save_builder_keyed(BOARD, &[]).expect("unkeyed");
        let mut m = mux(Ok(Keyed::None));
        assert!(pass(&mut store, BOARD, 1_500, &mut m, &mut NoProcs)
            .expect("pass")
            .is_empty());
        let lines = pass(&mut store, BOARD, 1_501, &mut m, &mut NoProcs).expect("pass");
        assert!(
            lines[0].contains("left") && lines[0].contains("predates"),
            "{lines:?}"
        );
        assert_eq!(m.1, [launch::key(BOARD, MsgId(7), 1, 1)]);
        let (s, l) = row(&store);
        assert!(s.live());
        assert_eq!((l.generation, l.block), (1, None));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_opened_keyed_row_with_no_block_under_its_key_is_aborted() {
        let (mut store, d) = store("keyed", true);
        let mut m = mux(Ok(Keyed::None));
        assert!(pass(&mut store, BOARD, 1_500, &mut m, &mut NoProcs)
            .expect("pass")
            .is_empty());
        let lines = pass(&mut store, BOARD, 1_501, &mut m, &mut NoProcs).expect("pass");
        assert!(
            lines[0].contains("aborted") && lines[0].contains("under its key"),
            "{lines:?}"
        );
        let (s, l) = row(&store);
        assert!(matches!(
            s.phase,
            Phase::Ended {
                end: End::Aborted,
                ..
            }
        ));
        assert_eq!((l.generation, l.block), (2, None));
        let _ = std::fs::remove_dir_all(d);
    }

    /// A mux shared by two boards: it holds one live block, under board
    /// `A`'s key for claim 7 session 1.
    struct Shared(String);

    impl Lookup for Shared {
        fn find(&mut self, key: &str) -> Result<Keyed, String> {
            Ok(match key == self.0 {
                true => Keyed::Live("BA".into()),
                false => Keyed::None,
            })
        }
    }

    #[test]
    fn two_boards_with_the_same_ids_do_not_see_each_others_blocks() {
        let (mut store, d) = store("shared", true);
        let mut mux = Shared(launch::key("boardA", MsgId(7), 1, 1));
        // Board A's own pass finds its block (live, so left).
        let a = pass(&mut store, "boardA", 1_501, &mut mux, &mut NoProcs).expect("pass");
        assert!(a.is_empty(), "boardA has no rows here: {a:?}");
        // The rows sit under BOARD; its key differs from A's, so it finds
        // nothing of A's: its own launch has no block under its key, and it
        // is not bound to A's.
        let lines = pass(&mut store, BOARD, 1_501, &mut mux, &mut NoProcs).expect("pass");
        assert!(
            lines[0].contains("aborted") && !lines[0].contains("BA"),
            "{lines:?}"
        );
        assert_eq!(row(&store).1.block, None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_ended_block_binds_and_ends_the_session() {
        let (mut store, d) = store("ended", true);
        let lines = pass(
            &mut store,
            BOARD,
            1_501,
            &mut mux(Ok(Keyed::Ended("B9".into()))),
            &mut NoProcs,
        )
        .expect("pass");
        assert!(
            lines[0].contains("B9") && lines[0].contains("aborted"),
            "{lines:?}"
        );
        let (s, l) = row(&store);
        assert!(!s.live());
        assert_eq!(l.block.as_deref(), Some("B9"));
        // Bound and ended: the next pass has nothing to decide.
        let again = pass(
            &mut store,
            BOARD,
            9_999,
            &mut mux(Ok(Keyed::None)),
            &mut NoProcs,
        )
        .expect("pass");
        assert!(again.is_empty(), "{again:?}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_live_block_or_an_unreachable_mux_leaves_the_row_for_the_next_pass() {
        let (mut store, d) = store("left", true);
        for found in [Ok(Keyed::Live("B9".into())), Err("no socket".to_owned())] {
            let lines =
                pass(&mut store, BOARD, 1_501, &mut mux(found), &mut NoProcs).expect("pass");
            assert!(lines[0].contains("left"), "{lines:?}");
            let (s, l) = row(&store);
            assert!(s.live());
            assert_eq!((l.generation, l.block), (1, None));
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
