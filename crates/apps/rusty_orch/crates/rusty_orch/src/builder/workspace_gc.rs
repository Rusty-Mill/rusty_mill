//! #1380 S5: session reservations, the admission floor and `workspace gc`
//! (design §6). The rules are `orch_bbp::workspace::gc`; this is the I/O,
//! with the process table, the cgroups and the session rows behind [`Host`]
//! so the cases are tested offline.

use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use orch_bbp::workspace::gc::{self, Fate, Owner, Phase, Reservation, Row};
use orch_bbp::workspace::{SessionPaths, Workspace};
use orch_lens::builder::Session;

use super::live::{git, populated};
use super::workspace::{lock, view_used_path};

/// What GC asks the machine.
pub trait Host {
    /// Whether `owner` is still the process that reserved a session.
    fn alive(&self, owner: &Owner) -> bool;
    /// Whether session `n` of `claim` has no cgroup, or an empty one.
    fn cgroup_empty(&self, claim: &str, n: u32) -> bool;
    /// What orch's builder session row says.
    fn row(&self, claim: &str, n: u32) -> Row;
}

/// The real machine: `/proc`, the builders' cgroups below `cgroup_parent`
/// and the saved session rows.
pub struct Real {
    pub cgroup_parent: PathBuf,
    pub rows: Vec<Session>,
}

impl Host for Real {
    fn alive(&self, o: &Owner) -> bool {
        current_boot().as_deref() == Some(o.boot_id.as_str())
            && start_ticks(o.pid) == Some(o.start_ticks)
    }

    fn cgroup_empty(&self, claim: &str, n: u32) -> bool {
        let prefix = format!("builder-{claim}-{n}-");
        let Ok(dir) = fs::read_dir(&self.cgroup_parent) else {
            return true;
        };
        dir.flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
            .all(|e| {
                fs::read_to_string(e.path().join("cgroup.events"))
                    .ok()
                    .and_then(|t| populated(&t).ok())
                    .is_none_or(|p| !p)
            })
    }

    fn row(&self, claim: &str, n: u32) -> Row {
        match self
            .rows
            .iter()
            .find(|s| s.claim.0.to_string() == claim && s.n == n)
        {
            None => Row::Missing,
            Some(s) if s.live() => Row::Open,
            Some(_) => Row::Ended,
        }
    }
}

fn current_boot() -> Option<String> {
    fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .ok()
        .map(|s| s.trim().to_owned())
}

/// Field 22 of `/proc/<pid>/stat`, read after the last `)` since the name may
/// hold spaces and parentheses.
fn start_ticks(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.rsplit_once(')')?.1;
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// This process as a reservation owner.
///
/// # Errors
///
/// When `/proc` does not give the start time or the boot id.
pub fn current_owner() -> Result<Owner, String> {
    let pid = std::process::id();
    Ok(Owner {
        pid,
        start_ticks: start_ticks(pid).ok_or("no start time in /proc/self/stat")?,
        boot_id: current_boot().ok_or("no boot id")?,
    })
}

/// Free bytes on the filesystem holding `path`.
///
/// # Errors
///
/// When the path or the `statfs` call fails.
pub fn free_bytes(path: &Path) -> Result<u64, String> {
    let c = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    rusty_libc::fs::statfs(&c)
        .map(|s| s.available_bytes())
        .map_err(|e| format!("statfs {}: {e:?}", path.display()))
}

/// Admit session `sp`: refuse under the free-space floor, then create its
/// dir with `state` as the first file, all under the lock and before any
/// other file of the session exists (§6.1).
///
/// # Errors
///
/// When free space is under `floor`, or a filesystem step or the lock fails.
pub fn reserve(
    ws: &Workspace,
    sp: &SessionPaths,
    res: &Reservation,
    floor: u64,
) -> Result<(), String> {
    let _held = lock(ws)?;
    gc::admit(free_bytes(ws.dir())?, floor)?;
    fs::create_dir_all(&sp.dir).map_err(|e| format!("{}: {e}", sp.dir.display()))?;
    write_state(sp, res)
}

/// Move session `sp` to `phase`, under the lock; one atomic rename.
///
/// # Errors
///
/// When the state cannot be read or written.
pub fn set_phase(ws: &Workspace, sp: &SessionPaths, phase: Phase) -> Result<(), String> {
    let _held = lock(ws)?;
    let mut res = read_state(&sp.state)?;
    res.state = phase;
    write_state(sp, &res)
}

/// Finish session `sp`: its witness and candidate are recorded, so its dir
/// goes (§6.1 normal end). GC is the fallback.
///
/// # Errors
///
/// When the lock or the removal fails.
pub fn finish(ws: &Workspace, sp: &SessionPaths) -> Result<(), String> {
    let _held = lock(ws)?;
    fs::remove_dir_all(&sp.dir).map_err(|e| format!("{}: {e}", sp.dir.display()))
}

fn write_state(sp: &SessionPaths, res: &Reservation) -> Result<(), String> {
    let text = rusty_serde::json::to_string(res).map_err(|e| e.to_string())?;
    rusty_atomic_file::write_private(&sp.state, text.as_bytes())
        .map_err(|e| format!("{}: {e}", sp.state.display()))
}

fn read_state(path: &Path) -> Result<Reservation, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    rusty_serde::json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// What one GC pass did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub collected: Vec<String>,
    /// Stale sessions kept because their diff may be the only copy.
    pub reported: Vec<String>,
    pub views: Vec<String>,
    pub repacked: bool,
}

/// One GC pass under the lock (§6.2): collect `finished` and recoverably stale
/// sessions, report the rest, collect idle unnamed views, and repack the base
/// only when no reservation remains.
///
/// # Errors
///
/// When the lock or a listing fails. A session whose state cannot be read is
/// reported, never collected.
pub fn collect(ws: &Workspace, host: &dyn Host, now_ms: u64) -> Result<Report, String> {
    let _held = lock(ws)?;
    let mut report = Report::default();
    let mut kept = Vec::new();
    for (claim, n, dir) in sessions(&ws.dir().join("sessions"))? {
        let name = format!("{claim}/{n}");
        let Ok(res) = read_state(&dir.join("state")) else {
            report.reported.push(format!("{name}: unreadable state"));
            continue;
        };
        let owner_alive = host.alive(&res.owner);
        let (empty, row) = (host.cgroup_empty(&claim, n), host.row(&claim, n));
        match gc::fate(&res, owner_alive, empty, row) {
            Fate::Collect => {
                fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                report.collected.push(name);
            }
            Fate::Report => {
                report.reported.push(name);
                kept.push(res);
            }
            Fate::Keep => kept.push(res),
        }
    }
    report.views = collect_views(ws, now_ms, &kept)?;
    if gc::may_repack(&kept) && report.reported.is_empty() && ws.base_objects().exists() {
        git(
            &ws.base_objects(),
            &["repack", "-a", "-d", "--keep-unreachable", "-q"],
        )?;
        report.repacked = true;
    }
    Ok(report)
}

/// `(claim, n, dir)` for every `sessions/<claim>/<n>`; none when absent.
fn sessions(root: &Path) -> Result<Vec<(String, u32, PathBuf)>, String> {
    let Ok(claims) = fs::read_dir(root) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for claim in claims.flatten() {
        let Ok(ns) = fs::read_dir(claim.path()) else {
            continue;
        };
        for n in ns.flatten() {
            if let Ok(num) = n.file_name().to_string_lossy().parse::<u32>() {
                out.push((
                    claim.file_name().to_string_lossy().into_owned(),
                    num,
                    n.path(),
                ));
            }
        }
    }
    out.sort();
    Ok(out)
}

fn collect_views(ws: &Workspace, now_ms: u64, kept: &[Reservation]) -> Result<Vec<String>, String> {
    let dir = ws.dir().join("views");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut gone = Vec::new();
    for e in entries.flatten() {
        let commit = e.file_name().to_string_lossy().into_owned();
        if ws.view(&commit).is_err() {
            continue;
        }
        let used = fs::metadata(view_used_path(ws, &commit))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        if !gc::view_collectable(&commit, used, now_ms, kept) {
            continue;
        }
        // A view is read-only all the way down: let the dirs be removed.
        make_writable(&e.path())?;
        fs::remove_dir_all(e.path()).map_err(|e2| format!("{}: {e2}", e.path().display()))?;
        let _ = fs::remove_file(view_used_path(ws, &commit));
        gone.push(commit);
    }
    gone.sort();
    Ok(gone)
}

fn make_writable(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let set = |p: &Path| {
        let mut perm = fs::symlink_metadata(p)?.permissions();
        perm.set_mode(perm.mode() | 0o200);
        fs::set_permissions(p, perm)
    };
    set(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
    {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            make_writable(&e.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A host with a fixed process table, cgroups and rows.
    #[derive(Default)]
    struct Fake {
        alive: Vec<u32>,
        busy: Vec<(String, u32)>,
        rows: BTreeMap<(String, u32), Row>,
    }

    impl Host for Fake {
        fn alive(&self, o: &Owner) -> bool {
            self.alive.contains(&o.pid)
        }
        fn cgroup_empty(&self, claim: &str, n: u32) -> bool {
            !self.busy.contains(&(claim.to_owned(), n))
        }
        fn row(&self, claim: &str, n: u32) -> Row {
            self.rows
                .get(&(claim.to_owned(), n))
                .copied()
                .unwrap_or(Row::Missing)
        }
    }

    const C: &str = "0123456789abcdef0123456789abcdef01234567";

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orch-gc-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn res(pid: u32, state: Phase, view: Option<&str>) -> Reservation {
        Reservation {
            state,
            owner: Owner {
                pid,
                start_ticks: 1,
                boot_id: "b".into(),
            },
            commit: C.into(),
            view: view.map(str::to_owned),
            since_ms: 0,
        }
    }

    /// Reserve session `claim`/1 as `r`, with a file standing for its clone.
    fn session(ws: &Workspace, claim: &str, r: &Reservation) -> SessionPaths {
        let sp = ws.session(claim, 1).unwrap();
        reserve(ws, &sp, r, 0).unwrap();
        fs::create_dir_all(&sp.wt).unwrap();
        sp
    }

    #[test]
    fn gc_keeps_a_session_being_prepared_or_finalized_by_a_live_owner() {
        let root = tmp("live");
        let ws = Workspace::at(&root.join("p")).unwrap();
        let prep = session(&ws, "a", &res(10, Phase::Reserved, None));
        let fin = session(&ws, "b", &res(10, Phase::Finalizing, None));
        let host = Fake {
            alive: vec![10],
            ..Fake::default()
        };
        let r = collect(&ws, &host, 0).unwrap();
        assert_eq!(r, Report::default());
        assert!(prep.wt.exists() && fin.wt.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gc_collects_a_stale_session_only_when_its_row_is_ended() {
        let root = tmp("stale");
        let ws = Workspace::at(&root.join("p")).unwrap();
        let ended = session(&ws, "a", &res(10, Phase::Running, None));
        let open = session(&ws, "b", &res(10, Phase::Finalizing, None));
        let never = session(&ws, "c", &res(10, Phase::Reserved, None));
        let mut host = Fake::default();
        host.rows.insert(("a".into(), 1), Row::Ended);
        host.rows.insert(("b".into(), 1), Row::Open);
        let r = collect(&ws, &host, 0).unwrap();
        assert_eq!(r.collected, ["a/1", "c/1"]);
        assert_eq!(r.reported, ["b/1"]);
        assert!(!ended.dir.exists() && !never.dir.exists() && open.wt.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gc_keeps_a_session_whose_cgroup_is_still_populated() {
        let root = tmp("busy");
        let ws = Workspace::at(&root.join("p")).unwrap();
        let sp = session(&ws, "a", &res(10, Phase::Running, None));
        let mut host = Fake {
            busy: vec![("a".into(), 1)],
            ..Fake::default()
        };
        host.rows.insert(("a".into(), 1), Row::Ended);
        assert_eq!(collect(&ws, &host, 0).unwrap(), Report::default());
        assert!(sp.wt.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_state_that_cannot_be_read_is_reported_not_collected() {
        let root = tmp("bad");
        let ws = Workspace::at(&root.join("p")).unwrap();
        let sp = session(&ws, "a", &res(10, Phase::Running, None));
        fs::write(&sp.state, "{").unwrap();
        let r = collect(&ws, &Fake::default(), 0).unwrap();
        assert!(r.collected.is_empty() && r.reported.len() == 1, "{r:?}");
        assert!(sp.wt.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_reused_pid_with_another_start_time_is_not_the_owner() {
        let me = current_owner().unwrap();
        let host = Real {
            cgroup_parent: PathBuf::from("/nonexistent"),
            rows: Vec::new(),
        };
        assert!(host.alive(&me));
        assert!(!host.alive(&Owner {
            start_ticks: me.start_ticks + 1,
            ..me.clone()
        }));
        assert!(!host.alive(&Owner {
            boot_id: "other".into(),
            ..me
        }));
    }

    #[test]
    fn a_finished_session_is_removed_by_its_owner_and_a_phase_move_persists() {
        let root = tmp("finish");
        let ws = Workspace::at(&root.join("p")).unwrap();
        let sp = session(&ws, "a", &res(10, Phase::Reserved, None));
        set_phase(&ws, &sp, Phase::Running).unwrap();
        assert_eq!(read_state(&sp.state).unwrap().state, Phase::Running);
        finish(&ws, &sp).unwrap();
        assert!(!sp.dir.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn admission_under_the_floor_makes_no_session() {
        let root = tmp("floor");
        let ws = Workspace::at(&root.join("p")).unwrap();
        let sp = ws.session("a", 1).unwrap();
        let err = reserve(&ws, &sp, &res(10, Phase::Reserved, None), u64::MAX).unwrap_err();
        assert!(err.contains("floor"), "{err}");
        assert!(!sp.dir.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    fn touch_view(ws: &Workspace, commit: &str, age_ms: u64) {
        let v = ws.view(commit).unwrap();
        fs::create_dir_all(v.join("d")).unwrap();
        fs::write(v.join("d/f"), "x").unwrap();
        let used = view_used_path(ws, commit);
        fs::write(&used, "").unwrap();
        let at = std::time::SystemTime::now() - std::time::Duration::from_millis(age_ms);
        fs::File::options()
            .write(true)
            .open(&used)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    #[test]
    fn a_view_named_by_a_reservation_is_kept_past_24_h_and_an_idle_one_goes() {
        let root = tmp("views");
        let ws = Workspace::at(&root.join("p")).unwrap();
        let other = "f".repeat(40);
        let two_days = 48 * 3600 * 1000;
        touch_view(&ws, C, two_days);
        touch_view(&ws, &other, two_days);
        let fresh = "e".repeat(40);
        touch_view(&ws, &fresh, 1000);
        session(&ws, "a", &res(10, Phase::Running, Some(C)));
        let host = Fake {
            alive: vec![10],
            ..Fake::default()
        };
        let now = u64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis(),
        )
        .unwrap();
        let r = collect(&ws, &host, now).unwrap();
        assert_eq!(r.views, std::slice::from_ref(&other));
        assert!(ws.view(C).unwrap().exists() && ws.view(&fresh).unwrap().exists());
        assert!(!ws.view(&other).unwrap().exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_base_is_repacked_only_when_no_session_remains() {
        let root = tmp("repack");
        let ws = Workspace::at(&root.join("p")).unwrap();
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let sh = |dir: &Path, s: &str| {
            let ok = std::process::Command::new("sh")
                .args(["-c", s])
                .current_dir(dir)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@t")
                .status()
                .unwrap()
                .success();
            assert!(ok, "{s}");
        };
        sh(
            &repo,
            "git init -q -b main . && echo a > f && git add f && git commit -qm one",
        );
        let head = git(&repo, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_owned();
        super::super::workspace::ensure_commit(&ws, &repo, &head).unwrap();
        let sp = session(&ws, "a", &res(10, Phase::Running, None));
        let host = Fake {
            alive: vec![10],
            ..Fake::default()
        };
        assert!(
            !collect(&ws, &host, 0).unwrap().repacked,
            "a reservation exists"
        );
        finish(&ws, &sp).unwrap();
        assert!(collect(&ws, &host, 0).unwrap().repacked);
        fs::remove_dir_all(&root).unwrap();
    }
}
