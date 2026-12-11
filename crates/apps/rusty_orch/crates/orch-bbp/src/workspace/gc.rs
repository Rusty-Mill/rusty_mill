//! #1380 S5: the pure rules of workspace cleanup (design §6). A session holds
//! a reservation from before its first file until after its witness is
//! recorded; GC decides from that, never from the cgroup alone.

use std::time::Duration;

use rusty_serde::{Deserialize, Serialize};

/// How long a view stays after its last use (D259).
pub const VIEW_TTL: Duration = Duration::from_secs(24 * 3600);

/// Where a session is (§6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    /// Admitted; files are being made.
    Reserved,
    /// The jail is launched.
    Running,
    /// The agent's cgroup is empty; orch is taking the diff and the witness.
    Finalizing,
    /// The witness and candidate (or "no candidate") are recorded.
    Finished,
}

/// The orch process that reserved a session. The start time and boot id keep
/// a reused pid, or a reboot, from passing for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub pid: u32,
    pub start_ticks: u64,
    pub boot_id: String,
}

/// `sessions/<claim>/<n>/state`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    pub state: Phase,
    pub owner: Owner,
    pub commit: String,
    /// The view the session reads, recorded before the view is made or reused.
    pub view: Option<String>,
    pub since_ms: u64,
}

/// What orch's builder session row says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Ended,
    Open,
    /// No row was ever saved.
    Missing,
}

/// What GC does with a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Keep,
    Collect,
    /// Stale, but its diff may be the only copy of the work: kept, and listed.
    Report,
}

/// The fate of a session (§6.1). *Stale* is: the owner is gone **and** the
/// cgroup is empty or was never made. *Recoverably stale* is stale and the
/// row is ended, or never saved for a session still `Reserved`.
pub fn fate(r: &Reservation, owner_alive: bool, cgroup_empty: bool, row: Row) -> Fate {
    if r.state == Phase::Finished {
        return Fate::Collect;
    }
    if owner_alive || !cgroup_empty {
        return Fate::Keep;
    }
    match (row, r.state) {
        (Row::Ended, _) | (Row::Missing, Phase::Reserved) => Fate::Collect,
        _ => Fate::Report,
    }
}

/// A view is collected only when no reservation names it and its last use is
/// older than [`VIEW_TTL`] (D259).
pub fn view_collectable(
    commit: &str,
    last_used_ms: u64,
    now_ms: u64,
    reservations: &[Reservation],
) -> bool {
    let named = reservations
        .iter()
        .any(|r| r.view.as_deref() == Some(commit));
    let idle = now_ms.saturating_sub(last_used_ms);
    !named && u128::from(idle) >= VIEW_TTL.as_millis()
}

/// The base is repacked only when no reservation exists at all.
pub fn may_repack(reservations: &[Reservation]) -> bool {
    reservations.is_empty()
}

/// Admission refuses a session when free space is under the floor.
///
/// # Errors
///
/// When `free` is below `floor`.
pub fn admit(free: u64, floor: u64) -> Result<(), String> {
    if free < floor {
        return Err(format!(
            "workspace disk: {free} bytes free is under the {floor} byte floor"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(state: Phase) -> Reservation {
        Reservation {
            state,
            owner: Owner {
                pid: 1,
                start_ticks: 2,
                boot_id: "b".into(),
            },
            commit: "c".into(),
            view: Some("v".into()),
            since_ms: 0,
        }
    }

    #[test]
    fn a_live_owner_keeps_a_session_while_preparing_or_finalizing() {
        // GC during preparation and after child exit, before the witness.
        assert_eq!(
            fate(&r(Phase::Reserved), true, true, Row::Missing),
            Fate::Keep
        );
        assert_eq!(
            fate(&r(Phase::Finalizing), true, true, Row::Open),
            Fate::Keep
        );
    }

    #[test]
    fn a_live_cgroup_keeps_a_session_whose_owner_is_gone() {
        assert_eq!(
            fate(&r(Phase::Running), false, false, Row::Ended),
            Fate::Keep
        );
    }

    #[test]
    fn a_finished_session_is_collected() {
        assert_eq!(
            fate(&r(Phase::Finished), true, false, Row::Open),
            Fate::Collect
        );
    }

    #[test]
    fn a_stale_session_is_collected_only_when_its_row_is_ended() {
        assert_eq!(
            fate(&r(Phase::Running), false, true, Row::Ended),
            Fate::Collect
        );
        assert_eq!(
            fate(&r(Phase::Running), false, true, Row::Open),
            Fate::Report
        );
        assert_eq!(
            fate(&r(Phase::Finalizing), false, true, Row::Missing),
            Fate::Report
        );
        assert_eq!(
            fate(&r(Phase::Reserved), false, true, Row::Missing),
            Fate::Collect
        );
        assert_eq!(
            fate(&r(Phase::Reserved), false, true, Row::Open),
            Fate::Report
        );
    }

    #[test]
    fn a_named_or_recent_view_is_kept() {
        let day = u64::try_from(VIEW_TTL.as_millis()).unwrap();
        let live = [r(Phase::Running)];
        assert!(
            !view_collectable("v", 0, 2 * day, &live),
            "named, past 24 h"
        );
        assert!(view_collectable("other", 0, 2 * day, &live));
        assert!(
            !view_collectable("other", day, 2 * day - 1, &live),
            "recent"
        );
        assert!(view_collectable("other", 0, day, &[]));
    }

    #[test]
    fn the_base_is_repacked_only_with_no_reservation() {
        assert!(may_repack(&[]));
        assert!(!may_repack(&[r(Phase::Finished)]));
    }

    #[test]
    fn admission_under_the_floor_is_refused() {
        assert!(admit(10, 10).is_ok());
        assert!(admit(9, 10).unwrap_err().contains("floor"));
    }

    #[test]
    fn a_reservation_round_trips_as_json() {
        let a = r(Phase::Finalizing);
        let text = rusty_serde::json::to_string(&a).unwrap();
        assert_eq!(
            rusty_serde::json::from_str::<Reservation>(&text).unwrap(),
            a
        );
    }
}
