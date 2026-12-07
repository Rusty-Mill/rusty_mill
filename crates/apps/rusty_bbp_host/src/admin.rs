//! Open a task and assign roles: moderator operations a host runs once.

use crate::profiles::{self, ProfileSet};
use crate::{now, open_driver};
use rusty_bbp::*;
use rusty_serde::Serialize;
use std::path::Path;

/// Read a roster file: a JSON array of roles (see the spec's Role table).
/// The roles are the orchestrator's to define; the host only passes them on,
/// and the core validates them when the task opens.
pub fn read_roster(file: &Path) -> Result<Vec<Role>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    rusty_serde::json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
}

/// Read a claims config file: a JSON `ClaimsConfig`. The core validates it
/// at open (`bad_claims_config` naming the field).
pub fn read_claims_config(file: &Path) -> Result<ClaimsConfig, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    rusty_serde::json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
}

/// A policy name as `bbp open --policy` spells it.
pub fn parse_policy(name: &str) -> Result<SchedulingPolicy, String> {
    match name {
        "turn-based" => Ok(SchedulingPolicy::TurnBased),
        "event-driven" => Ok(SchedulingPolicy::EventDriven),
        other => Err(format!(
            "unknown --policy {other}: turn-based or event-driven"
        )),
    }
}

/// The policy a task opens under when none is named: event-driven, which
/// allows one live turn, and turn-based for a task that allows several.
pub fn default_policy(max_live_turns: u32) -> SchedulingPolicy {
    if max_live_turns > 1 {
        SchedulingPolicy::TurnBased
    } else {
        SchedulingPolicy::EventDriven
    }
}

/// Open `task` in the store at `dir` with `brief` as its brief. The profile
/// set is frozen first; its digest is the task's `profile_digest`. A task
/// that is already open keeps its frozen file: the core's `AlreadyOpen`
/// rejection is returned before anything is written. `roster` is recorded in
/// the log and cannot change; an invalid one is refused with `BadRoster`.
pub fn open_task(
    dir: &Path,
    task: &TaskId,
    repo: &str,
    brief: &[u8],
    human: &PrincipalId,
    set: &ProfileSet,
    roster: Vec<Role>,
) -> Result<Response, String> {
    open_task_live(
        dir,
        task,
        repo,
        brief,
        human,
        set,
        roster,
        1,
        default_policy(1),
    )
}

/// As [`open_task`], allowing `max_live_turns` concurrent turns (1 to the
/// roster size; the core refuses any other value with `BadLiveTurns`) and
/// scheduling under `policy`. The moderator launches one harness per live turn.
#[allow(clippy::too_many_arguments)]
pub fn open_task_live(
    dir: &Path,
    task: &TaskId,
    repo: &str,
    brief: &[u8],
    human: &PrincipalId,
    set: &ProfileSet,
    roster: Vec<Role>,
    max_live_turns: u32,
    policy: SchedulingPolicy,
) -> Result<Response, String> {
    open_task_gated(
        dir,
        task,
        repo,
        brief,
        human,
        set,
        roster,
        (max_live_turns, policy),
        None,
    )
}

/// As [`open_task_live`], with `gates`: `Some(Scratch)` opens a task whose human gates take an
/// unsigned `--as` answer, and is refused before anything is written unless `repo` is on the
/// scratch list ([`crate::scratch_repos`], D195). `None` opens it owned.
#[allow(clippy::too_many_arguments)]
pub fn open_task_gated(
    dir: &Path,
    task: &TaskId,
    repo: &str,
    brief: &[u8],
    human: &PrincipalId,
    set: &ProfileSet,
    roster: Vec<Role>,
    (max_live_turns, policy): (u32, SchedulingPolicy),
    gates: Option<Gates>,
) -> Result<Response, String> {
    if gates == Some(Gates::Scratch) {
        crate::scratch_repos::check(dir, repo)?;
    }
    open_mode(
        dir,
        task,
        repo,
        brief,
        human,
        set,
        roster,
        max_live_turns,
        policy,
        (Mode::Stages, None, gates, || Ok((None, None))),
    )
}

/// Digests of the holdout suite and baseline report an open stages.
type Staged = (Option<Sha256>, Option<Sha256>);

/// `task`'s open lock, waiting for it. Released when the file drops.
fn open_lock(dir: &Path, task: &TaskId) -> Result<std::fs::File, String> {
    let path = dir
        .join("open")
        .join(format!("{}.lock", Sha256::of(task.0.as_bytes()).hex()));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(at)?;
    file.lock().map_err(at)?;
    Ok(file)
}

#[allow(clippy::too_many_arguments)]
fn open_mode(
    dir: &Path,
    task: &TaskId,
    repo: &str,
    brief: &[u8],
    human: &PrincipalId,
    set: &ProfileSet,
    roster: Vec<Role>,
    max_live_turns: u32,
    policy: SchedulingPolicy,
    (mode, claims, gates, stage): (
        Mode,
        Option<ClaimsConfig>,
        Option<Gates>,
        impl FnOnce() -> Result<Staged, String>,
    ),
) -> Result<Response, String> {
    // Held from the opened check through the append: a duplicate or losing
    // concurrent open writes nothing, so it cannot replace the profile set
    // or baseline report a committed `task_opened` froze.
    let _open = open_lock(dir, task)?;
    let master = crate::master::ensure(dir)?;
    let store = FsStore::open(dir).map_err(|e| e.to_string())?;
    let mut d = Driver::new(store, task.clone()).with_master(master);
    let _ = d.reload();
    if d.state.opened {
        return Ok(Response::Rejected(Rejection::new(
            Code::AlreadyOpen,
            "task already opened",
        )));
    }
    let (holdout_digest, baseline_digest) = stage()?;
    let profile_digest = profiles::freeze(dir, task, set)?;
    let blob = d.store.blob_put(brief);
    let cmd = Command::Open(OpenTask {
        gates,
        claims,
        mode,
        task: task.clone(),
        roster,
        repo: repo.to_owned(),
        profile_digest,
        budget: Budget {
            messages: 40,
            bytes: 5_000_000,
            reads: 150,
            reads_per_turn: 30,
            turns: 60,
            iterations: 4,
        },
        turn_ms: 600_000,
        request_ms: 86_400_000,
        max_live_turns,
        brief: blob,
        human: human.clone(),
        policy,
        holdout_digest,
        baseline_digest,
    });
    d.dispatch(&cmd, now()).map_err(|e| format!("{e:?}"))
}

/// Open `task` in claims mode (log schema 5) with `cfg` as its claims config.
///
/// Claims-mode runs execute only sandboxed, so the host refuses the open
/// with `bad_claims_config(sandbox)` unless `sandbox` (the host's probe of
/// its sandbox) succeeds, and with `bad_claims_config(test_paths)` unless
/// the profile set names its `test_paths`. Both checks come before anything
/// is written. A report-only erosion profile is recorded in the report-only
/// ledger before the open, and refused once report-only has expired (D42,
/// [`crate::erosion_window`]). Claims mode grants no turns: one live turn, turn-based.
/// `holdout`, if given, is staged and frozen as the task's holdout suite
/// (#597); the core then waits for a holdout pass before acceptance.
/// `baseline`, if given, is the build suite's run on the task's base
/// (#598, `bbp open --base`): anything but green refuses the open
/// `baseline_red`; a green one is stored, its commit becomes the profile
/// set's `baseline`, and its digest goes in `task_opened`.
#[allow(clippy::too_many_arguments)]
pub fn open_claims_task(
    dir: &Path,
    task: &TaskId,
    repo: &str,
    brief: &[u8],
    human: &PrincipalId,
    set: &ProfileSet,
    holdout: Option<&crate::holdout::HoldoutSet>,
    roster: Vec<Role>,
    cfg: ClaimsConfig,
    baseline: Option<&crate::baseline::Baseline>,
    sandbox: impl FnOnce() -> Result<(), String>,
) -> Result<Response, String> {
    let refuse = |detail: String| {
        Ok(Response::Rejected(Rejection::new(
            Code::BadClaimsConfig,
            detail,
        )))
    };
    if let Err(e) = sandbox() {
        return refuse(format!(
            "sandbox: this host cannot confine claims-mode runs ({e})"
        ));
    }
    if set.test_paths.is_empty() {
        return refuse("test_paths: the profile set must name its test paths".into());
    }
    let based;
    let set = match baseline {
        None => set,
        Some(b) if !b.green() => {
            return Ok(Response::Rejected(Rejection::new(
                Code::BaselineRed,
                b.red_detail(),
            )))
        }
        Some(b) if set.baseline.as_ref().is_some_and(|x| *x != b.base) => {
            return refuse(format!(
                "baseline: the profile set pins {:?}, but --base resolved to {}",
                set.baseline, b.base
            ))
        }
        Some(b) => {
            based = ProfileSet {
                baseline: Some(b.base.clone()),
                ..set.clone()
            };
            &based
        }
    };
    if let Err(e) = set.check_protected() {
        return refuse(format!("protected: {e}"));
    }
    if let Err(e) = set.check_erosion() {
        return refuse(format!("erosion: {e}"));
    }
    // D115: enforced limits must be the ones Nano recorded.
    if let Some(limits) = set.erosion_limits() {
        if let Err(e) = crate::erosion_limits::check(dir, limits) {
            return refuse(format!("erosion: {e}"));
        }
    }
    let repo_dir = Path::new(repo);
    let dirs: &[&Path] = match repo_dir.is_absolute() {
        true => &[repo_dir],
        false => &[],
    };
    if let Some(Err(e)) = holdout.map(|hs| hs.isolated_from(set, dirs)) {
        return refuse(format!("holdout: {e}"));
    }
    // Held until the open below has published its log (D88). Taken before
    // `open_mode`'s per-task open lock; nothing takes them the other way.
    let _admission = match set.erosion_report_only() {
        false => None,
        true => match crate::erosion_window::admit(dir, task, crate::now())? {
            Ok(admission) => Some(admission),
            Err(why) => {
                return refuse(format!(
                    "erosion: report-only has expired ({why}); new report-only tasks pause until Nano approves limits from the calibration numbers (D42)"
                ))
            }
        },
    };
    let stage = || {
        let holdout = holdout
            .map(|hs| crate::holdout::stage(dir, task, hs))
            .transpose()?;
        let baseline = baseline
            .map(|b| crate::baseline::store(dir, task, b))
            .transpose()?;
        Ok((holdout, baseline))
    };
    open_mode(
        dir,
        task,
        repo,
        brief,
        human,
        set,
        roster,
        1,
        SchedulingPolicy::TurnBased,
        (Mode::Claims, Some(cfg), None, stage),
    )
}

/// Adopt `next` as `task`'s holdout suite (#597 G3). A pure addition to the
/// current suite is written by the host (`holdout_extended`); anything that
/// removes or changes a test is staged and refused `human_required`, naming
/// the digest the human adopts with `bbp human holdout-updated`.
pub fn adopt_holdout(
    dir: &Path,
    task: &TaskId,
    next: &crate::holdout::HoldoutSet,
) -> Result<Response, String> {
    let mut d = open_driver(dir, task)?;
    let current = d
        .state
        .claims
        .holdout_digest
        .ok_or("the task has no holdout suite")?;
    let old = crate::holdout::load(dir, task, current)?;
    let build = crate::profiles::load(dir, task, d.state.profile_digest)?;
    if let Err(e) = next.isolated_from(&build, &[]) {
        return Ok(Response::Rejected(Rejection::new(
            Code::BadClaimsConfig,
            format!("holdout: {e}"),
        )));
    }
    let digest = crate::holdout::stage(dir, task, next)?;
    if !next.extends(&old) {
        return Ok(Response::Rejected(Rejection::new(
            Code::HumanRequired,
            format!(
                "holdout {} removes or changes tests; the human adopts it with `bbp human holdout-updated {}`",
                digest.hex(),
                digest.hex()
            ),
        )));
    }
    let cmd = Command::Host {
        op: crate::fresh_op(),
        action: HostAction::HoldoutExtended { digest },
    };
    d.dispatch(&cmd, now()).map_err(|e| format!("{e:?}"))
}

/// `bbp pause` (#598 C-R12): the host pauses an open claims task on a
/// ceiling or the cost breaker. `op` makes a retry a replay (R15), so orch
/// passes the same op for the same pause.
pub fn pause(
    dir: &Path,
    task: &TaskId,
    reason: PauseReason,
    detail: &str,
    op: OpId,
) -> Result<Response, String> {
    let mut d = open_driver(dir, task)?;
    let cmd = Command::Host {
        op,
        action: HostAction::TaskPaused {
            reason,
            detail: detail.to_owned(),
        },
    };
    d.dispatch(&cmd, now()).map_err(|e| format!("{e:?}"))
}

/// `bbp finding` (#1382 C-R13): a non-scoring host note on a claim, such as
/// the witness's call-log head. `op` makes a retry a replay (R15).
pub fn finding(
    dir: &Path,
    task: &TaskId,
    claim: MsgId,
    text: &str,
    refs: Vec<Ref>,
    op: OpId,
) -> Result<Response, String> {
    let mut d = open_driver(dir, task)?;
    let cmd = Command::Host {
        op,
        action: HostAction::Finding {
            claim,
            text: text.to_owned(),
            refs,
        },
    };
    d.dispatch(&cmd, now()).map_err(|e| format!("{e:?}"))
}

/// D104: record one batch of takeover input as the mux delivered it. orch
/// computes `sha256` with [`rusty_bbp::claims::input_chain`]; the core checks
/// order, size, expiry and the chain.
pub fn takeover_input(
    dir: &Path,
    task: &TaskId,
    takeover: u64,
    seq: u64,
    bytes: Vec<u8>,
    sha256: Sha256,
) -> Result<Response, String> {
    host(
        dir,
        task,
        HostAction::TakeoverInput {
            takeover,
            seq,
            bytes: rusty_bbp::Base64Bytes(bytes),
            sha256,
        },
    )
}

/// D104: orch writes a takeover's one end: after a release or the task's end
/// has closed it and the delivered input is drained, or for its own reasons.
pub fn takeover_ended(
    dir: &Path,
    task: &TaskId,
    takeover: u64,
    reason: TakeoverEnd,
) -> Result<Response, String> {
    host(dir, task, HostAction::TakeoverEnded { takeover, reason })
}

/// The `--reason` of `bbp takeover-ended`.
pub fn parse_takeover_end(s: &str) -> Result<TakeoverEnd, String> {
    Ok(match s {
        "expired" => TakeoverEnd::Expired,
        "revoked" => TakeoverEnd::Revoked,
        "turn-ended" => TakeoverEnd::TurnEnded,
        "mux-lost" => TakeoverEnd::MuxLost,
        "released" => TakeoverEnd::Released,
        other => {
            return Err(format!(
                "reason must be released, expired, revoked, turn-ended or mux-lost, got {other}"
            ))
        }
    })
}

fn host(dir: &Path, task: &TaskId, action: HostAction) -> Result<Response, String> {
    let mut d = open_driver(dir, task)?;
    let cmd = Command::Host {
        op: crate::fresh_op(),
        action,
    };
    d.dispatch(&cmd, now()).map_err(|e| format!("{e:?}"))
}

/// A `--reason` of `bbp pause`.
pub fn pause_reason(s: &str) -> Result<PauseReason, String> {
    match s {
        "spend_ceiling" => Ok(PauseReason::SpendCeiling),
        "call_ceiling" => Ok(PauseReason::CallCeiling),
        "breaker" => Ok(PauseReason::Breaker),
        other => Err(format!(
            "--reason must be spend_ceiling, call_ceiling or breaker, got {other}"
        )),
    }
}

pub fn assign(
    dir: &Path,
    task: &TaskId,
    role: &RoleId,
    principal: &PrincipalId,
    vendor: &str,
) -> Result<Response, String> {
    let mut d = open_driver(dir, task)?;
    let cmd = Command::Assign {
        role: role.clone(),
        principal: Principal {
            id: principal.clone(),
            kind: PrincipalKind::Agent {
                role: role.clone(),
                vendor: vendor.to_owned(),
            },
        },
    };
    d.dispatch(&cmd, now()).map_err(|e| format!("{e:?}"))
}

pub fn card(dir: &Path, task: &TaskId) -> Result<Card, String> {
    Ok(open_driver(dir, task)?.state.card())
}

/// What `bbp card` prints: the core's card and the task's scheduling policy,
/// which the card does not carry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CardView {
    #[rusty_serde(flatten)]
    pub card: Card,
    pub policy: SchedulingPolicy,
}

pub fn card_view(dir: &Path, task: &TaskId) -> Result<CardView, String> {
    let d = open_driver(dir, task)?;
    Ok(CardView {
        card: d.state.card(),
        policy: d.state.policy,
    })
}

pub fn tick(dir: &Path, task: &TaskId) -> Result<Response, String> {
    open_driver(dir, task)?
        .dispatch(&Command::Tick, now())
        .map_err(|e| format!("{e:?}"))
}

/// Human gate details and terminal facts from a single log prefix.
/// A missing task is represented by null, distinct from an I/O failure.
pub fn show(dir: &Path, task: &TaskId) -> Result<Option<TaskView>, String> {
    if !log_path_for(dir, task).exists() {
        return Ok(None);
    }
    let d = open_driver(dir, task)?;
    let events = d.store.events(task, 0).map_err(|e| format!("{e:?}"))?;
    Ok(Some(TaskView::from_events(task.clone(), &events)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_names_parse_and_anything_else_is_refused() {
        assert_eq!(parse_policy("turn-based"), Ok(SchedulingPolicy::TurnBased));
        assert_eq!(
            parse_policy("event-driven"),
            Ok(SchedulingPolicy::EventDriven)
        );
        assert!(matches!(parse_policy("EventDriven"), Err(e) if e.contains("--policy")));
        assert!(parse_policy("").is_err());
    }

    #[test]
    fn new_tasks_default_to_event_driven_unless_several_turns_are_live() {
        assert_eq!(default_policy(1), SchedulingPolicy::EventDriven);
        assert_eq!(default_policy(2), SchedulingPolicy::TurnBased);
        // Replay of a log without the field stays turn-based.
        assert_eq!(SchedulingPolicy::default(), SchedulingPolicy::TurnBased);
    }
}
