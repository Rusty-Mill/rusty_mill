//! The real ports of `orch_bbp::builder` (#1318 S5): the worktree, `bbp
//! cgroup-open` and `jail.json`; `bbp slot-hold --slots` and `pidfd_getfd`
//! on its slot; the mux `own` connection; the ACP turn on orch's end of the
//! socketpair; the cgroup's own files for the end path; and the
//! `claude-builder` BBP seat for the D188 post.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use orch_bbp::acp::{Client, Turn, TurnError};
use orch_bbp::bounded::output_within;
use orch_bbp::builder::{self as seq, Outcome, Ports, Ran, Refused, Step};
use orch_bbp::mux::{self, Ctl, Launch, Line, MuxError, Own};
use orch_jail::spec::{FileLimits, FileNet, FileToken, JailFile, JailSpec};
use orch_lens::builder::{self as lens_builder, End, Session};
use orch_lens::card::Card;
use orch_lens::config::ProviderKind;
use orch_lens::meter::{Ceilings, Meter};
use orch_lens::LensConfig;
use platform::process::{Child, Command, EnvSpec, Signal, Stdio};
use platform_linux::{LinuxChild, LinuxFile, LinuxSpawner};
use rusty_bbp::{ArtId, MsgId};
use rusty_json::{Map, Value};
use rusty_worktree::Repo;

use super::token::{self, Seat as TokenSeat, Signer, TokenFile};
use super::witness;
use super::workspace;
use super::workspace_gc;
use super::{
    builder_prompt, check_rerun, dep_texts, fence, read_sessions, replace, row, with_store,
    Options, AGENT, PROGRAM, SUBMIT,
};
use crate::lens::bbp::{run_id, Child as BbpChild, Session as Seat};
use crate::lens::run::board;
use crate::lens::seal;
use orch_bbp::workspace::gc::{Phase as GcPhase, Reservation};
use orch_bbp::workspace::{SessionPaths, Workspace};

/// How long one step before the turn (`cgroup-open`, git) may take.
/// How long the steps before the block opens may take (the launch fence's
/// `launch_by`, #1635); the reconciler aborts a row left admitted past it.
const LAUNCH_WALL_MS: u64 = 10 * 60 * 1000;
/// How long opening the block may take once authorized (`open_by`).
const OPEN_WALL_MS: u64 = 2 * 60 * 1000;
const STEP_WAIT: Duration = Duration::from_secs(120);
/// How long orch's own kill waits for the cgroup to empty.
const KILL_WAIT: Duration = Duration::from_secs(10);
/// How long the holder gets to exit once its stdin is closed and the
/// cgroup is empty.
const HOLDER_WAIT: Duration = Duration::from_secs(10);
/// How long a broken turn waits for `own` to say whether the mux went
/// away: its 25 s of reconnect tries, and a margin.
const VERDICT_WAIT: Duration = Duration::from_secs(30);
/// How often the turn's wait looks at the mux and the clock.
const TICK: Duration = Duration::from_millis(500);
/// How long the dismiss waits for the mux to see the builder exit.
const EXIT_WAIT: Duration = Duration::from_secs(5);
/// System read roots, kept when they exist.
const SYSTEM: [&str; 5] = ["/usr", "/bin", "/lib", "/lib64", "/etc"];
/// The builder's memory cap, its cgroup's `memory.max` (D274).
const MEMORY_MAX: u64 = 16 << 30;
/// lel-jail's RLIMIT_AS: only a backstop (D274). V8 reserves far more
/// address space than it uses, so a tight one breaks the CLI's wasm.
const ADDRESS_SPACE: u64 = 1 << 40;

/// Admit one session for `o.claim` and run it to its end.
pub fn run(o: &Options) -> Result<String, String> {
    let text = std::fs::read_to_string(&o.config)
        .map_err(|e| format!("cannot read {}: {e}", o.config.display()))?;
    let config = LensConfig::parse(&text).map_err(|e| format!("{}: {e}", o.config.display()))?;
    // Before admission, so a bad key, policy or model admits nothing.
    let signer = Signer::load(&o.token.key, &o.token.kid, &o.token.policy)?;
    let model = builder_model(&config)?;
    let base = Repo::open(&o.repo)?;
    let base = rev_parse(base.root(), &o.base)?;
    let board = board(&o.dir, &o.task)?;
    if o.rerun {
        // Read-only and before any BBP read or store write: a refusal here
        // changes nothing (design §2 step 3). The locked recheck follows.
        check_rerun(&read_sessions(&o.state, &board)?, o.claim)?;
    }
    let child = BbpChild::spawn(&o.bbp, &o.dir, &o.task, AGENT)?;
    let mut seat = Seat::new(AGENT, child, &run_id()?).follow_every_domain();
    seat.refresh(&config)?;
    let cards = seat.cards(&config);
    let card = cards
        .iter()
        .find(|c| c.id == o.claim)
        .cloned()
        .ok_or_else(|| {
            format!(
                "claim {} is not on the board in the config's domains",
                o.claim
            )
        })?;
    if seal::gated(&config, &card.domains) {
        // The recompute's scratch lives under the state dir, which a fresh
        // `--state` has not created yet (#2049 review).
        std::fs::create_dir_all(&o.state).map_err(|e| format!("{}: {e}", o.state.display()))?;
        let brief = seat.brief()?;
        seal::admission(&seal_options(o), &config, &base, &brief)?;
    }
    let limits = config.builders;
    token_outlives(Duration::from_secs(limits.wall_secs))?;
    let now = now_ms()?;
    let session = with_store(&o.state, |store| {
        let sessions = store
            .load_builder_sessions(&board)
            .map_err(|e| e.to_string())?;
        if o.rerun {
            check_rerun(&sessions, card.id)?;
        }
        let admitted =
            lens_builder::admit(&limits, &card, &sessions, now).map_err(|e| e.to_string())?;
        if let Some(experiment) = &o.call_meter_experiment {
            charge_builder_turn(store, config.ceilings, experiment, &o.task)?;
        }
        // The launch record goes first: a row with none is never fenced, and
        // a record with no row is harmless (the next admission replaces it).
        fence::record(store, &board, &admitted, now, LAUNCH_WALL_MS)?;
        store
            .save_builder_sessions(&board, &replace(sessions, &admitted))
            .map_err(|e| e.to_string())?;
        Ok(admitted)
    })?;
    let deps = dep_texts(&card, &cards);
    let mut ports = Live::new(o, board, base, card, seat, &session, limits.wall_secs);
    ports.deps = deps;
    ports.signer = Some(signer);
    ports.model = Some(model);
    let Outcome { session, notes } =
        seq::run(&mut ports, session, Duration::from_secs(limits.wall_secs))
            .map_err(|e| e.to_string())?;
    let removable = workspace_removable(ports.torn_down(), &notes);
    ports.witness();
    ports.finish_workspace(removable);
    Ok(format!("{}\n", row(&session, &notes).to_json_string()))
}

/// Charge one logical builder turn while holding the same store lock that
/// lens runs use. Persist before recording admission or launching anything.
/// Do not refund an uncertain launch: a crash must never restore capacity.
/// The charge covers one builder turn, not its internal provider requests.
fn charge_builder_turn(
    store: &mut orch_store::Store,
    ceilings: Ceilings,
    experiment: &str,
    task: &str,
) -> Result<(), String> {
    let snapshot = store
        .load_meter(experiment)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no shared call meter for experiment {experiment:?}"))?;
    if !snapshot.tasks.iter().any(|(name, _, _)| name == task)
        && !snapshot.reserved.iter().any(|(name, _)| name == task)
    {
        return Err(format!("no shared call meter evidence for task {task:?}"));
    }
    let mut meter = Meter::restore(ceilings, &snapshot);
    let ticket = meter.reserve(task, 0).map_err(|e| e.to_string())?;
    meter.settle(ticket, 0);
    store
        .save_meter(experiment, &meter.snapshot())
        .map_err(|e| e.to_string())
}

/// The seal's view of the builder's flags: `task` is the real task.
fn seal_options(o: &Options) -> seal::Options {
    seal::Options {
        bbp: o.bbp.clone(),
        dir: o.dir.clone(),
        task: o.task.clone(),
        config: o.config.clone(),
        repo: o.repo.clone(),
        state: o.state.clone(),
    }
}

/// Where one session's files live.
struct Paths {
    /// `<state>/builders/<claim>/<n>`: jail.json, its status file, acp.log.
    run: PathBuf,
    /// `<state>/wt/<claim>/<n>`: the only writable root.
    worktree: PathBuf,
    cgroup: PathBuf,
    /// The worktree's own git dir under the repository's, read before the
    /// agent runs; `.git` in the worktree is the agent's to rewrite.
    git_dir: Option<PathBuf>,
}

/// The ports, and what each step leaves for the next.
struct Live<'a> {
    o: &'a Options,
    board: String,
    base: String,
    card: Card,
    seat: Seat<BbpChild>,
    session: Session,
    paths: Paths,
    holder: Option<Holder>,
    own: Option<Own>,
    blocks: Vec<String>,
    acp: Option<UnixStream>,
    wall_secs: u64,
    /// The launch generation this run holds (#1635); the reconciler's abort
    /// moves the stored one on, which stops this run's next step.
    generation: u64,
    /// The builder block's program exited during the turn.
    exited: bool,
    /// Signs the session's gateway token; set by [`run`] before the launch.
    signer: Option<Signer>,
    /// The CLI's model, from [`builder_model`]; set by [`run`] before the launch.
    model: Option<String>,
    /// The claim's dependencies, for the prompt; set by [`run`].
    deps: Vec<(MsgId, String)>,
    /// The token file once written; removed when the ports drop.
    token: Option<TokenFile>,
    /// The minted token's id, for the witness (#1382 slice 5).
    jti: Option<String>,
    /// The `acp-tools.jsonl` this run itself created (#1382 C2b); an existing
    /// file from an earlier run is never this run's capture, so it is never set.
    capture: Option<PathBuf>,
    /// The staged candidate diff's SHA-256 hex and length, set by `post`
    /// when it put a candidate (#1382 PR D); posted by the witness.
    diff_digest: Option<(String, usize)>,
    /// The session's Claude config dir once made; removed when the ports
    /// drop, after the end path (D251).
    config: Option<SessionDir>,
    /// The session's temp dir once made, `TMPDIR` in the jail; removed like
    /// `config` (D351).
    tmp: Option<SessionDir>,
    /// The session's build cache dir, when it has a workspace (#1380 S4).
    cache: Option<PathBuf>,
    /// The session's workspace and paths, once reserved (#1380 S5).
    reserved: Option<(Workspace, SessionPaths)>,
}

/// The cgroup holder and what orch keeps of it.
struct Holder {
    child: LinuxChild,
    /// Closing it tells the holder it may go once the cgroup is empty.
    stdin: Option<std::io::PipeWriter>,
    /// orch's copy of the slot, until `own` has it at fd 3.
    slot: Option<OwnedFd>,
}

impl<'a> Live<'a> {
    fn new(
        o: &'a Options,
        board: String,
        base: String,
        card: Card,
        seat: Seat<BbpChild>,
        session: &Session,
        wall_secs: u64,
    ) -> Self {
        let name = format!("{}/{}", session.claim.0, session.n);
        let paths = Paths {
            run: o.state.join("builders").join(&name),
            worktree: o.state.join("wt").join(&name),
            cgroup: o.cgroup_parent.join(format!(
                "builder-{}-{}-{}",
                session.claim.0, session.n, session.started
            )),
            git_dir: None,
        };
        Self {
            o,
            board,
            base,
            card,
            seat,
            session: session.clone(),
            paths,
            holder: None,
            own: None,
            blocks: Vec::new(),
            acp: None,
            wall_secs,
            generation: 1,
            exited: false,
            signer: None,
            model: None,
            deps: Vec::new(),
            token: None,
            jti: None,
            capture: None,
            diff_digest: None,
            config: None,
            tmp: None,
            cache: None,
            reserved: None,
        }
    }

    /// The session's clone and sealed git dir in the layered workspace at
    /// `dir` (#1380 S2): the base is refreshed from `--repo` first. Returns
    /// the extra read roots the clone needs: the base objects (its
    /// alternates) and the toolchain when the host has one.
    fn clone_from_workspace(&mut self, dir: &Path) -> Result<Vec<PathBuf>, String> {
        let ws = Workspace::at(dir).map_err(|e| e.to_string())?;
        let claim = self.session.claim.0.to_string();
        let sp = ws
            .session(&claim, self.session.n)
            .map_err(|e| e.to_string())?;
        let res = Reservation {
            state: GcPhase::Reserved,
            owner: workspace_gc::current_owner()?,
            commit: self.base.clone(),
            view: None,
            since_ms: now_ms()?,
        };
        workspace_gc::reserve(&ws, &sp, &res, self.o.free_floor_bytes)?;
        self.reserved = Some((ws.clone(), sp.clone()));
        workspace::ensure_commit(&ws, &self.o.repo, &self.base)?;
        workspace::clone_session(&ws, &sp, &self.base)?;
        match workspace::seed_cache(&ws, &sp)? {
            workspace::Seed::Reflinked => {}
            workspace::Seed::Cold(why) => {
                eprintln!("rusty_orch builder: cold build cache: {why}");
            }
        }
        self.cache = Some(sp.cache.clone());
        self.paths.git_dir = Some(sp.seal);
        self.paths.worktree = sp.wt;
        let toolchain = ws.toolchain();
        Ok([ws.base_objects()]
            .into_iter()
            .chain(toolchain.exists().then_some(toolchain))
            .collect())
    }

    /// Move the session's reservation on; a failure is a stderr line, since
    /// stopping the agent matters more (the same rule as the row's save).
    fn phase(&self, phase: GcPhase) {
        let Some((ws, sp)) = &self.reserved else {
            return;
        };
        if let Err(e) = workspace_gc::set_phase(ws, sp, phase) {
            eprintln!("rusty_orch builder: reservation: {e}");
        }
    }

    /// The witness and candidate are recorded: the session's dir goes, but
    /// only when `removable` (see [`workspace_removable`]); otherwise its
    /// reservation stays for GC to keep or report.
    fn finish_workspace(&mut self, removable: bool) {
        if !removable {
            if self.reserved.is_some() {
                eprintln!(
                    "rusty_orch builder: workspace kept: teardown or the final save is unconfirmed"
                );
            }
            return;
        }
        let Some((ws, sp)) = self.reserved.take() else {
            return;
        };
        if let Err(e) = workspace_gc::finish(&ws, &sp) {
            eprintln!("rusty_orch builder: workspace cleanup: {e}");
        }
    }

    /// Mint and write the session's token; the slot for `jail.json`. Logs
    /// only `jti` and `sub`.
    fn write_token(&mut self) -> Result<FileToken, String> {
        let Some(signer) = &self.signer else {
            return Err("no token signer: the launch needs one (D362)".into());
        };
        let claim = self.session.claim.0.to_string();
        let seat = token_seat(&self.o.task, &claim, self.session.n);
        let now = now_ms()? / 1000;
        let minted = token::mint_for(
            signer,
            seat,
            token::jti()?,
            now,
            Duration::from_secs(self.wall_secs),
        )?;
        let file = token::acquire(&token::path(&self.o.state, &claim, self.session.n))?;
        // Held from here, so a failed write still removes what acquire made.
        let file = self.token.insert(file);
        file.write(&minted)?;
        eprintln!(
            "rusty_orch builder: token jti={} sub={}",
            minted.jti, minted.sub
        );
        self.jti = Some(minted.jti.clone());
        Ok(token::slot(file.path()))
    }

    /// The holder is gone and the agent's cgroup is confirmed empty.
    fn torn_down(&self) -> bool {
        self.holder.is_none() && self.cgroup_empty().unwrap_or(false)
    }

    /// The witness (#1382 slice 5, D401, D402), once the session is over and
    /// saved: the token is revoked first, then the log is read and reported
    /// only if the cgroup is confirmed empty and the holder is gone. A
    /// failure is a stderr line and never changes how the session ended
    /// (D188). Nothing runs without `--call-log` or a token.
    fn witness(&mut self) {
        let torn_down = self.torn_down();
        let to = witness::Target {
            bbp: &self.o.bbp,
            dir: &self.o.dir,
            task: &self.o.task,
            claim: self.session.claim.0,
            tools: self.capture.as_deref(),
            diff: self.diff_digest.as_ref().map(|(h, n)| (h.as_str(), *n)),
        };
        let token = self.token.take();
        let notes = witness::after_session(
            self.o.call_log.as_deref(),
            self.jti.as_deref(),
            torn_down,
            move || token.map_or(Ok(()), TokenFile::finish),
            &to,
        );
        for note in notes {
            eprintln!("rusty_orch builder: {note}");
        }
    }

    fn jail_path(&self) -> PathBuf {
        self.paths.run.join("jail.json")
    }

    fn acp_log(&self) -> PathBuf {
        self.paths.run.join("acp.log")
    }

    fn launch(&self, window: &str) -> Launch {
        Launch {
            window: window.to_owned(),
            program: self.o.jail.display().to_string(),
            args: vec![self.jail_path().display().to_string()],
            cwd: Some(self.paths.worktree.display().to_string()),
            env: Some(mux::exact_env(|k| std::env::var(k).ok())),
            fds: 2,
            hold: true,
            owner_only: true,
            meta: Some([AGENT.to_owned(), "builder".to_owned(), self.card_ref()]),
            key: Some(orch_lens::launch::key(
                &self.board,
                self.session.claim,
                self.session.n,
                self.generation,
            )),
        }
    }

    /// The card the builder block carries: `<task>/<claim>/<n>`.
    fn card_ref(&self) -> String {
        format!(
            "{}/{}/{}",
            self.o.task, self.session.claim.0, self.session.n
        )
    }

    /// Wait up to [`EXIT_WAIT`] for the mux to report `builder`'s program
    /// exited, which the archive needs; the archive's refusal says why
    /// when it never comes.
    fn await_exit(&mut self, builder: &str) {
        let Some(own) = self.own.as_mut().filter(|_| !self.exited) else {
            return;
        };
        let until = Instant::now() + EXIT_WAIT;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match own.next_event(left) {
                Ok(Some(line)) if exits(&line, Some(builder)) => {
                    self.exited = true;
                    return;
                }
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return,
            }
        }
    }

    fn open_own(&mut self) -> Result<(), MuxError> {
        let (ours, theirs) =
            UnixStream::pair().map_err(|e| MuxError::Ctl(format!("socketpair: {e}")))?;
        let slot = self
            .holder
            .as_mut()
            .and_then(|h| h.slot.take())
            .ok_or_else(|| MuxError::Ctl("no slot held".into()))?;
        let ctl = Ctl {
            bin: self.o.mux_ctl.clone(),
            socket: self.o.mux_socket.clone(),
        };
        let window = ctl.window(&format!("lel-{}", self.o.task), "builders")?;
        let mut own = Own::spawn(&ctl, &[slot.as_fd(), theirs.as_fd()])?;
        // `own` holds fds 3 and 4 now; orch keeps neither copy.
        drop((slot, theirs));
        self.acp = Some(ours);
        let launched = own.launch(&self.launch(&window));
        let block = match launched {
            Ok(block) => block,
            Err(e) => {
                own.finish();
                return Err(e);
            }
        };
        self.blocks.push(block);
        let viewer = mux::viewer(&window, &self.acp_log().display().to_string());
        match own.launch(&viewer) {
            Ok(v) => self.blocks.push(v),
            Err(e) => eprintln!("rusty_orch builder: no acp.log viewer: {e}"),
        }
        self.own = Some(own);
        Ok(())
    }

    /// Start the turn on its own thread; its answer comes on the receiver.
    fn start_turn(&mut self) -> Result<Receiver<Result<Turn, TurnError>>, String> {
        let ours = self.acp.as_ref().ok_or("no ACP socket")?;
        let reader = ours.try_clone().map_err(|e| format!("acp: {e}"))?;
        let writer = ours.try_clone().map_err(|e| format!("acp: {e}"))?;
        let log = File::create(self.acp_log()).map_err(|e| format!("acp.log: {e}"))?;
        // Capture only when the witness is on (`--call-log`).
        let tools_path = self
            .o
            .call_log
            .is_some()
            .then(|| self.paths.run.join("acp-tools.jsonl"));
        // Created here, before the thread starts, so only a file this run made is ever compared.
        let made = tools_path.and_then(|p| open_tools(&p).map(|f| (f, p)));
        let (tools, capture) = made.unzip();
        self.capture = capture;
        let cwd = self.paths.worktree.clone();
        let intent = cwd.join(super::INTENT).is_file();
        let text = builder_prompt(&self.card, &self.deps, intent, &cwd);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut client = Client::new(BufReader::new(reader), writer, log);
            if let Some(tools) = tools {
                client = client.with_tools(Box::new(tools));
            }
            let _ = tx.send(client.turn(&cwd, &text));
        });
        Ok(rx)
    }

    /// Wait for the turn, watching the mux and the wall clock.
    fn wait_turn(&mut self, rx: &Receiver<Result<Turn, TurnError>>, deadline_ms: u64) -> Ran {
        loop {
            match rx.recv_timeout(TICK) {
                Ok(Ok(turn)) => return Ran::Turn(turn),
                Ok(Err(e)) => return self.verdict(format!("{e:?}")),
                Err(RecvTimeoutError::Disconnected) => {
                    return Ran::Failed("turn thread died".into())
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let Some(own) = self.own.as_mut() {
                match own.next_event(Duration::ZERO) {
                    Err(MuxError::Lost(e)) => return Ran::Lost(e),
                    Ok(Some(line)) => {
                        self.exited |= exits(&line, self.blocks.first().map(String::as_str));
                    }
                    _ => {}
                }
            }
            if now_ms().map_or(true, |now| now >= deadline_ms) {
                return Ran::Wall;
            }
        }
    }

    /// A turn that broke off: lost when `own` says the mux went away
    /// (it retries a dropped connection for up to 25 s before `lost`),
    /// failed when the server reports the program exited or says nothing.
    fn verdict(&mut self, error: String) -> Ran {
        if self.exited {
            return Ran::Failed(error);
        }
        let builder = self.blocks.first().cloned();
        let Some(own) = self.own.as_mut() else {
            return Ran::Failed(error);
        };
        let until = Instant::now() + VERDICT_WAIT;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match own.next_event(left) {
                Err(MuxError::Lost(e)) => return Ran::Lost(e),
                Ok(Some(line)) if exits(&line, builder.as_deref()) => break,
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => break,
            }
        }
        Ran::Failed(error)
    }

    fn cgroup_empty(&self) -> Result<bool, String> {
        let path = self.paths.cgroup.join("cgroup.events");
        let events =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        populated(&events).map(|p| !p)
    }

    fn wait_empty(&self, wait: Duration) -> Result<bool, String> {
        let until = Instant::now() + wait;
        loop {
            if self.cgroup_empty()? {
                return Ok(true);
            }
            if Instant::now() >= until {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn post(&mut self) -> Result<Option<ArtId>, String> {
        let wt = &self.paths.worktree;
        if !wt.join(SUBMIT).is_file() {
            return Ok(None);
        }
        let git_dir = self.paths.git_dir.as_deref().ok_or("no worktree git dir")?;
        let diff = candidate_diff(git_dir, wt, &self.base)?;
        if diff.trim().is_empty() {
            return Ok(None);
        }
        let op = format!("builder-{}-{}", self.session.claim.0, self.session.n);
        let id = self
            .seat
            .put_candidate(&op, &self.base, &diff, self.session.claim)?;
        // Only a stored candidate gets a digest: a refused one never existed.
        self.diff_digest = Some((witness::sha(diff.as_bytes()), diff.len()));
        Ok(Some(id))
    }
}

impl Ports for Live<'_> {
    fn now_ms(&mut self) -> u64 {
        now_ms().unwrap_or(0)
    }

    /// The fence (#1635), under the store lock with the clock read inside it.
    fn fence(&mut self, step: Step) -> Result<(), String> {
        let (id, generation) = ((self.session.claim, self.session.n), self.generation);
        with_store(&self.o.state, |store| {
            fence::step(
                store,
                &self.board,
                id,
                generation,
                step,
                OPEN_WALL_MS,
                now_ms,
            )
        })
    }

    /// A compare-and-set (#1635); see [`fence::save`].
    fn save(&mut self, session: &Session) -> Result<(), String> {
        self.session = session.clone();
        let (generation, block) = (self.generation, self.blocks.first().cloned());
        with_store(&self.o.state, |store| {
            fence::save(store, &self.board, session, generation, block)
        })
    }

    fn prepare(&mut self, _: &Session) -> Result<(), String> {
        let p = &self.paths;
        std::fs::create_dir_all(&p.run).map_err(|e| format!("{}: {e}", p.run.display()))?;
        refuse_gitlinks(&git(&self.o.repo, &["ls-tree", "-r", "-z", &self.base])?)?;
        let mut extra = self.o.read.clone();
        if let Some(dir) = &self.o.workspace {
            extra.extend(self.clone_from_workspace(dir)?);
        } else {
            if let Some(parent) = p.worktree.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            let repo = Repo::open(&self.o.repo)?;
            let worktree = repo.add_detached(&p.worktree, &self.base)?;
            // Read now, before the agent can rewrite `.git` in its worktree.
            self.paths.git_dir = Some(admin_dir(&repo, &worktree)?);
            self.paths.worktree = worktree;
        }
        bbp(
            &self.o.bbp,
            &["cgroup-open", "--task", &self.o.task, "--cgroup"],
            &self.o.dir,
            &self.paths.cgroup,
        )?;
        // Before the holder and the launch: no cap, no agent (D274).
        cap_memory(&self.o.cgroup_parent, &self.paths.cgroup, MEMORY_MAX)?;
        let status = self.paths.run.join("status");
        File::create(&status).map_err(|e| format!("{}: {e}", status.display()))?;
        let config = self.config.insert(claude_config(&self.paths.run)?);
        let config = config.path().to_owned();
        let model = self
            .model
            .clone()
            .ok_or("no builder model: the launch needs one (D388)")?;
        write_settings(&config, &model)?;
        let tmp = self.tmp.insert(session_tmp(&self.paths.run)?);
        let tmp = tmp.path().to_owned();
        let token = self.write_token()?;
        let file = jail_file(&JailInputs {
            cgroup: &self.paths.cgroup,
            status: &status,
            worktree: &self.paths.worktree,
            config: &config,
            tmp: &tmp,
            extra: &extra,
            cache: self.cache.as_deref(),
            // CPU seconds: the wall clock across a few cores' worth of build.
            cpu_secs: self.wall_secs.saturating_mul(4).max(1),
            env: mux::exact_env(|k| std::env::var(k).ok())
                .into_iter()
                .collect(),
            token,
            gateway: self.o.gateway,
            model,
        });
        // Also refuses a token file under any root, `--read` ones included.
        JailSpec::validate(file.clone())?;
        let json = rusty_serde::json::to_string(&file).map_err(|e| e.to_string())?;
        std::fs::write(self.jail_path(), json).map_err(|e| format!("jail.json: {e}"))
    }

    fn hold(&mut self, deadline_ms: u64) -> Result<(), String> {
        let (child_in, stdin) = std::io::pipe().map_err(|e| format!("holder: {e}"))?;
        let (from_child, child_out) = std::io::pipe().map_err(|e| format!("holder: {e}"))?;
        let stdio = |fd: OwnedFd| Stdio::File(Box::new(LinuxFile::from(fd)));
        let mut cmd = Command::new(self.o.bbp.as_os_str(), ".").args([
            "slot-hold".into(),
            "--cgroup".into(),
            self.paths.cgroup.clone().into_os_string(),
            "--slots".into(),
            self.o.slots.clone().into_os_string(),
            "--deadline-ms".into(),
            deadline_ms.to_string().into(),
        ]);
        cmd.cwd = ".".into();
        cmd.env = EnvSpec::Inherit;
        cmd.stdin = stdio(OwnedFd::from(child_in));
        cmd.stdout = stdio(OwnedFd::from(child_out));
        let child = LinuxSpawner
            .spawn_passing(&cmd, &[])
            .map_err(|e| format!("holder: {e}"))?;
        drop(cmd);
        let slot = first_line(from_child, HOLDER_WAIT)
            .and_then(|first| slot_fd(&first))
            .and_then(|fd| child.dup_fd(fd).map_err(|e| format!("pidfd_getfd: {e}")));
        match slot {
            Ok(slot) => {
                self.holder = Some(Holder {
                    child,
                    stdin: Some(stdin),
                    slot: Some(slot),
                });
                Ok(())
            }
            Err(e) => {
                drop(stdin);
                let _ = child.kill_single(Signal::Kill);
                let _ = Box::new(child).wait();
                Err(format!("no slot for fd 3: {e}"))
            }
        }
    }

    fn open(&mut self) -> Result<(), Refused> {
        self.open_own().map_err(|e| match e {
            MuxError::Lost(e) => Refused::Lost(e),
            other => Refused::Failed(other.to_string()),
        })?;
        self.phase(GcPhase::Running);
        Ok(())
    }

    fn turn(&mut self, deadline_ms: u64) -> Ran {
        let rx = match self.start_turn() {
            Ok(rx) => rx,
            Err(e) => return Ran::Failed(e),
        };
        let ran = self.wait_turn(&rx, deadline_ms);
        if let Some(acp) = &self.acp {
            // Ends a turn still reading, so its thread returns.
            let _ = acp.shutdown(std::net::Shutdown::Both);
        }
        ran
    }

    fn term(&mut self) -> Result<(), Refused> {
        let (Some(own), Some(block)) = (self.own.as_mut(), self.blocks.first()) else {
            return Ok(());
        };
        own.signal(block, "term").map_err(|e| match e {
            MuxError::Lost(e) => Refused::Lost(e),
            other => Refused::Failed(other.to_string()),
        })
    }

    fn empty_within(&mut self, grace: Duration) -> Result<bool, String> {
        self.wait_empty(grace)
    }

    fn kill(&mut self) -> Result<(), String> {
        let path = self.paths.cgroup.join("cgroup.kill");
        std::fs::write(&path, "1").map_err(|e| format!("{}: {e}", path.display()))?;
        match self.wait_empty(KILL_WAIT)? {
            true => Ok(()),
            false => Err(format!(
                "cgroup still populated {KILL_WAIT:?} after the kill"
            )),
        }
    }

    fn let_go(&mut self) -> Result<(), String> {
        self.holder.take().map_or(Ok(()), let_go)
    }

    /// Archives the builder block once the mux has seen its program exit,
    /// then closes the viewer (card #1570, LEL D357).
    fn archive(&mut self, end: &End) -> Result<(), String> {
        let Some(builder) = self.blocks.first().cloned() else {
            return Err("no builder block".into());
        };
        self.await_exit(&builder);
        let card = self.card_ref();
        let Some(own) = self.own.as_mut() else {
            return Err("no owner connection".into());
        };
        let (label, why) = dismissal(end);
        own.archive(&builder, &card, label, &why)
            .map_err(|e| e.to_string())?;
        for viewer in self.blocks.drain(..).skip(1) {
            if let Err(e) = own.close(&viewer) {
                eprintln!("rusty_orch builder: close viewer {viewer}: {e}");
            }
        }
        Ok(())
    }

    fn release(&mut self) -> Result<(), String> {
        let Some(mut own) = self.own.take() else {
            return Ok(());
        };
        let errors: Vec<String> = self
            .blocks
            .drain(..)
            .filter_map(|b| own.release(&b).err().map(|e| format!("release {b}: {e}")))
            .collect();
        own.finish();
        match errors.is_empty() {
            true => Ok(()),
            false => Err(errors.join("; ")),
        }
    }

    fn submit(&mut self) -> Result<Option<ArtId>, String> {
        self.phase(GcPhase::Finalizing);
        self.post()
    }
}

/// A session's workspace may go only when its agent is confirmed gone and its
/// terminal row was saved: otherwise it holds in-use files, or the only
/// record that the diff was taken (design §6.1).
fn workspace_removable(torn_down: bool, notes: &[String]) -> bool {
    torn_down && !notes.iter().any(|n| n.starts_with("save:"))
}

/// The archive record's label and why for a session that ended `end`
/// (LEL D357): the end state, and the candidate when
/// one was stored.
fn dismissal(end: &End) -> (&'static str, String) {
    match end {
        End::Stored(candidate) => ("stored", format!("orch builder: candidate {}", candidate.0)),
        End::Failed => ("failed", "orch builder: no candidate".into()),
        End::Aborted => ("aborted", "orch builder: aborted".into()),
    }
}

/// Close the holder's stdin and wait for it to go: it leaves once the
/// cgroup is empty.
fn let_go(mut holder: Holder) -> Result<(), String> {
    holder.stdin.take();
    let until = Instant::now() + HOLDER_WAIT;
    while Instant::now() < until {
        if matches!(holder.child.try_wait(), Ok(Some(_))) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!(
        "holder still running {HOLDER_WAIT:?} after its stdin closed; its deadline ends it"
    ))
}

/// The first line `from` writes, within `wait`: a holder that neither
/// prints its slot nor exits (one too old to know `--slots`) must not hang
/// the launch.
fn first_line(from: std::io::PipeReader, wait: Duration) -> Result<String, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut first = String::new();
        let read = BufReader::new(from).read_line(&mut first);
        let _ = tx.send(read.map(|_| first).map_err(|e| e.to_string()));
    });
    rx.recv_timeout(wait)
        .map_err(|_| format!("the holder printed no slot within {wait:?}"))?
}

/// What a session's `jail.json` is made from.
pub struct JailInputs<'a> {
    pub cgroup: &'a Path,
    pub status: &'a Path,
    pub worktree: &'a Path,
    /// The session's own Claude config dir, from [`claude_config`].
    pub config: &'a Path,
    /// The session's own temp dir, from [`session_tmp`] (D351).
    pub tmp: &'a Path,
    pub extra: &'a [PathBuf],
    /// The session's cache dir, a write root holding its reflink-seeded
    /// `target/` as `CARGO_TARGET_DIR` (#1380 S4); `None` without a workspace.
    pub cache: Option<&'a Path>,
    pub cpu_secs: u64,
    pub env: BTreeMap<String, String>,
    /// The token slot (#1382, D232).
    pub token: FileToken,
    /// The gateway the CLI reaches its model through (#1412 S4, D362).
    pub gateway: SocketAddr,
    /// The model the CLI asks for, in [`MODEL_VAR`] ([`builder_model`]).
    pub model: String,
}

/// The builder's `jail.json` (D107, D187, D189, D362): the worktree, the
/// session's Claude config dir (`CLAUDE_CONFIG_DIR`, D251) and its temp dir
/// (`TMPDIR`, D351) are the only write roots; the system roots that exist and `extra` are read roots. No
/// `~/.claude` root and no login (D362 item 6 ends D166): the CLI's only
/// network is the jail's loopback port to it (`net`, D321, D322),
/// its base URL points there and the token slot carries orch's token in
/// [`token::VAR`], which the gateway swaps for the host login (D232, D362
/// item 7); `sh` puts ACP on the agent's stdio
/// and closes fd 4 so the agent's tools can't reach it. Its RLIMIT_AS is only
/// a backstop: the memory cap is the cgroup's `memory.max` (D274,
/// [`cap_memory`]).
pub fn jail_file(i: &JailInputs<'_>) -> JailFile {
    let mut read: Vec<String> = SYSTEM
        .iter()
        .filter(|p| Path::new(p).exists())
        .map(|p| (*p).to_owned())
        .collect();
    read.extend(i.extra.iter().map(|p| p.display().to_string()));
    let worktree = i.worktree.display().to_string();
    let config = i.config.display().to_string();
    let tmp = i.tmp.display().to_string();
    let mut env = i.env.clone();
    let mut write = vec![worktree.clone(), config.clone(), tmp.clone()];
    if let Some(cache) = i.cache {
        write.push(cache.display().to_string());
        env.insert(
            TARGET_VAR.to_owned(),
            cache.join("target").display().to_string(),
        );
    }
    env.insert(CONFIG_VAR.to_owned(), config.clone());
    env.insert(TMP_VAR.to_owned(), tmp.clone());
    env.insert(ZSH_TMP_VAR.to_owned(), format!("{tmp}/zsh"));
    env.insert(
        BASE_URL_VAR.to_owned(),
        format!("http://127.0.0.1:{GATEWAY_PORT}"),
    );
    env.insert(MODEL_VAR.to_owned(), i.model.clone());
    JailFile {
        cgroup: i.cgroup.display().to_string(),
        status: i.status.display().to_string(),
        cwd: worktree.clone(),
        read,
        write,
        limits: FileLimits {
            cpu_secs: i.cpu_secs,
            memory_bytes: ADDRESS_SPACE,
            file_bytes: 4 << 30,
            open_files: 4096,
            processes: 512,
        },
        env,
        token: Some(i.token.clone()),
        net: Some(FileNet {
            gateway: i.gateway.to_string(),
            listen: GATEWAY_PORT,
        }),
        program: "/bin/sh".into(),
        args: vec!["-c".into(), format!("exec {PROGRAM} <&4 >&4 4>&-")],
    }
}

/// Where the Claude CLI keeps its state, read by it from the environment.
const CONFIG_VAR: &str = "CLAUDE_CONFIG_DIR";
/// Where the agent and its tools put temporary files: the jail has no `/tmp`.
const TMP_VAR: &str = "TMPDIR";
/// zsh ignores `TMPDIR` and puts each heredoc in `$TMPPREFIX*`, `/tmp/zsh` by
/// default. With no `/tmp` the heredoc fails after its `> file` made the
/// file, which is left empty (the 2026-12-07 `toy-1412f` run).
const ZSH_TMP_VAR: &str = "TMPPREFIX";
/// Where cargo puts a build: the session's own cache dir (#1380 S4).
const TARGET_VAR: &str = "CARGO_TARGET_DIR";
/// Where the CLI sends its model requests.
const BASE_URL_VAR: &str = "ANTHROPIC_BASE_URL";
/// The model the CLI asks for. Without a login it has no account default,
/// and its built-in one is not served (the 2026-12-07 gateway run).
pub const MODEL_VAR: &str = "ANTHROPIC_MODEL";

/// The builder's model (D388): the `model` of the
/// config's one `claude-cli` provider, the same value its lenses use.
///
/// # Errors
///
/// When the config has no `claude-cli` provider, more than one, or one
/// without a non-empty `model`.
pub fn builder_model(config: &LensConfig) -> Result<String, String> {
    let mut cli = config
        .providers
        .iter()
        .filter(|(_, p)| p.kind == ProviderKind::ClaudeCli);
    let Some((id, provider)) = cli.next() else {
        return Err(
            "the config has no claude-cli provider to take the builder's model from".into(),
        );
    };
    if let Some((other, _)) = cli.next() {
        return Err(format!(
            "the config has more than one claude-cli provider ({id}, {other}): the builder's model is ambiguous"
        ));
    }
    provider
        .settings
        .get("model")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("claude-cli provider {id} has no `model` for the builder"))
}
/// The jail's loopback port that leads to the gateway: the gateway's own
/// port, so the URL reads the same inside and out (D322 item 1).
pub const GATEWAY_PORT: u16 = 18412;

/// The CLI's settings file in the session's config dir.
pub const SETTINGS: &str = "settings.json";

/// Write `{"model": model}` as the session's [`SETTINGS`]. `claude-code-acp`
/// picks the session's model from its settings, not from [`MODEL_VAR`]: with
/// only the variable it chose its own first model, which 404'd through the
/// gateway (toy-1412c, 2026-12-07).
///
/// # Errors
///
/// When the file can't be written.
pub fn write_settings(config: &Path, model: &str) -> Result<(), String> {
    let mut m = Map::new();
    m.insert("model".into(), Value::from(model));
    let path = config.join(SETTINGS);
    std::fs::write(&path, Value::Object(m).to_json_string())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The session's writable Claude config dir, `<run>/claude` (D251): empty,
/// for the CLI's debug log and session state. It holds no login: the CLI
/// reaches its model through the gateway with orch's token (D362 item 6).
///
/// The dir lives only as long as the guard: dropping it removes the dir and
/// whatever the CLI left there, so no session state outlives the session in
/// its retained run dir.
pub fn claude_config(run: &Path) -> Result<SessionDir, String> {
    session_dir(run.join("claude"))
}

/// The session's temp dir, `<run>/tmp` (D351): `TMPDIR` for the CLI, its
/// shell commands and test runs, removed with the session like
/// [`claude_config`].
pub fn session_tmp(run: &Path) -> Result<SessionDir, String> {
    session_dir(run.join("tmp"))
}

/// The ACP tool-call sidecar: new, 0600, never through a symlink. An
/// existing file or any error means no capture, never a failed turn.
fn open_tools(path: &Path) -> Option<File> {
    use std::os::unix::fs::OpenOptionsExt;

    let opened = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(rusty_libc::fd::O_NOFOLLOW | rusty_libc::fd::O_CLOEXEC)
        .open(path);
    match opened {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("rusty_orch builder: no acp-tools.jsonl: {e}");
            None
        }
    }
}

/// Creates `dir`, private and new, and guards it.
fn session_dir(dir: PathBuf) -> Result<SessionDir, String> {
    use std::os::unix::fs::DirBuilderExt;

    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(SessionDir { dir })
}

/// A dir owned by one session alone: [`claude_config`] or [`session_tmp`]
/// created it exclusively, and dropping the guard removes it on every end,
/// stored, failed or aborted. Only an orch that dies without
/// unwinding leaves one behind; a later session never reuses it.
#[derive(Debug)]
pub struct SessionDir {
    dir: PathBuf,
}

impl SessionDir {
    /// The dir's path, for the jail's write roots and its variable.
    pub fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for SessionDir {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.dir) {
            eprintln!(
                "rusty_orch builder: session dir {} not removed: {e}",
                self.dir.display()
            );
        }
    }
}

/// The session's place in its token: the BBP task is its project as well
/// as its task (D232 item 3), so `sub` is `<task>/<claim>/<lens>/<n>`. The
/// orch-store board key is a path and never goes in a token.
pub fn token_seat<'a>(task: &'a str, claim: &'a str, n: u32) -> TokenSeat<'a> {
    TokenSeat {
        project: task,
        task,
        claim,
        n,
    }
}

/// Refuses a session budget the token can't cover: orch mints one token per
/// session and never refreshes it, and a token lives at most
/// [`orch_token::MAX_LIFETIME`] (726-sandbox-design §2), so a longer budget
/// would see the gateway refuse it mid-run.
pub fn token_outlives(wall: Duration) -> Result<(), String> {
    match wall.saturating_add(orch_token::GRACE) <= orch_token::MAX_LIFETIME {
        true => Ok(()),
        false => Err(format!(
            "builders.wall_secs {} plus the token's grace is past its {}s lifetime cap",
            wall.as_secs(),
            orch_token::MAX_LIFETIME.as_secs()
        )),
    }
}

/// Cap `cgroup`'s real memory at `bytes` (D274): enable the memory
/// controller for `parent`'s children, write `cgroup`'s `memory.max` and
/// read it back. Never creates either file, so a missing controller fails
/// here, before anything runs.
pub fn cap_memory(parent: &Path, cgroup: &Path, bytes: u64) -> Result<(), String> {
    let control = parent.join("cgroup.subtree_control");
    write_existing(&control, "+memory")
        .map_err(|e| format!("{e} (is the memory controller delegated to this user?)"))?;
    let max = cgroup.join("memory.max");
    write_existing(&max, &bytes.to_string())?;
    let read = std::fs::read_to_string(&max).map_err(|e| format!("{}: {e}", max.display()))?;
    match read.trim() == bytes.to_string() {
        true => Ok(()),
        false => Err(format!(
            "{}: reads {:?}, not {bytes}",
            max.display(),
            read.trim()
        )),
    }
}

/// Write `text` to a file that must already exist, as cgroup files do.
fn write_existing(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The descriptor number `slot-hold --slots` printed as its first line.
pub fn slot_fd(line: &str) -> Result<i32, String> {
    line.trim()
        .parse()
        .ok()
        .filter(|fd: &i32| *fd >= 0)
        .ok_or_else(|| {
            format!(
                "the holder printed {:?}, not a descriptor (every slot held?)",
                line.trim()
            )
        })
}

/// `populated` from a `cgroup.events` file.
pub fn populated(events: &str) -> Result<bool, String> {
    events
        .lines()
        .find_map(|l| l.strip_prefix("populated "))
        .and_then(|v| match v.trim() {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        })
        .ok_or_else(|| format!("cgroup.events has no populated line: {events:?}"))
}

pub(super) fn now_ms() -> Result<u64, String> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub(super) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = StdCommand::new("git");
    cmd.arg("-C").arg(dir).args(args);
    git_out(cmd, args)
}

/// True for `block`'s `program-exited`: the mux is up, so a broken turn
/// is the agent's failure, not a lost mux. The viewer's exit doesn't count.
fn exits(line: &Line, block: Option<&str>) -> bool {
    let Line::Event { kind, body } = line else {
        return false;
    };
    kind == "program-exited"
        && block.is_some()
        && body.get("block").and_then(rusty_json::Value::as_str) == block
}

/// The most entries [`nested_repo`] looks at before it gives up.
const WALK_ENTRIES: usize = 1_000_000;

/// The first nested `.git` (file or directory) below `root`, its own
/// `.git` aside. `git add` steps into a nested repository and reads its
/// config (a `filter.*.clean` there runs as orch), so any one refuses
/// the diff. Symlinks are not followed; a symlink at a submodule path is
/// [`refuse_gitlinks`]'s. Bounded by [`WALK_ENTRIES`] and [`STEP_WAIT`].
fn nested_repo(root: &Path) -> Result<Option<PathBuf>, String> {
    let until = Instant::now() + STEP_WAIT;
    let mut seen = 0usize;
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            seen += 1;
            if seen > WALK_ENTRIES || Instant::now() >= until {
                return Err(format!(
                    "worktree walk passed {WALK_ENTRIES} entries or {STEP_WAIT:?}: no diff taken"
                ));
            }
            let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
            let path = entry.path();
            if entry.file_name() == ".git" {
                if dir != root {
                    return Ok(Some(path));
                }
                continue;
            }
            let kind = entry
                .file_type()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if kind.is_dir() {
                dirs.push(path);
            }
        }
    }
    Ok(None)
}

/// The first gitlink (mode 160000) in an `ls-tree -r -z` listing refuses
/// the base. At a submodule path git reads whatever repository it finds
/// (a nested one runs its filters as orch), and a symlink there can point
/// anywhere, so builders take no base with submodules.
fn refuse_gitlinks(listing: &str) -> Result<(), String> {
    match tree_gitlink(listing) {
        Some(path) => Err(format!(
            "the base has a submodule at {path}: builders take no base with submodules"
        )),
        None => Ok(()),
    }
}

/// The path of the first mode-160000 entry in an `ls-tree -r -z` listing,
/// where each entry is `<mode> <type> <oid>\t<path>`.
fn tree_gitlink(listing: &str) -> Option<&str> {
    listing
        .split('\0')
        .filter_map(|entry| entry.split_once('\t'))
        .find(|(head, _)| head.starts_with("160000 "))
        .map(|(_, path)| path)
}

/// The path of the first entry with mode 160000 on either side in a
/// `diff --raw -z --no-renames` listing, where each `:<old> <new> …`
/// header is followed by its one path, so a path can't pass for a header.
fn staged_gitlink(raw: &str) -> Option<&str> {
    let mut fields = raw.split('\0');
    while let (Some(head), Some(path)) = (fields.next(), fields.next()) {
        // A field that isn't a header means the listing isn't what was
        // asked for: refuse rather than guess.
        let Some(modes) = head.strip_prefix(':') else {
            return Some(head);
        };
        if modes.split(' ').take(2).any(|m| m == "160000") {
            return Some(path);
        }
    }
    None
}

/// git on `work_tree` through orch's own record of its git dir, with
/// hooks, fsmonitor and external diff and textconv drivers off: nothing
/// the agent wrote in the worktree (a new `.git`, attributes) can make
/// orch run a command outside the jail.
fn sealed_git(git_dir: &Path, work_tree: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = StdCommand::new("git");
    // Inherited `GIT_*` goes first, so the sealed values below stay.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(name);
        }
    }
    cmd.arg("--git-dir")
        .arg(git_dir)
        .arg("--work-tree")
        .arg(work_tree)
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(["-c", "core.untrackedCache=false", "-c", "diff.external="])
        .current_dir(work_tree)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        // Nor the operator's global config: a `filter.lfs` there would let
        // the agent's `.gitattributes` start `git-lfs` as orch.
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    cmd.args(args);
    git_out(cmd, args)
}

/// The worktree's diff against `base`, refused for a base with a
/// submodule (see [`refuse_gitlinks`]; prepare checked it too) and while
/// any nested repository is present (see [`nested_repo`]).
fn candidate_diff(git_dir: &Path, work_tree: &Path, base: &str) -> Result<String, String> {
    refuse_gitlinks(&sealed_git(
        git_dir,
        work_tree,
        &["ls-tree", "-r", "-z", base],
    )?)?;
    if let Some(nested) = nested_repo(work_tree)? {
        return Err(format!(
            "nested repository at {}: no diff taken",
            nested.display()
        ));
    }
    staged_diff(git_dir, work_tree, base)
}

/// The candidate's diff: everything in `work_tree` but `.lel/`, staged,
/// against `base`.
fn staged_diff(git_dir: &Path, work_tree: &Path, base: &str) -> Result<String, String> {
    sealed_git(
        git_dir,
        work_tree,
        &["add", "-A", "--", ".", ":(exclude).lel"],
    )?;
    // Backstop: nothing staged may be a gitlink either.
    let staged = sealed_git(
        git_dir,
        work_tree,
        &["diff", "--cached", "--raw", "-z", "--no-renames", base],
    )?;
    if let Some(path) = staged_gitlink(&staged) {
        return Err(format!("a submodule was staged at {path}: no diff taken"));
    }
    sealed_git(
        git_dir,
        work_tree,
        &[
            "diff",
            "--cached",
            "--binary",
            "--no-ext-diff",
            "--no-textconv",
            base,
        ],
    )
}

/// The git dir `git worktree add` made for `worktree`: the one its `.git`
/// names, which must sit under the repository's `worktrees/`.
fn admin_dir(repo: &Repo, worktree: &Path) -> Result<PathBuf, String> {
    let dotgit = std::fs::read_to_string(worktree.join(".git"))
        .map_err(|e| format!("{}/.git: {e}", worktree.display()))?;
    let named = dotgit
        .trim()
        .strip_prefix("gitdir: ")
        .ok_or_else(|| format!("{}/.git is not a worktree link", worktree.display()))?;
    let admin = Path::new(named)
        .canonicalize()
        .map_err(|e| format!("{named}: {e}"))?;
    let root = repo
        .git_dir()
        .join("worktrees")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    match admin.starts_with(&root) {
        true => Ok(admin),
        false => Err(format!(
            "{} is not under {}",
            admin.display(),
            root.display()
        )),
    }
}

pub(super) fn git_out(cmd: StdCommand, args: &[&str]) -> Result<String, String> {
    let out = output_within(cmd, STEP_WAIT).map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("git {}: {e}", args.join(" ")))
}

fn rev_parse(repo: &Path, rev: &str) -> Result<String, String> {
    Ok(git(
        repo,
        &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
    )?
    .trim()
    .to_owned())
}

/// `bbp <args> <path> --dir <dir>`, failing on a non-zero exit.
fn bbp(bin: &Path, args: &[&str], dir: &Path, path: &Path) -> Result<(), String> {
    let mut cmd = StdCommand::new(bin);
    cmd.args(args).arg(path).arg("--dir").arg(dir);
    let out = output_within(cmd, STEP_WAIT).map_err(|e| format!("{}: {e}", bin.display()))?;
    if !out.status.success() {
        return Err(format!(
            "bbp {}: {}",
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_and_lens_share_a_restart_safe_call_ceiling() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let guard = session_dir(
            std::env::temp_dir().join(format!("orch-call-meter-{}-{nanos}", std::process::id())),
        )
        .expect("private dir");
        let ceilings = Ceilings {
            experiment: 1,
            task: 1,
            task_calls: 3,
        };
        let experiment = "stage1";
        let task = "fixture";
        {
            let mut store = orch_store::Store::open(guard.path()).expect("store");
            let mut legacy = Meter::new(ceilings, 0);
            for _ in 0..ceilings.task_calls {
                let ticket = legacy.reserve(task, 0).expect("legacy lens call");
                legacy.settle(ticket, 0);
            }
            store
                .save_meter("legacy-stage", &legacy.snapshot())
                .expect("save legacy usage");
            assert!(
                charge_builder_turn(&mut store, ceilings, experiment, task).is_err(),
                "missing evidence must not create a new budget on resume"
            );
            store
                .save_meter(experiment, &legacy.snapshot())
                .expect("save a meter with no occurrence of another-task");
            assert!(
                charge_builder_turn(&mut store, ceilings, experiment, "another-task").is_err(),
                "a meter without evidence for this task must not admit it"
            );

            let mut lens = Meter::new(ceilings, 0);
            let completed = lens.reserve(task, 0).expect("first lens call");
            lens.settle(completed, 0);
            let _held = lens
                .reserve(task, 0)
                .expect("a call with an uncertain outcome");
            store
                .save_meter(experiment, &lens.snapshot())
                .expect("persist the lens reservations");
        }
        {
            let mut store = orch_store::Store::open(guard.path()).expect("reopen for builder");
            charge_builder_turn(&mut store, ceilings, experiment, task)
                .expect("builder uses the last unit");
            assert_eq!(
                charge_builder_turn(&mut store, ceilings, experiment, task),
                Err("task call ceiling reached".to_string())
            );
        }
        let store = orch_store::Store::open(guard.path()).expect("reopen for lens");
        let saved = store
            .load_meter(experiment)
            .expect("read meter")
            .expect("meter present");
        let mut lens = Meter::restore(ceilings, &saved);
        assert_eq!(lens.calls(task), 3);
        let legacy = store
            .load_meter("legacy-stage")
            .expect("read legacy meter")
            .expect("legacy meter still present");
        assert_eq!(Meter::restore(ceilings, &legacy).calls(task), 3);
        assert_eq!(
            lens.reserve(task, 0),
            Err(orch_lens::meter::Stop::TaskCalls),
            "the builder charge survives restarts and blocks the next lens call"
        );
    }

    /// The sidecar is new and 0600; an existing file or a symlink gives no
    /// capture and leaves the target alone.
    #[test]
    fn the_tools_sidecar_is_new_private_and_never_followed() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        // `session_dir` creates the dir new (it fails if it exists) and removes
        // it on drop, so the test only ever cleans up what it made.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let guard = session_dir(
            std::env::temp_dir().join(format!("orch-tools-{}-{nanos}", std::process::id())),
        )
        .expect("private dir");
        let root = guard.path().to_owned();
        let fresh = root.join("fresh.jsonl");
        assert!(open_tools(&fresh).is_some());
        let mode = std::fs::metadata(&fresh)
            .expect("meta")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(open_tools(&fresh).is_none(), "existing file refused");
        let target = root.join("target");
        std::fs::write(&target, "keep").expect("target");
        let link = root.join("link.jsonl");
        symlink(&target, &link).expect("symlink");
        assert!(open_tools(&link).is_none(), "symlink refused");
        assert_eq!(std::fs::read_to_string(&target).expect("read"), "keep");
    }

    /// The record says how the session ended and names a stored candidate,
    /// within the mux's 256-byte, no-control-character limit.
    #[test]
    fn a_dismissal_names_the_end_and_the_candidate() {
        assert_eq!(
            dismissal(&End::Stored(ArtId(42))),
            ("stored", "orch builder: candidate 42".to_owned())
        );
        assert_eq!(dismissal(&End::Failed).0, "failed");
        for end in [End::Stored(ArtId(u64::MAX)), End::Failed, End::Aborted] {
            let (label, why) = dismissal(&end);
            assert!(
                why.len() <= 256 && !why.chars().any(char::is_control),
                "{label}"
            );
        }
    }

    fn sh(dir: &Path, script: &str) {
        let ok = StdCommand::new("sh")
            .args(["-c", script])
            .current_dir(dir)
            .status()
            .expect("sh runs")
            .success();
        assert!(ok, "{script}");
    }

    /// A repo with a submodule at `sub`, its worktree and admin dir.
    fn with_submodule(root: &Path) -> (PathBuf, String, PathBuf) {
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir_all(root).expect("temp dir");
        let c = "git -c user.name=t -c user.email=t@t -c protocol.file.allow=always";
        sh(
            root,
            &format!(
                "git init -q lib && cd lib && echo l > l && git add l && {c} commit -qm l && cd .. && \
                 git init -q repo && cd repo && echo a > a && git add a && \
                 {c} submodule -q add ../lib sub && {c} commit -qm a"
            ),
        );
        let repo = Repo::open(&root.join("repo")).expect("repo");
        let base = rev_parse(&root.join("repo"), "HEAD").expect("base");
        let wt = repo
            .add_detached(&root.join("wt"), &base)
            .expect("worktree");
        let admin = admin_dir(&repo, &wt).expect("admin dir");
        (wt, base, admin)
    }

    #[test]
    fn a_nested_repo_at_a_submodule_path_is_refused_before_git_runs() {
        let root = std::env::temp_dir().join(format!("orch-nested-{}", std::process::id()));
        let (wt, base, admin) = with_submodule(&root);
        // The agent makes `sub` a repo whose clean filter runs its script.
        let marker = root.join("ran");
        sh(
            &root,
            &format!(
                "printf '#!/bin/sh\\ntouch {m}\\ncat\\n' > hook && chmod +x hook && \
                 cd wt/sub && git init -q && git fetch -q ../../lib && git checkout -q FETCH_HEAD && \
                 git config filter.e.clean \"$PWD/../../hook\" && \
                 echo '* filter=e' > .gitattributes && git add .gitattributes && rm {m} && touch l .gitattributes",
                m = marker.display()
            ),
        );
        let err = candidate_diff(&admin, &wt, &base).expect_err("refused");
        assert!(err.contains("submodule at sub"), "{err}");
        assert!(!marker.exists(), "the nested repo's filter ran");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_symlink_at_a_submodule_path_is_refused_before_git_runs() {
        let root = std::env::temp_dir().join(format!("orch-gitlink-{}", std::process::id()));
        let (wt, base, admin) = with_submodule(&root);
        // The review's case: the agent points its own `.git` at a repo
        // whose fsmonitor runs its script and makes `sub` a symlink back to
        // the worktree. It is refused on the base's gitlink before git
        // touches the worktree, whether or not this git would run the hook.
        let marker = root.join("ran");
        sh(
            &root,
            &format!(
                "git init -q evil && printf '#!/bin/sh\\ntouch {m}\\n' > hook && chmod +x hook && \
                 git -C evil config core.fsmonitor \"$PWD/hook\" && \
                 rm wt/.git && echo \"gitdir: $PWD/evil/.git\" > wt/.git && \
                 rm -rf wt/sub && ln -s . wt/sub",
                m = marker.display()
            ),
        );
        let err = candidate_diff(&admin, &wt, &base).expect_err("refused");
        assert!(err.contains("submodule at sub"), "{err}");
        assert!(!marker.exists(), "the planted fsmonitor ran");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_staged_gitlink_shows_in_the_raw_diff() {
        let raw = ":000000 160000 0000 1111 A\x00sub\x00:100644 100644 2222 3333 M\x00a\x00";
        assert_eq!(staged_gitlink(raw), Some("sub"));
        assert_eq!(staged_gitlink(":100644 100644 2 3 M\x00a\x00"), None);
        assert_eq!(
            staged_gitlink(":160000 000000 1 0 D\x00gone\x00"),
            Some("gone")
        );
        // A path that looks like a header or an ls-tree entry is only a path.
        let odd = ":000000 100644 0 1 A\x00160000 notes.txt\x00:000000 100644 0 2 A\x00:000000 160000\x00";
        assert_eq!(staged_gitlink(odd), None);
        assert_eq!(tree_gitlink("100644 blob 0a\t160000 notes.txt\x00"), None);
    }

    #[test]
    fn a_listing_without_gitlinks_passes() {
        let listing = "100644 blob 0a\ta\x00040000 tree 1b\td\0";
        assert_eq!(refuse_gitlinks(listing), Ok(()));
        let err =
            refuse_gitlinks("100644 blob 0a\ta\x00160000 commit 2c\tx y\0").expect_err("gitlink");
        assert!(err.contains("submodule at x y"), "{err}");
    }

    #[test]
    fn a_nested_repo_elsewhere_refuses_the_diff() {
        let root = std::env::temp_dir().join(format!("orch-nested2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp dir");
        sh(
            &root,
            "git init -q repo && cd repo && echo a > a && git add a && \
             git -c user.name=t -c user.email=t@t commit -qm a",
        );
        let repo = Repo::open(&root.join("repo")).expect("repo");
        let base = rev_parse(&root.join("repo"), "HEAD").expect("base");
        let wt = repo
            .add_detached(&root.join("wt"), &base)
            .expect("worktree");
        let admin = admin_dir(&repo, &wt).expect("admin dir");
        sh(&wt, "mkdir -p d && git init -q d/inner");
        let err = candidate_diff(&admin, &wt, &base).expect_err("refused");
        assert!(err.contains("nested repository"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_worktree_s_own_git_is_not_a_nested_repo() {
        let root = std::env::temp_dir().join(format!("orch-own-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).expect("dirs");
        std::fs::write(root.join(".git"), "gitdir: x").expect("own .git");
        assert_eq!(nested_repo(&root).expect("walk"), None);
        std::fs::write(root.join("a/b/.git"), "gitdir: y").expect("nested .git");
        assert_eq!(
            nested_repo(&root).expect("walk"),
            Some(root.join("a/b/.git"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_diff_ignores_a_git_dir_the_agent_planted() {
        let root = std::env::temp_dir().join(format!("orch-sealed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp dir");
        sh(
            &root,
            "git init -q repo && cd repo && echo a > a && git add a && \
             git -c user.name=t -c user.email=t@t commit -qm a",
        );
        let repo = Repo::open(&root.join("repo")).expect("repo");
        let base = rev_parse(&root.join("repo"), "HEAD").expect("base");
        let wt = repo
            .add_detached(&root.join("wt"), &base)
            .expect("worktree");
        let admin = admin_dir(&repo, &wt).expect("admin dir");
        // The agent swaps `.git` for a repo whose fsmonitor runs its script.
        let marker = root.join("ran");
        sh(
            &root,
            &format!(
                "git init -q evil && printf '#!/bin/sh\\ntouch {m}\\n' > hook && chmod +x hook && \
                 git -C evil config core.fsmonitor \"$PWD/hook\" && \
                 rm wt/.git && echo \"gitdir: $PWD/evil/.git\" > wt/.git && echo b > wt/a",
                m = marker.display()
            ),
        );
        let diff = candidate_diff(&admin, &wt, &base).expect("diff");
        assert!(diff.contains("+b"), "{diff}");
        assert!(!marker.exists(), "the planted fsmonitor ran");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A repo with one commit and a workspace over it; returns the repo's
    /// root dir, the workspace, and the base commit.
    fn workspace_over_repo(tag: &str) -> (PathBuf, Workspace, String) {
        let root = std::env::temp_dir().join(format!("orch-s2-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp dir");
        sh(
            &root,
            "git init -q repo && cd repo && echo a > a && echo gone > gone && git add . && \
             git -c user.name=t -c user.email=t@t commit -qm a",
        );
        let base = rev_parse(&root.join("repo"), "HEAD").expect("base");
        let ws = Workspace::at(&root.join("lel/p")).expect("workspace");
        workspace::ensure_commit(&ws, &root.join("repo"), &base).expect("base mirror");
        (root, ws, base)
    }

    #[test]
    fn a_session_clone_borrows_the_base_and_the_agent_can_commit_in_it() {
        let (root, ws, base) = workspace_over_repo("clone");
        let sp = ws.session("7", 1).expect("paths");
        workspace::clone_session(&ws, &sp, &base).expect("clone");
        let alt = std::fs::read_to_string(sp.wt.join(".git/objects/info/alternates")).expect("alt");
        assert_eq!(
            alt.trim(),
            ws.base_objects().join("objects").display().to_string()
        );
        assert_eq!(std::fs::read_to_string(sp.wt.join("a")).expect("a"), "a\n");
        sh(
            &sp.wt,
            "echo b > b && git add b && git -c user.name=a -c user.email=a@a commit -qm b",
        );
        // Nothing the agent made reached the base.
        let base_dir = ws.base_objects();
        let in_base = git(&base_dir, &["rev-list", "--all", "--count"]).expect("count");
        assert_eq!(in_base.trim(), "1");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_diff_comes_from_the_sealed_dir_whatever_the_agent_commits() {
        let (root, ws, base) = workspace_over_repo("seal");
        let sp = ws.session("7", 1).expect("paths");
        workspace::clone_session(&ws, &sp, &base).expect("clone");
        sh(
            &sp.wt,
            "echo new > n && rm gone && git add -A && \
             git -c user.name=a -c user.email=a@a commit -qm c && echo more >> a",
        );
        let diff = candidate_diff(&sp.seal, &sp.wt, &base).expect("diff");
        for want in ["+new", "-gone", "+more"] {
            assert!(diff.contains(want), "{want}: {diff}");
        }
        assert!(!sp.wt.join(".git").starts_with(&sp.seal));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_tracked_file_that_gitignore_matches_is_not_reported_deleted() {
        let root = std::env::temp_dir().join(format!("orch-s2-ign-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp dir");
        sh(
            &root,
            "git init -q repo && cd repo && echo 'target/' > .gitignore && mkdir target && \
             echo kept > target/t && echo a > a && git add .gitignore a && git add -f target/t && \
             git -c user.name=t -c user.email=t@t commit -qm a",
        );
        let base = rev_parse(&root.join("repo"), "HEAD").expect("base");
        let ws = Workspace::at(&root.join("lel/p")).expect("workspace");
        workspace::ensure_commit(&ws, &root.join("repo"), &base).expect("base mirror");
        let sp = ws.session("7", 1).expect("paths");
        workspace::clone_session(&ws, &sp, &base).expect("clone");
        assert_eq!(candidate_diff(&sp.seal, &sp.wt, &base).expect("diff"), "");
        sh(&sp.wt, "echo more >> a");
        let diff = candidate_diff(&sp.seal, &sp.wt, &base).expect("diff");
        assert!(
            diff.contains("+more") && !diff.contains("target/t"),
            "{diff}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn two_sessions_on_one_base_keep_separate_diffs() {
        let (root, ws, base) = workspace_over_repo("two");
        let (one, two) = (
            ws.session("7", 1).expect("one"),
            ws.session("8", 1).expect("two"),
        );
        for sp in [&one, &two] {
            workspace::clone_session(&ws, sp, &base).expect("clone");
        }
        sh(&one.wt, "echo one > x");
        sh(&two.wt, "echo two > y");
        let (d1, d2) = (
            candidate_diff(&one.seal, &one.wt, &base).expect("d1"),
            candidate_diff(&two.seal, &two.wt, &base).expect("d2"),
        );
        assert!(d1.contains("+one") && !d1.contains("+two"), "{d1}");
        assert!(d2.contains("+two") && !d2.contains("+one"), "{d2}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_session_path_that_exists_is_not_cloned_over() {
        let (root, ws, base) = workspace_over_repo("twice");
        let sp = ws.session("7", 1).expect("paths");
        workspace::clone_session(&ws, &sp, &base).expect("clone");
        assert!(workspace::clone_session(&ws, &sp, &base).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_workspace_is_kept_unless_teardown_and_the_save_are_confirmed() {
        let none: Vec<String> = Vec::new();
        assert!(workspace_removable(true, &none));
        assert!(!workspace_removable(false, &none), "agent may still run");
        let failed = vec!["term: refused".to_owned(), "save: disk full".to_owned()];
        assert!(!workspace_removable(true, &failed), "the row may be open");
        assert!(workspace_removable(true, &["term: refused".to_owned()]));
    }

    #[test]
    fn a_session_cache_is_a_write_root_and_the_cargo_target() {
        let env: BTreeMap<String, String> = BTreeMap::new();
        let file = jail_file(&JailInputs {
            cgroup: Path::new("/sys/fs/cgroup/lel-store-ab/builder-7-1-10"),
            status: Path::new("/s/builders/7/1/status"),
            worktree: Path::new("/w/sessions/7/1/wt"),
            config: Path::new("/s/builders/7/1/claude"),
            tmp: Path::new("/s/builders/7/1/tmp"),
            extra: &[],
            cache: Some(Path::new("/w/sessions/7/1/cache")),
            cpu_secs: 10,
            env,
            token: token::slot(Path::new("/s/tokens/7-1.jwt")),
            gateway: "127.0.0.1:18412".parse().expect("addr"),
            model: "opus".to_owned(),
        });
        assert!(file.write.contains(&"/w/sessions/7/1/cache".to_owned()));
        assert_eq!(
            file.env.get("CARGO_TARGET_DIR").map(String::as_str),
            Some("/w/sessions/7/1/cache/target")
        );
    }

    #[test]
    fn the_jail_file_holds_the_v0_contract() {
        let extra = [PathBuf::from("/opt/node")];
        let env: BTreeMap<String, String> = [("PATH".to_owned(), "/usr/bin".to_owned())].into();
        let token = token::slot(Path::new("/s/tokens/7-1.jwt"));
        let file = jail_file(&JailInputs {
            cgroup: Path::new("/sys/fs/cgroup/lel-store-ab/builder-7-1-10"),
            status: Path::new("/s/builders/7/1/status"),
            worktree: Path::new("/s/wt/7/1"),
            config: Path::new("/s/builders/7/1/claude"),
            tmp: Path::new("/s/builders/7/1/tmp"),
            extra: &extra,
            cache: None,
            cpu_secs: 10_800,
            env,
            token: token.clone(),
            gateway: "127.0.0.1:18412".parse().expect("addr"),
            model: "opus".to_owned(),
        });
        assert_eq!(
            file.write,
            ["/s/wt/7/1", "/s/builders/7/1/claude", "/s/builders/7/1/tmp"]
        );
        assert_eq!(
            file.env.get("TMPDIR").map(String::as_str),
            Some("/s/builders/7/1/tmp"),
            "the jail has no /tmp (D351)"
        );
        assert_eq!(
            file.env.get("TMPPREFIX").map(String::as_str),
            Some("/s/builders/7/1/tmp/zsh"),
            "zsh heredocs go to the session's temp dir, not /tmp"
        );
        assert_eq!(
            file.env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
            Some("/s/builders/7/1/claude"),
            "the CLI writes its state there, not under ~/.claude (D251)"
        );
        assert_eq!(file.env.get("PATH").map(String::as_str), Some("/usr/bin"));
        assert_eq!(file.cwd, "/s/wt/7/1");
        assert!(file.read.contains(&"/opt/node".to_owned()));
        assert!(file.read.contains(&"/usr".to_owned()));
        assert_eq!(file.program, "/bin/sh");
        assert_eq!(file.args[1], "exec claude-agent-acp <&4 >&4 4>&-");
        JailSpec::validate(file).expect("lel-jail accepts it");
    }

    fn lens_config(providers: &str) -> LensConfig {
        let text = format!(
            r#"{{"providers": {{{providers}}},
  "ceilings": {{"experiment_usd": 0, "task_usd": 0, "task_calls": 2}},
  "lenses": [{{"id": "architect", "prompt": "p", "domains": ["*"], "may_post": {{"claim": true}},
    "models": {{"routine": ["claude"], "contested": ["claude"]}}}}]}}"#
        );
        LensConfig::parse(&text).expect("config parses")
    }

    const CLAUDE: &str = r#""claude": {"kind": "claude-cli", "model": "opus", "context_tokens": 200000,
        "price": {"input": 0, "output": 0, "cached_input": 0}}"#;

    #[test]
    fn the_builder_model_is_the_claude_cli_provider_s() {
        assert_eq!(builder_model(&lens_config(CLAUDE)), Ok("opus".to_owned()));
    }

    #[test]
    fn a_config_without_one_claude_cli_model_is_refused() {
        let no_model = CLAUDE.replace(r#""model": "opus", "#, "");
        let two = format!(
            "{CLAUDE}, {}",
            CLAUDE.replace(r#""claude""#, r#""claude2""#)
        );
        let codex = CLAUDE.replace("claude-cli", "codex-cli");
        for providers in [no_model, two, codex] {
            let err = builder_model(&lens_config(&providers)).expect_err(&providers);
            assert!(err.contains("claude-cli"), "{err}");
        }
    }

    #[test]
    fn the_jail_reaches_the_model_only_through_the_gateway_with_orch_s_token() {
        let token = token::slot(Path::new("/s/tokens/7-1.jwt"));
        let file = jail_file(&JailInputs {
            cgroup: Path::new("/sys/fs/cgroup/lel-store-ab/builder-7-1-10"),
            status: Path::new("/s/builders/7/1/status"),
            worktree: Path::new("/s/wt/7/1"),
            config: Path::new("/s/builders/7/1/claude"),
            tmp: Path::new("/s/builders/7/1/tmp"),
            extra: &[],
            cache: None,
            cpu_secs: 60,
            env: BTreeMap::new(),
            token: token.clone(),
            gateway: "10.0.0.5:9000".parse().expect("addr"),
            model: "opus".to_owned(),
        });
        assert_eq!(
            file.net,
            Some(FileNet {
                gateway: "10.0.0.5:9000".to_owned(),
                listen: GATEWAY_PORT,
            }),
            "the jail's one way out is the gateway (D321, D322)"
        );
        assert_eq!(
            file.env.get("ANTHROPIC_BASE_URL").map(String::as_str),
            Some("http://127.0.0.1:18412"),
            "the CLI calls the jail's loopback port"
        );
        assert_eq!(
            file.env.get(MODEL_VAR).map(String::as_str),
            Some("opus"),
            "the CLI asks for the config's model, not its own default"
        );
        assert_eq!(file.token, Some(token));
        assert_eq!(
            file.token.as_ref().map(|t| t.var.as_str()),
            Some("ANTHROPIC_AUTH_TOKEN"),
            "the CLI sends it as a bearer token (D232 item 2)"
        );
        assert!(
            !file.read.iter().any(|r| r.contains(".claude")),
            "no login root (D362 item 6): {:?}",
            file.read
        );
        assert!(
            !file.env.keys().any(|k| k == "ANTHROPIC_API_KEY"),
            "no API key"
        );
        JailSpec::validate(file).expect("lel-jail accepts it");
    }

    #[test]
    fn the_claude_config_is_an_empty_private_dir() {
        let root = std::env::temp_dir().join(format!("orch-claude-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let run = root.join("run");
        std::fs::create_dir_all(&run).expect("run");

        let config = claude_config(&run).expect("config dir");
        let dir = config.path().to_owned();
        assert_eq!(dir, run.join("claude"));
        assert_eq!(
            std::fs::read_dir(&dir).expect("dir").count(),
            0,
            "no login link (D362 item 6)"
        );
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&dir).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(claude_config(&run).is_err(), "never reuses a dir");
        drop(config);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_session_tmp_is_a_new_private_dir_removed_on_drop() {
        let root = std::env::temp_dir().join(format!("orch-session-tmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let run = root.join("run");
        std::fs::create_dir_all(&run).expect("run");

        let tmp = session_tmp(&run).expect("tmp dir");
        let dir = tmp.path().to_owned();
        assert_eq!(dir, run.join("tmp"));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&dir).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(session_tmp(&run).is_err(), "never reuses a dir");
        std::fs::write(dir.join("cargo-build.o"), "x").expect("temp file");
        drop(tmp);
        assert!(!dir.exists(), "no temp file outlives the session");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_settings_name_the_builder_model() {
        let root =
            std::env::temp_dir().join(format!("orch-claude-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        write_settings(&root, "opus").expect("writes");
        let text = std::fs::read_to_string(root.join(SETTINGS)).expect("read");
        let v = Value::parse(&text).expect("json");
        assert_eq!(v.get("model").and_then(Value::as_str), Some("opus"));
        assert!(write_settings(&root.join("missing"), "opus").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dropping_the_claude_config_removes_its_state() {
        let root = std::env::temp_dir().join(format!("orch-claude-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let run = root.join("run");
        std::fs::create_dir_all(&run).expect("run");
        std::fs::write(run.join("acp.log"), "kept").expect("acp.log");

        let config = claude_config(&run).expect("config dir");
        // What the CLI may leave: a debug log and session state.
        let dir = config.path().to_owned();
        std::fs::create_dir_all(dir.join("debug")).expect("debug");
        std::fs::write(dir.join("debug/s1.txt"), "log").expect("debug log");
        std::fs::write(dir.join("projects.json"), "{}").expect("state");
        drop(config);

        assert!(!dir.exists(), "no session state outlives the session");
        assert_eq!(
            std::fs::read_to_string(run.join("acp.log")).expect("acp.log"),
            "kept"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_token_s_project_is_the_task_never_the_store_key() {
        const PEM: &[u8] = include_bytes!("../../../orch-token/testdata/test-only-p256.pem");
        let key = orch_token::SigningKey::from_pem(PEM, "orch-1").expect("key");
        let policy = token::policy(
            "builder-rust.toml",
            b"schema = 1\nlens = \"builder-rust\"\nrole = \"builder\"\n",
        )
        .expect("policy");
        let signer = Signer::new(key, policy, "ai");
        let mint = |seat| token::mint_for(&signer, seat, [1; 16], 1, Duration::from_secs(60));
        let minted = mint(token_seat("toy-1318", "7", 2)).expect("mints");
        assert_eq!(minted.sub, "toy-1318/7/builder-rust/2");
        // What the seat once carried: the orch-store key, a path.
        let store_key = "/home/n/toy-1318/bbp\0toy-1318";
        let seat = TokenSeat {
            project: store_key,
            ..token_seat("toy-1318", "7", 2)
        };
        assert!(mint(seat).is_err(), "a path is no project");
    }

    #[test]
    fn a_budget_past_the_token_s_lifetime_is_refused() {
        let cap = orch_token::MAX_LIFETIME - orch_token::GRACE;
        assert!(token_outlives(Duration::from_secs(45 * 60)).is_ok());
        assert!(token_outlives(cap).is_ok(), "exactly at the cap");
        let e = token_outlives(cap + Duration::from_secs(1)).expect_err("past the cap");
        assert!(e.contains("lifetime cap"), "{e}");
    }

    #[test]
    fn the_memory_cap_is_the_cgroup_s_and_never_made_up() {
        let root = std::env::temp_dir().join(format!("orch-memcap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (parent, cgroup) = (root.clone(), root.join("builder-7-1-10"));
        std::fs::create_dir_all(&cgroup).expect("cgroup");

        // No controller to enable: refused, and nothing is created.
        let e = cap_memory(&parent, &cgroup, MEMORY_MAX).expect_err("no subtree_control");
        assert!(e.contains("memory controller delegated"), "{e}");
        assert!(!parent.join("cgroup.subtree_control").exists());

        // Enabled, but the cgroup has no memory.max: refused, none made.
        std::fs::write(parent.join("cgroup.subtree_control"), "").expect("control");
        let e = cap_memory(&parent, &cgroup, MEMORY_MAX).expect_err("no memory.max");
        assert!(e.contains("memory.max"), "{e}");
        assert!(!cgroup.join("memory.max").exists());

        std::fs::write(cgroup.join("memory.max"), "max").expect("memory.max");
        cap_memory(&parent, &cgroup, MEMORY_MAX).expect("capped");
        let control = std::fs::read_to_string(parent.join("cgroup.subtree_control"));
        assert_eq!(control.expect("control"), "+memory");
        let max = std::fs::read_to_string(cgroup.join("memory.max")).expect("max");
        assert_eq!(max, "17179869184");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_holder_line_is_a_descriptor_or_a_refusal() {
        assert_eq!(slot_fd("5\n"), Ok(5));
        assert!(slot_fd("").is_err(), "every slot held: nothing printed");
        assert!(slot_fd("-1").is_err());
        assert!(slot_fd("slot 5").is_err());
    }

    #[test]
    fn a_silent_holder_is_given_up_on() {
        use std::io::Write;
        let (r, mut w) = std::io::pipe().expect("pipe");
        let wait = Duration::from_millis(100);
        assert!(first_line(r, wait).unwrap_err().contains("no slot"));
        let (r, w2) = std::io::pipe().expect("pipe");
        let mut w2 = w2;
        writeln!(w2, "5").expect("write");
        assert_eq!(first_line(r, wait), Ok("5\n".to_owned()));
        let _ = w.flush();
    }

    #[test]
    fn cgroup_events_read_populated() {
        assert_eq!(populated("populated 1\nfrozen 0\n"), Ok(true));
        assert_eq!(populated("frozen 0\npopulated 0\n"), Ok(false));
        assert!(populated("frozen 0\n").is_err());
        assert!(populated("populated x\n").is_err());
    }
}
