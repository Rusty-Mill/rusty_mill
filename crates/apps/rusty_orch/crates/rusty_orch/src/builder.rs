//! `rusty_orch builder run` (#1318 S5): one builder session on one claim,
//! the D167 toy run's entry point. Admits under the store lock, then runs
//! `orch_bbp::builder`'s sequence over [`live`]'s ports and prints the
//! session row as one JSON line. `rusty_orch builder sessions` prints the
//! sessions the store holds, read-only (D199), so a caller can check what was
//! persisted rather than what was printed.
//!
//! The implementation defaults are D189: the extra flags, the holder's
//! deadline past orch's own end, the fd-4 shell redirect, no `recover` here
//! (#1320's loop owns it), the built-in prompt and the `claude-builder`
//! seat. Until #1571's `resolve` lands, the `claude-builder` profile is
//! hardcoded here: program `claude-agent-acp`, `jail` isolation.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use orch_lens::builder::{End, Phase, Session};
use orch_lens::card::Card;
use orch_store::{Store, StoreError};
use rusty_bbp::MsgId;
use rusty_json::{Map, Value};

use crate::args::ArgsError;

#[cfg(target_os = "linux")]
pub mod fence;
#[cfg(target_os = "linux")]
pub mod launcher;
#[cfg(target_os = "linux")]
pub mod live;
#[cfg(target_os = "linux")]
pub mod reconcile;
#[cfg(target_os = "linux")]
pub mod token;
#[cfg(target_os = "linux")]
pub mod witness;
#[cfg(target_os = "linux")]
pub mod workspace;
#[cfg(target_os = "linux")]
pub mod workspace_gc;

/// `<state>/tokens`: session tokens and orch's revoked list, not the store.
pub const TOKENS_DIR: &str = "tokens";

/// The builder's BBP seat and mux `agent` (#1571 §2).
pub const AGENT: &str = "claude-builder";
/// The ACP adapter the jail execs, from the `claude-builder` profile.
pub const PROGRAM: &str = "claude-agent-acp";
/// The file the agent writes to submit (D188); never part of the diff.
pub const SUBMIT: &str = ".lel/submit";
/// How long a save waits for another process's store lock.
const LOCK_WAIT: Duration = Duration::from_secs(30);

pub const USAGE: &str = "usage: rusty_orch builder run <config.json> --bbp <bbp binary> --dir <bbp dir> --task <task>\n           --claim <id> --state <orch state dir> --repo <git repo> --base <commit>\n           --cgroup-parent <dir> --slots <dir> --mux-ctl <rusty-mux-ctl> [--mux-socket <path>]\n           --gateway <ip:port> [--call-log <dir>]\n           --token-key <pem> --token-kid <kid> --lens-policy <lens>.toml\n           [--call-meter-experiment <name>]\n           [--jail <lel-jail>] [--read <dir>]... [--workspace <dir> [--free-floor-bytes <n>]]\n\nRun one builder session on one claim (#1318): admit it, make its worktree from --base,\nopen its cgroup below --cgroup-parent, take an agent slot from --slots, launch\n`lel-jail` running `claude-agent-acp` in a mux block, run one ACP turn, end it and post\nits candidate only when it wrote .lel/submit with a non-empty diff (D188). Prints the\nsession row as one JSON line. --cgroup-parent is the board's `lel-store-<scope>`\ncgroup (`bbp cgroup-scope`), delegated to this user. Each --read adds a read root to the jail.\nWith --workspace (an absolute <root>/<project>, #1380), the session is an alternates clone of the workspace's base mirror, which orch refreshes from --repo; its diff is taken through a sealed git dir outside the jail.\norch mints the session's gateway token, signed with --token-key (its --token-kid in the\ngateway's JWKS) and bound to the --lens-policy, and the jail hands it to the agent in\nANTHROPIC_AUTH_TOKEN. The agent's only network is a loopback port that leads to\n--gateway (a literal ip:port, such as 127.0.0.1:18412), which checks the token and\ncalls the model with the host's login; the jail holds no login. With --call-meter-experiment, count this builder admission against the existing lens meter for\nthat experiment and task before launch. This counts one session, not its provider requests.\nWith --call-log (an absolute\npath, the gateway's `lelPolicy.callLog`), orch reads its token's call log after the session and\nposts what it holds on the claim as host findings (#1382, D401); without it nothing is posted. Linux only.\n\n`rusty_orch builder rerun` takes the same flags (#1635, D338): it starts a fresh session on a claim that\nalready ran one, through the same admission and budget checks, and refuses a claim with no earlier session.\nIt starts clean: no provider session id is captured yet, so there is nothing to resume.\n\n`rusty_orch builder sessions --help` prints the read-only command that lists saved sessions.";

pub const SESSIONS_USAGE: &str = "usage: rusty_orch builder sessions <config.json> --dir <bbp dir> --task <task>\n           --state <orch state dir> [--claim <id>]\n\nPrint the builder sessions the orch store holds for the board (--dir, --task), one\nJSON line each in `builder run`'s row shape without notes, ordered by claim and n;\n--claim keeps one claim's. Read-only (D199): it makes and writes no file. An empty\n--state directory, or one holding only `tokens/` (no store yet), prints nothing. It fails when --state is not a\ndirectory, or holds a store that is partial, corrupt or stays locked.";

pub const RECONCILE_USAGE: &str = "usage: rusty_orch builder reconcile <config.json> --dir <bbp dir> --task <task>\n           --state <orch state dir> --mux-ctl <rusty-mux-ctl> [--mux-socket <path>]\n\nEnd, once and then exit, the builder sessions a crash left stuck (#1635): an admitted\nsession never opened and past its launch_by, and one whose block open was authorized but\nnot bound and is past open_by. The latter asks the mux for the block carrying the launch's\nkey: an ended block binds it and ends it; a live block (adopting it is not built) and an\nunreachable mux leave it; no block ends it only for a launch made with a key (listed in\nthe keyed table), and leaves one that predates keys, since absence proves nothing for it. Each\nchange is a compare-and-set that moves the launch's generation, so a launcher that wakes\nlater is refused. Prints one line per decision. Linux only.";

/// What `builder reconcile` runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileOptions {
    pub config: PathBuf,
    pub dir: PathBuf,
    pub task: String,
    pub state: PathBuf,
    pub mux_ctl: PathBuf,
    pub mux_socket: Option<PathBuf>,
}

/// Parse `reconcile <config> --dir … --task … --state … --mux-ctl …`.
///
/// # Errors
///
/// [`ArgsError::Help`] for `-h`, else a usage error naming the problem.
pub fn reconcile_options(
    argv: impl IntoIterator<Item = String>,
) -> Result<ReconcileOptions, ArgsError> {
    const FLAGS: [&str; 5] = ["--dir", "--task", "--state", "--mux-ctl", "--mux-socket"];
    let mut args = argv.into_iter();
    match args.next().as_deref() {
        Some("reconcile") => {}
        Some("-h" | "--help") | None => return Err(ArgsError::Help),
        Some(other) => {
            return Err(ArgsError::Usage(format!(
                "unknown builder command {other:?}"
            )))
        }
    }
    let Parsed {
        config, mut flags, ..
    } = parse(args, &FLAGS)?;
    let mut take = |f: &str| flags.remove(f);
    Ok(ReconcileOptions {
        config,
        dir: required(take("--dir"), "--dir")?.into(),
        task: required(take("--task"), "--task")?,
        state: required(take("--state"), "--state")?.into(),
        mux_ctl: required(take("--mux-ctl"), "--mux-ctl")?.into(),
        mux_socket: take("--mux-socket").map(PathBuf::from),
    })
}

/// Run `builder reconcile`; Linux only.
///
/// # Errors
///
/// As [`reconcile::run`]; always off Linux.
#[cfg(target_os = "linux")]
pub fn reconcile(o: &ReconcileOptions) -> Result<String, String> {
    reconcile::run(o)
}

/// Run `builder reconcile`; Linux only.
///
/// # Errors
///
/// Always: builders need Linux.
#[cfg(not(target_os = "linux"))]
pub fn reconcile(_: &ReconcileOptions) -> Result<String, String> {
    Err("builder reconcile needs Linux".into())
}

/// `workspace gc`'s usage.
pub const GC_USAGE: &str = "usage: rusty_orch workspace gc <config.json> --workspace <dir> --dir <bbp dir> --task <task>\n           --state <orch state dir> --cgroup-parent <dir>\n\nOne cleanup pass over a project's layered workspace (#1380), under its lock: remove sessions that are\nfinished or recoverably stale (owner gone, cgroup empty, session row ended), list stale sessions whose\nrow is not ended (their diff may be the only copy), remove views unused for 24 h that no session\nnames, and repack the base only when no session remains. Prints one line per decision. Linux only.";

/// `workspace refresh`'s usage.
pub const REFRESH_USAGE: &str = "usage: rusty_orch workspace refresh --workspace <dir> --repo <git repo> --commit <sha> -- <build command>...\n\nWarm a project's shared build cache (#1380, D256): fetch --commit (a full object id) from --repo into the\nworkspace's base mirror, run <build command> in a read-only view of that commit with CARGO_TARGET_DIR set to a\nfresh directory, and swap the result in as base/target only when the build succeeds, so a failed build keeps the\nold cache. Builder sessions then start from a reflink copy of base/target. The build runs unjailed with orch's\nprivileges and runs the repo's build scripts: give it a reviewed commit of the main branch only. The build\nhas an hour. Run it after merges, from a timer or by hand; no builder waits on it. Linux only.";

/// What `workspace refresh` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshOptions {
    pub workspace: PathBuf,
    pub repo: PathBuf,
    pub commit: String,
    pub build: Vec<String>,
}

/// Parse `refresh --workspace … --repo … --commit … -- <build command>…`.
///
/// # Errors
///
/// [`ArgsError::Help`] for `-h`, else a usage error naming the problem.
pub fn refresh_options(
    argv: impl IntoIterator<Item = String>,
) -> Result<RefreshOptions, ArgsError> {
    let mut args = argv.into_iter();
    args.next(); // "refresh", already matched by the caller
    let (mut workspace_dir, mut repo, mut commit) = (None, None, None);
    let mut build = Vec::new();
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "-h" | "--help" => return Err(ArgsError::Help),
            "--" => {
                build = args.by_ref().collect();
                break;
            }
            "--workspace" => &mut workspace_dir,
            "--repo" => &mut repo,
            "--commit" => &mut commit,
            other => return Err(ArgsError::Usage(format!("unexpected argument {other:?}"))),
        };
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or_else(|| ArgsError::Usage(format!("{arg} needs a value")))?;
        if slot.replace(value).is_some() {
            return Err(ArgsError::Usage(format!("duplicate {arg}")));
        }
    }
    if build.is_empty() {
        return Err(ArgsError::Usage(
            "a build command is required after `--`".into(),
        ));
    }
    Ok(RefreshOptions {
        workspace: workspace(required(workspace_dir, "--workspace")?)?,
        repo: required(repo, "--repo")?.into(),
        commit: required(commit, "--commit")?,
        build,
    })
}

/// Run `workspace refresh`.
///
/// # Errors
///
/// When the commit is not a full object id or cannot be fetched, the base is
/// bound to another repository, the build fails or times out, or the swap fails.
#[cfg(target_os = "linux")]
pub fn refresh(o: &RefreshOptions) -> Result<String, String> {
    let ws = orch_bbp::workspace::Workspace::at(&o.workspace).map_err(|e| e.to_string())?;
    workspace::ensure_commit(&ws, &o.repo, &o.commit)?;
    workspace::refresh_target(&ws, &o.commit, &o.build)?;
    Ok(format!("refreshed base/target at {}\n", o.commit))
}

/// Run `workspace refresh`; Linux only.
///
/// # Errors
///
/// Always: workspaces need Linux.
#[cfg(not(target_os = "linux"))]
pub fn refresh(_: &RefreshOptions) -> Result<String, String> {
    Err("workspace refresh needs Linux".into())
}

/// What `workspace gc` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcOptions {
    pub config: PathBuf,
    pub workspace: PathBuf,
    pub dir: PathBuf,
    pub task: String,
    pub state: PathBuf,
    pub cgroup_parent: PathBuf,
}

/// Parse `gc <config> --workspace … --dir … --task … --state … --cgroup-parent …`.
///
/// # Errors
///
/// [`ArgsError::Help`] for `-h`, else a usage error naming the problem.
pub fn gc_options(argv: impl IntoIterator<Item = String>) -> Result<GcOptions, ArgsError> {
    const GC_FLAGS: [&str; 5] = [
        "--workspace",
        "--dir",
        "--task",
        "--state",
        "--cgroup-parent",
    ];
    let mut args = argv.into_iter();
    match args.next().as_deref() {
        Some("gc") => {}
        Some("-h" | "--help") | None => return Err(ArgsError::Help),
        Some(other) => {
            return Err(ArgsError::Usage(format!(
                "unknown workspace command {other:?}"
            )))
        }
    }
    let Parsed {
        config, mut flags, ..
    } = parse(args, &GC_FLAGS)?;
    let mut take = |f: &str| flags.remove(f);
    Ok(GcOptions {
        config,
        workspace: workspace(required(take("--workspace"), "--workspace")?)?,
        dir: required(take("--dir"), "--dir")?.into(),
        task: required(take("--task"), "--task")?,
        state: required(take("--state"), "--state")?.into(),
        cgroup_parent: required(take("--cgroup-parent"), "--cgroup-parent")?.into(),
    })
}

/// Run `workspace gc`.
///
/// # Errors
///
/// When the config, the sessions store, the workspace lock or a removal fails.
#[cfg(target_os = "linux")]
pub fn gc(o: &GcOptions) -> Result<String, String> {
    use orch_bbp::workspace::Workspace;
    let text = std::fs::read_to_string(&o.config)
        .map_err(|e| format!("cannot read {}: {e}", o.config.display()))?;
    orch_lens::LensConfig::parse(&text).map_err(|e| format!("{}: {e}", o.config.display()))?;
    let board = crate::lens::run::board(&o.dir, &o.task)?;
    let host = workspace_gc::Real {
        cgroup_parent: o.cgroup_parent.clone(),
        rows: read_sessions(&o.state, &board)?,
    };
    let ws = Workspace::at(&o.workspace).map_err(|e| e.to_string())?;
    let now = live::now_ms()?;
    let r = workspace_gc::collect(&ws, &host, now)?;
    let lines = r
        .collected
        .iter()
        .map(|s| format!("collected session {s}"))
        .chain(r.reported.iter().map(|s| format!("kept stale session {s}")))
        .chain(r.views.iter().map(|v| format!("collected view {v}")))
        .chain(r.repacked.then(|| "repacked base".to_owned()));
    Ok(lines.map(|l| l + "\n").collect())
}

/// Run `workspace gc`; Linux only.
///
/// # Errors
///
/// Always: workspaces need Linux.
#[cfg(not(target_os = "linux"))]
pub fn gc(_: &GcOptions) -> Result<String, String> {
    Err("workspace gc needs Linux".into())
}

/// What `builder sessions` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionsOptions {
    pub config: PathBuf,
    pub dir: PathBuf,
    pub task: String,
    pub state: PathBuf,
    pub claim: Option<MsgId>,
}

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// `builder rerun` (#1635, D338): admit a fresh session on a claim that
    /// already has one; `run` takes any claim the admission allows.
    pub rerun: bool,
    pub config: PathBuf,
    pub bbp: PathBuf,
    pub dir: PathBuf,
    pub task: String,
    pub claim: MsgId,
    pub state: PathBuf,
    pub repo: PathBuf,
    pub base: String,
    pub cgroup_parent: PathBuf,
    pub slots: PathBuf,
    pub mux_ctl: PathBuf,
    pub mux_socket: Option<PathBuf>,
    pub jail: PathBuf,
    /// Read roots beyond the system ones and `~/.claude`.
    pub read: Vec<PathBuf>,
    /// The session token's inputs (#1382, D233), required since #1412 S4.
    pub token: TokenFlags,
    /// The gateway the agent reaches its model through (#1412 S4, D362).
    pub gateway: SocketAddr,
    /// The gateway's `lelPolicy.callLog` directory (#1382 slice 5): orch reads
    /// its token's log after the session and posts the witness (D401). Unset:
    /// no witness, the run is as before (Nano, 2026-12-08).
    pub call_log: Option<PathBuf>,
    /// Share the existing lens meter for this experiment and task.
    pub call_meter_experiment: Option<String>,
    /// The project's layered workspace, `<root>/<project>` (#1380 S2): the
    /// session gets an alternates clone of its base instead of a worktree of
    /// `--repo`. Unset: the worktree, as before.
    pub workspace: Option<PathBuf>,
    /// A workspace session is refused when its filesystem has less than this
    /// many bytes free (#1380 S5, D258).
    pub free_floor_bytes: u64,
}

/// `--token-key`, `--token-kid` and `--lens-policy` (D233), all required.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenFlags {
    /// orch's P-256 PKCS#8 PEM signing key.
    pub key: PathBuf,
    /// The key's id in the gateway's JWKS.
    pub kid: String,
    /// The builder lens's policy file, `<lens>.toml`.
    pub policy: PathBuf,
}

const FLAGS: [&str; 21] = [
    "--bbp",
    "--dir",
    "--task",
    "--claim",
    "--state",
    "--repo",
    "--base",
    "--cgroup-parent",
    "--slots",
    "--mux-ctl",
    "--mux-socket",
    "--jail",
    "--read",
    "--token-key",
    "--token-kid",
    "--lens-policy",
    "--gateway",
    "--call-log",
    "--call-meter-experiment",
    "--workspace",
    "--free-floor-bytes",
];

/// Parse `run <config> --bbp … --claim … --mux-ctl …`.
///
/// # Errors
///
/// [`ArgsError::Help`] for `-h`, else a usage error naming the problem.
pub fn options(argv: impl IntoIterator<Item = String>) -> Result<Options, ArgsError> {
    let mut args = argv.into_iter();
    let rerun = match args.next().as_deref() {
        Some("run") => false,
        Some("rerun") => true,
        Some("-h" | "--help") | None => return Err(ArgsError::Help),
        Some(other) => {
            return Err(ArgsError::Usage(format!(
                "unknown builder command {other:?}"
            )))
        }
    };
    let Parsed {
        config,
        mut flags,
        read,
    } = parse(args, &FLAGS)?;
    let mut take = |f: &str| flags.remove(f);
    let claim = message_id(required(take("--claim"), "--claim")?)?;
    Ok(Options {
        rerun,
        config,
        bbp: required(take("--bbp"), "--bbp")?.into(),
        dir: required(take("--dir"), "--dir")?.into(),
        task: required(take("--task"), "--task")?,
        claim,
        state: required(take("--state"), "--state")?.into(),
        repo: required(take("--repo"), "--repo")?.into(),
        base: required(take("--base"), "--base")?,
        cgroup_parent: required(take("--cgroup-parent"), "--cgroup-parent")?.into(),
        slots: required(take("--slots"), "--slots")?.into(),
        mux_ctl: required(take("--mux-ctl"), "--mux-ctl")?.into(),
        mux_socket: take("--mux-socket").map(PathBuf::from),
        jail: take("--jail").map_or_else(|| PathBuf::from("lel-jail"), PathBuf::from),
        read,
        token: TokenFlags {
            key: required(take("--token-key"), "--token-key")?.into(),
            kid: required(take("--token-kid"), "--token-kid")?,
            policy: required(take("--lens-policy"), "--lens-policy")?.into(),
        },
        gateway: gateway(&required(take("--gateway"), "--gateway")?)?,
        call_log: take("--call-log").map(call_log).transpose()?,
        call_meter_experiment: take("--call-meter-experiment"),
        workspace: take("--workspace").map(workspace).transpose()?,
        free_floor_bytes: take("--free-floor-bytes")
            .map(|v| {
                v.parse().map_err(|_| {
                    ArgsError::Usage(format!("--free-floor-bytes {v:?} is not a number"))
                })
            })
            .transpose()?
            .unwrap_or(FREE_FLOOR_BYTES),
    })
}

/// The provisional free-space floor, 40 GiB (D258), until Q70 checks BaileyAi.
pub const FREE_FLOOR_BYTES: u64 = 40 << 30;

/// `--workspace`: an absolute directory without `..`.
fn workspace(raw: String) -> Result<PathBuf, ArgsError> {
    orch_bbp::workspace::Workspace::at(std::path::Path::new(&raw))
        .map(|w| w.dir().to_owned())
        .map_err(|e| ArgsError::Usage(format!("--workspace: {e}")))
}

/// `--call-log`: an absolute directory, so a relative path never changes
/// meaning with orch's working directory.
fn call_log(raw: String) -> Result<PathBuf, ArgsError> {
    let path = PathBuf::from(&raw);
    match path.is_absolute() {
        true => Ok(path),
        false => Err(ArgsError::Usage(format!(
            "--call-log {raw:?} is not an absolute path"
        ))),
    }
}

/// `--gateway`: a literal `ip:port`, never a name to resolve (the jail has
/// no DNS), and no port 0.
fn gateway(raw: &str) -> Result<SocketAddr, ArgsError> {
    raw.parse::<SocketAddr>()
        .ok()
        .filter(|a| a.port() != 0)
        .ok_or_else(|| ArgsError::Usage(format!("--gateway {raw:?} is not a literal ip:port")))
}

/// Parse `sessions <config> --dir … --task … --state … [--claim …]`.
///
/// # Errors
///
/// [`ArgsError::Help`] for `-h`, else a usage error naming the problem.
pub fn sessions_options(
    argv: impl IntoIterator<Item = String>,
) -> Result<SessionsOptions, ArgsError> {
    const SESSIONS_FLAGS: [&str; 4] = ["--dir", "--task", "--state", "--claim"];
    let mut args = argv.into_iter();
    match args.next().as_deref() {
        Some("sessions") => {}
        Some("-h" | "--help") | None => return Err(ArgsError::Help),
        Some(other) => {
            return Err(ArgsError::Usage(format!(
                "unknown builder command {other:?}"
            )))
        }
    }
    let Parsed {
        config, mut flags, ..
    } = parse(args, &SESSIONS_FLAGS)?;
    let mut take = |f: &str| flags.remove(f);
    Ok(SessionsOptions {
        config,
        dir: required(take("--dir"), "--dir")?.into(),
        task: required(take("--task"), "--task")?,
        state: required(take("--state"), "--state")?.into(),
        claim: take("--claim").map(message_id).transpose()?,
    })
}

/// A command line after the subcommand: the config path and each flag.
struct Parsed {
    config: PathBuf,
    flags: BTreeMap<&'static str, String>,
    /// Every `--read`, in order (the one repeatable flag).
    read: Vec<PathBuf>,
}

fn parse(
    mut args: impl Iterator<Item = String>,
    known: &[&'static str],
) -> Result<Parsed, ArgsError> {
    let mut config = None;
    let mut flags = BTreeMap::new();
    let mut read = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "-h" || arg == "--help" {
            return Err(ArgsError::Help);
        }
        let Some(flag) = known.iter().find(|f| **f == arg) else {
            if arg.starts_with('-') || config.is_some() {
                return Err(ArgsError::Usage(format!("unexpected argument {arg:?}")));
            }
            config = Some(PathBuf::from(arg));
            continue;
        };
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or_else(|| ArgsError::Usage(format!("{arg} needs a value")))?;
        if *flag == "--read" {
            read.push(PathBuf::from(value));
        } else if flags.insert(*flag, value).is_some() {
            return Err(ArgsError::Usage(format!("duplicate {arg}")));
        }
    }
    let config = config.ok_or_else(|| ArgsError::Usage("a lens config is required".into()))?;
    Ok(Parsed {
        config,
        flags,
        read,
    })
}

fn required(v: Option<String>, flag: &str) -> Result<String, ArgsError> {
    v.ok_or_else(|| ArgsError::Usage(format!("{flag} is required")))
}

fn message_id(v: String) -> Result<MsgId, ArgsError> {
    v.parse()
        .map(MsgId)
        .map_err(|_| ArgsError::Usage(format!("--claim {v:?} is not a message id")))
}

/// Print the board's persisted builder sessions (D199), read-only: the
/// store's own portable read under its existing lock, never `Store::open`,
/// so no lock file or table is made and nothing is written back.
///
/// # Errors
///
/// When the config can't be read or parsed, `--state` is not a directory,
/// the BBP directory can't be resolved, or the store in `--state` is
/// partial (no lock, or no builder table or its records companion),
/// corrupt, or stays locked.
pub fn sessions(o: &SessionsOptions) -> Result<String, String> {
    let text = std::fs::read_to_string(&o.config)
        .map_err(|e| format!("cannot read {}: {e}", o.config.display()))?;
    orch_lens::LensConfig::parse(&text).map_err(|e| format!("{}: {e}", o.config.display()))?;
    let board = crate::lens::run::board(&o.dir, &o.task)?;
    let rows = read_sessions(&o.state, &board)?;
    Ok(session_lines(rows, o.claim))
}

/// The board's saved sessions, read-only: none when `state` holds no store
/// yet. `tokens/` is the session tokens' and the gateway's revoked list (D362
/// item 9), there before any store; an unreadable entry counts as a store.
pub(crate) fn read_sessions(state: &Path, board: &str) -> Result<Vec<Session>, String> {
    let entries = std::fs::read_dir(state)
        .map_err(|e| format!("{} is not a readable directory: {e}", state.display()))?;
    let has_store = entries
        .into_iter()
        .any(|e| e.map_or(true, |e| !is_tokens_dir(&e)));
    if !has_store {
        return Ok(Vec::new());
    }
    read_waiting(state, board, LOCK_WAIT)
}

/// `builder rerun` needs an earlier session on the claim and none still
/// live: the old run is over, and its credentials with it (#1635, design §2
/// step 3). Admission's per-claim limit alone would allow a second live one.
#[cfg(target_os = "linux")]
pub(crate) fn check_rerun(sessions: &[Session], claim: MsgId) -> Result<(), String> {
    let mut mine = sessions.iter().filter(|s| s.claim == claim).peekable();
    if mine.peek().is_none() {
        return Err(format!(
            "claim {claim} has no earlier session to re-run; use `builder run`"
        ));
    }
    if mine.any(Session::live) {
        return Err(format!("claim {claim} still has a live session"));
    }
    Ok(())
}

/// Whether `entry` is the `tokens/` directory itself: a real directory, not
/// a file or a symlink by that name (`DirEntry::file_type` does not follow
/// links). Anything else by that name counts as a store entry.
fn is_tokens_dir(entry: &std::fs::DirEntry) -> bool {
    entry.file_name() == TOKENS_DIR && entry.file_type().is_ok_and(|t| t.is_dir())
}

/// [`Store::read_builder_sessions`], waiting up to `wait` while another
/// process holds the store.
fn read_waiting(state: &Path, board: &str, wait: Duration) -> Result<Vec<Session>, String> {
    let start = std::time::Instant::now();
    loop {
        match Store::read_builder_sessions(state, board) {
            Err(StoreError::Locked(_)) if start.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(200));
            }
            r => return r.map_err(|e| format!("{}: {e}", state.display())),
        }
    }
}

/// `rows` as JSON lines without notes, ordered by claim and n, kept to
/// `claim` when given.
fn session_lines(mut rows: Vec<Session>, claim: Option<MsgId>) -> String {
    rows.retain(|s| claim.is_none_or(|c| s.claim == c));
    rows.sort_by_key(|s| (s.claim.0, s.n));
    rows.iter()
        .map(|s| {
            let mut v = row(s, &[]);
            if let Value::Object(m) = &mut v {
                m.remove("notes");
            }
            format!("{}\n", v.to_json_string())
        })
        .collect()
}

/// The intent file a builder reads first when its base commit has one
/// (D352 item 1, 600-builder-session-design §4 step 3).
pub const INTENT: &str = "INTENT.md";

/// The builder's one prompt (D189 item 5): the claim alone, as before D352.
/// The live builder uses [`builder_prompt`].
pub fn prompt(card: &Card, worktree: &Path) -> String {
    builder_prompt(card, &[], false, worktree)
}

/// The prompt the live builder sends: the claim, `INTENT.md` when the
/// worktree has it, and the texts of the claim's dependencies from
/// [`dep_texts`] (D352 item 1).
pub(crate) fn builder_prompt(
    card: &Card,
    deps: &[(MsgId, String)],
    intent: bool,
    worktree: &Path,
) -> String {
    let mut p = format!(
        "You are a builder for design claim {claim}:\n\n{text}\n\n",
        claim = card.id,
        text = card.text,
    );
    if intent {
        p.push_str(&format!(
            "Read `{INTENT}` in the worktree first: it says what this work is for and states \
             the rules the claim builds on.\n\n"
        ));
    }
    if !deps.is_empty() {
        p.push_str("The claim depends on these claims:\n");
        for (id, text) in deps {
            p.push_str(&format!("- {id}: {text}\n"));
        }
        p.push('\n');
    }
    p.push_str(&format!(
        "Build it in this worktree ({wt}), the only place you can write. Build and run the \
         visible tests as often as you like; those runs cost nothing and are not evidence.\n\n\
         When the change is ready, write the file `{SUBMIT}` (any content) and end your turn: \
         orch then posts your diff as the claim's candidate. If you give up, end your turn \
         without writing it and nothing is posted.",
        wt = worktree.display(),
    ));
    p
}

/// The texts of `card`'s dependencies that are on the board, in `card.deps`
/// order (D352 item 1). A dependency whose class is above the claim's own is
/// left out, so the prompt shows nothing the claim's own routing would not
/// already allow: whichever provider may see the claim may see these.
pub fn dep_texts(card: &Card, cards: &[Card]) -> Vec<(MsgId, String)> {
    card.deps
        .iter()
        .filter_map(|d| cards.iter().find(|c| c.id == *d))
        .filter(|c| orch_lens::class::admit(c.class, card.class))
        .map(|c| (c.id, c.text.clone()))
        .collect()
}

/// The session row as one JSON object, with the notes the run made.
pub fn row(session: &Session, notes: &[String]) -> Value {
    let mut m = Map::new();
    m.insert("claim".into(), Value::from(session.claim.0));
    m.insert("n".into(), Value::from(u64::from(session.n)));
    m.insert("started".into(), Value::from(session.started));
    let (state, at, candidate) = match session.phase {
        Phase::Admitted => ("admitted", None, None),
        Phase::Running => ("running", None, None),
        Phase::Ended { end, at } => match end {
            End::Stored(a) => ("stored", Some(at), Some(a.0)),
            End::Failed => ("failed", Some(at), None),
            End::Aborted => ("aborted", Some(at), None),
        },
    };
    m.insert("state".into(), Value::from(state));
    m.insert("ended".into(), at.map_or(Value::Null, Value::from));
    m.insert(
        "candidate".into(),
        candidate.map_or(Value::Null, Value::from),
    );
    m.insert("tokens_in".into(), Value::from(session.tokens_in));
    m.insert("tokens_out".into(), Value::from(session.tokens_out));
    let notes = notes.iter().map(|n| Value::from(n.as_str())).collect();
    m.insert("notes".into(), Value::Array(notes));
    Value::Object(m)
}

/// Run `f` on the store at `state`, waiting up to [`LOCK_WAIT`] while
/// another process holds it. The lock is held only for `f`.
///
/// # Errors
///
/// When the store stays locked, cannot be opened, or `f` fails.
pub fn with_store<T>(
    state: &Path,
    f: impl FnOnce(&mut Store) -> Result<T, String>,
) -> Result<T, String> {
    with_store_waiting(state, LOCK_WAIT, f)
}

/// [`with_store`], waiting up to `wait` for the lock.
fn with_store_waiting<T>(
    state: &Path,
    wait: Duration,
    f: impl FnOnce(&mut Store) -> Result<T, String>,
) -> Result<T, String> {
    let start = std::time::Instant::now();
    loop {
        match Store::open(state) {
            Ok(mut store) => return f(&mut store),
            Err(StoreError::Locked(_)) if start.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// `sessions` with `session` in place of its own row, or added.
pub fn replace(mut sessions: Vec<Session>, session: &Session) -> Vec<Session> {
    match sessions
        .iter_mut()
        .find(|s| s.claim == session.claim && s.n == session.n)
    {
        Some(slot) => *slot = session.clone(),
        None => sessions.push(session.clone()),
    }
    sessions
}

/// Run `o`; Linux only.
///
/// # Errors
///
/// A message when the session could not be admitted or started at all.
#[cfg(target_os = "linux")]
pub fn run(o: &Options) -> Result<String, String> {
    live::run(o)
}

/// Run `o`; Linux only.
///
/// # Errors
///
/// Always: builders need Linux (cgroups, `pidfd_getfd`, the mux).
#[cfg(not(target_os = "linux"))]
pub fn run(_: &Options) -> Result<String, String> {
    Err("builder run needs Linux".into())
}

#[cfg(test)]
mod tests;

#[cfg(all(test, target_os = "linux"))]
mod e2e;

#[cfg(all(test, target_os = "linux"))]
mod cli_gateway;
