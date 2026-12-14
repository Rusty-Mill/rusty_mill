//! The launch fence over the store (#1635): the locked reads and writes the
//! launcher's [`Ports::fence`] and `save` do, apart from the launch itself, so
//! they are tested against a real store with no process, token or mux.
//!
//! Every function runs under the one `&mut Store` the directory lock gives;
//! the clock is read inside it, after any wait for the lock, never before.

use orch_bbp::builder::Step;
use orch_lens::builder::Session;
use orch_lens::launch::{Expect, Launch};
use orch_store::Store;
use rusty_bbp::MsgId;

use super::replace;

/// Record `admitted`'s launch, replacing a leftover record of the same
/// `(claim, n)` (orch stopped between this save and the session row's, so
/// the next admission got the same number).
pub fn record(
    store: &mut Store,
    board: &str,
    admitted: &Session,
    now: u64,
    wall_ms: u64,
) -> Result<(), String> {
    let mut launches = store
        .load_builder_launches(board)
        .map_err(|e| e.to_string())?;
    launches.retain(|l| !(l.claim == admitted.claim && l.n == admitted.n));
    launches.push(Launch::new(admitted, now, wall_ms));
    // The launch passes the mux a key (D691), so a lookup can prove its
    // absence; written first, so a launch is never recorded unkeyed by a
    // crash between the two saves.
    let mut keyed = store.load_builder_keyed(board).map_err(|e| e.to_string())?;
    if !keyed.contains(&(admitted.claim, admitted.n)) {
        keyed.push((admitted.claim, admitted.n));
        store
            .save_builder_keyed(board, &keyed)
            .map_err(|e| e.to_string())?;
    }
    // The launcher is this process: recorded so the reconciler can stop it if
    // it hangs past an abort. No readable start time, no record: it is never
    // signalled by a bare pid.
    if let Some(me) = super::launcher::this(admitted.claim, admitted.n) {
        let mut pids = store.load_builder_pids(board).map_err(|e| e.to_string())?;
        pids.retain(|l| !(l.claim == me.claim && l.n == me.n));
        pids.push(me);
        store
            .save_builder_pids(board, &pids)
            .map_err(|e| e.to_string())?;
    }
    store
        .save_builder_launches(board, &launches)
        .map_err(|e| e.to_string())
}

/// Whether the launch holding `generation` may take `step`: its generation,
/// the `admitted` phase and `launch_by` against the clock `now` reads under
/// the lock. For the open it also records `open_by`.
pub fn step(
    store: &mut Store,
    board: &str,
    (claim, n): (MsgId, u32),
    generation: u64,
    step: Step,
    open_wall_ms: u64,
    now: impl FnOnce() -> Result<u64, String>,
) -> Result<(), String> {
    let now = now()?;
    let sessions = store
        .load_builder_sessions(board)
        .map_err(|e| e.to_string())?;
    let mut launches = store
        .load_builder_launches(board)
        .map_err(|e| e.to_string())?;
    let session = sessions
        .iter()
        .find(|s| s.claim == claim && s.n == n)
        .ok_or("no session row")?;
    let at = launches
        .iter()
        .position(|l| l.claim == claim && l.n == n)
        .ok_or("no launch record")?;
    launches[at]
        .fence(session, generation, Expect::Admitted, true, now)
        .map_err(|e| e.to_string())?;
    if step == Step::Open {
        launches[at] = launches[at].clone().authorize_open(now, open_wall_ms);
        store
            .save_builder_launches(board, &launches)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Save `session` as a compare-and-set: refused when the stored generation
/// moved on or the stored row already ended (a reconciler's abort), so a late
/// launcher cannot write over it. There is no deadline here: a launch that
/// ran past `launch_by` still records its end. A row with no launch record
/// saves as before. `block` is bound to the record the first time it is known.
pub fn save(
    store: &mut Store,
    board: &str,
    session: &Session,
    generation: u64,
    block: Option<String>,
) -> Result<(), String> {
    let sessions = store
        .load_builder_sessions(board)
        .map_err(|e| e.to_string())?;
    let mut launches = store
        .load_builder_launches(board)
        .map_err(|e| e.to_string())?;
    let at = launches
        .iter()
        .position(|l| l.claim == session.claim && l.n == session.n);
    if let Some(at) = at {
        let stored = sessions
            .iter()
            .find(|s| s.claim == session.claim && s.n == session.n);
        if launches[at].generation != generation || stored.is_some_and(|s| !s.live()) {
            return Err(format!(
                "fenced: generation {generation} (stored {}), row {}",
                launches[at].generation,
                stored.map_or("missing", |s| if s.live() { "live" } else { "ended" })
            ));
        }
    }
    store
        .save_builder_sessions(board, &replace(sessions, session))
        .map_err(|e| e.to_string())?;
    match (at, block) {
        (Some(at), Some(block)) if launches[at].block.is_none() => {
            launches[at] = launches[at].clone().bind(block);
            store
                .save_builder_launches(board, &launches)
                .map_err(|e| e.to_string())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orch_lens::builder::{End, Phase};
    use orch_lens::launch::abort;

    const BOARD: &str = "b";
    const WALL: u64 = 1_000;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("orch-fence-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn admitted(n: u32) -> Session {
        Session {
            claim: MsgId(7),
            n,
            started: 100,
            phase: Phase::Admitted,
            tokens_in: 0,
            tokens_out: 0,
            run: None,
        }
    }

    /// A store holding admitted session 1 and its record, `launch_by` 1_100.
    fn admitted_store(tag: &str) -> (Store, std::path::PathBuf) {
        let d = dir(tag);
        std::fs::create_dir_all(&d).expect("dir");
        let mut store =
            crate::test_lock::retry_locked(|| Store::open(&d).map_err(|e| e.to_string()))
                .expect("store");
        let s = admitted(1);
        store
            .save_builder_sessions(BOARD, std::slice::from_ref(&s))
            .expect("row");
        record(&mut store, BOARD, &s, 100, WALL).expect("record");
        (store, d)
    }

    fn at(now: u64) -> impl FnOnce() -> Result<u64, String> {
        move || Ok(now)
    }

    fn go(store: &mut Store, generation: u64, s: Step, now: u64) -> Result<(), String> {
        step(store, BOARD, (MsgId(7), 1), generation, s, 500, at(now))
    }

    #[test]
    fn recording_a_launch_marks_it_keyed_once() {
        let (mut store, d) = admitted_store("keyed");
        assert_eq!(
            store.load_builder_keyed(BOARD).expect("keyed"),
            [(MsgId(7), 1)]
        );
        // A leftover record of the same session is replaced, not listed twice.
        record(&mut store, BOARD, &admitted(1), 100, WALL).expect("again");
        assert_eq!(
            store.load_builder_keyed(BOARD).expect("keyed"),
            [(MsgId(7), 1)]
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn steps_pass_until_launch_by_and_the_open_records_open_by() {
        let (mut store, d) = admitted_store("steps");
        assert_eq!(go(&mut store, 1, Step::Prepare, 1_100), Ok(()));
        assert_eq!(go(&mut store, 1, Step::Hold, 1_100), Ok(()));
        assert!(
            go(&mut store, 1, Step::Open, 1_101).is_err(),
            "past launch_by"
        );
        assert_eq!(go(&mut store, 1, Step::Open, 1_000), Ok(()));
        let l = &store.load_builder_launches(BOARD).expect("load")[0];
        assert_eq!(l.open_by, Some(1_500));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_clock_is_read_inside_the_step_not_before() {
        let (mut store, d) = admitted_store("clock");
        let read = std::cell::Cell::new(false);
        let r = step(
            &mut store,
            BOARD,
            (MsgId(7), 1),
            1,
            Step::Prepare,
            500,
            || {
                read.set(true);
                Ok(5_000)
            },
        );
        assert!(read.get(), "read by the step itself");
        assert!(r.is_err(), "an expired launch passes no step");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_stale_generation_or_ended_row_refuses_steps_and_saves() {
        let (mut store, d) = admitted_store("stale");
        let launch = store.load_builder_launches(BOARD).expect("l")[0].clone();
        let (ended, moved) = abort(admitted(1), launch, 1, 500).expect("abort");
        store
            .save_builder_sessions(BOARD, std::slice::from_ref(&ended))
            .expect("row");
        store
            .save_builder_launches(BOARD, &[moved])
            .expect("launch");
        assert!(go(&mut store, 1, Step::Hold, 600)
            .unwrap_err()
            .contains("stale"));
        // The late launcher's own end is refused and leaves the abort alone.
        let late = admitted(1)
            .launch()
            .expect("launch")
            .end(End::Failed, 700)
            .expect("end");
        let e = save(&mut store, BOARD, &late, 1, None).unwrap_err();
        assert!(e.starts_with("fenced"), "{e}");
        let rows = store.load_builder_sessions(BOARD).expect("rows");
        assert_eq!(
            rows[0].phase,
            Phase::Ended {
                end: End::Aborted,
                at: 500
            }
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_save_past_launch_by_is_allowed_and_binds_the_block_once() {
        let (mut store, d) = admitted_store("late");
        let running = admitted(1).launch().expect("launch");
        save(&mut store, BOARD, &running, 1, Some("blk".into())).expect("running");
        // Long after launch_by: the end still lands.
        let done = running.end(End::Failed, 99_999).expect("end");
        save(&mut store, BOARD, &done, 1, Some("other".into())).expect("end saves");
        let l = &store.load_builder_launches(BOARD).expect("l")[0];
        assert_eq!(l.block.as_deref(), Some("blk"), "bound once");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_row_with_no_record_saves_as_before() {
        let d = dir("none");
        std::fs::create_dir_all(&d).expect("dir");
        let mut store =
            crate::test_lock::retry_locked(|| Store::open(&d).map_err(|e| e.to_string()))
                .expect("store");
        save(&mut store, BOARD, &admitted(1), 1, None).expect("saves");
        assert_eq!(store.load_builder_sessions(BOARD).expect("rows").len(), 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_orphan_record_is_replaced_not_duplicated() {
        let (mut store, d) = admitted_store("orphan");
        // Orch stopped before the row saved: the next admission reuses n=1.
        store.save_builder_sessions(BOARD, &[]).expect("rows gone");
        record(&mut store, BOARD, &admitted(1), 900, WALL).expect("records again");
        let launches = store.load_builder_launches(BOARD).expect("l");
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0].launch_by, 1_900);
        let _ = std::fs::remove_dir_all(d);
    }
}
