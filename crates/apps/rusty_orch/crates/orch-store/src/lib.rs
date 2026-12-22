//! Orchestrator persistence (ADR-0010): the plan, board, and ledger of one
//! goal saved as a single snapshot record in the embedded
//! `rusty_multimodal_db` engine, so a run that stops blocked in one process
//! resumes in the next.
//!
//! One record prevents plan, board, and ledger payloads from splitting across
//! versions. A failed replacement can nevertheless be recovered with its new
//! payload and the preceding scannable revision. The revision is the persisted
//! scannable checkpoint generation; it may lag a recovered replacement and does
//! not prove how many saves returned successfully. The domain types are rebuilt
//! on load through their own
//! public API (`Plan::add` and the lifecycle transitions, `Board::append`,
//! `Ledger::from_counts`), so every invariant `orch-core` enforces is
//! re-checked and a snapshot that no longer satisfies them is refused as
//! corrupt rather than trusted.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod assignments;
mod builder_keyed;
mod builder_launches;
mod builder_pids;
mod builder_sessions;
mod fold;
mod hunts;
mod lens_records;
mod lens_revisions;
mod lens_states;
mod lessons;
mod meters;
pub mod migrate;
mod probes;
mod questions;
mod record;
mod settlements;
mod shadows;
mod taints;
mod watch;

use std::fmt;
use std::path::{Path, PathBuf};

use orch_core::board::Board;
use orch_core::factory::Factory;
use orch_core::task::Plan;
use orch_core::GoalId;
use orch_dispatch::Ledger;
use orch_lens::launch::Launch;
use orch_lens::meter::Snapshot;
use orch_lens::saved::Saved;
use orch_lens::taint::Taints;
use rusty_multimodal_db_engine::dir_lock::{DirLock, DirLockError};
use rusty_multimodal_db_engine::durability::record_blob::Fnv1a64;
use rusty_multimodal_db_engine::durability::DurabilityError;
use rusty_multimodal_db_engine::generic::query::{
    AllIds, ForEachRecord, Insert, Replace, TryGetById,
};
use rusty_multimodal_db_engine::generic::record_blob::blob_path;
use rusty_multimodal_db_engine::generic::segment_store::{HeapOptions, SegmentStore};
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};

use assignments::AssignmentRecord;
use builder_keyed::BuilderKeyedRecord;
use builder_launches::BuilderLaunchRecord;
use builder_pids::BuilderPidsRecord;
pub use builder_pids::Launcher;
use builder_sessions::BuilderSessionRecord;
use hunts::HuntRecord;
use lens_records::LensRecordRecord;
use lens_revisions::LensRevisionsRecord;
use lens_states::LensStateRecord;
use lessons::LessonRecord;
use meters::MeterRecord;
use orch_lens::alien::{HuntRow, ProbeRow};
use orch_lens::ask::QuestionRow;
use orch_lens::builder::Session;
use orch_lens::calibrate::Seen;
use orch_lens::lesson::{Sent, Trigger, Written};
use orch_lens::record::Review;
use orch_lens::shadow::ShadowRow;
use probes::ProbeRecord;
use questions::QuestionRecord;
use record::{ById, GoalRecord, Revision};
use settlements::SettlementSeenRecord;
use shadows::ShadowRecord;
use taints::TaintRecord;
use watch::WatchRecord;
pub use watch::{PendingPost, WatchFinding, WatchSlot};

/// The store's files inside its directory.
const LOCK_FILE: &str = "lock";
const GOALS_FILE: &str = "goals.mmap";
/// v1 assignment records, read for goals not saved since leases.
const LEGACY_ASSIGNMENTS_FILE: &str = "assignments.mmap";
const ASSIGNMENTS_FILE: &str = "assignments-v2.mmap";
/// Lens experiment meters (#594).
const METERS_FILE: &str = "meters.mmap";
/// BBP tasks' taint tables (#598).
const TAINTS_FILE: &str = "taints.mmap";
/// Alien-lens probe rows (#708).
const PROBES_FILE: &str = "probes.mmap";
/// Completed alien-lens hunts, with or without probes (#708).
const HUNTS_FILE: &str = "hunts.mmap";
/// Lens scheduler memory, one record per BBP board (#594).
const LENS_STATES_FILE: &str = "lens-states.mmap";
/// Watched findings (#599, `watch_finding`).
const WATCH_FILE: &str = "watch.mmap";
/// Blind review jobs for lens track records (#599, `lens_record`).
const LENS_RECORDS_FILE: &str = "lens-records.mmap";
/// Lessons sent to remind-me (#599 §3, `lesson_written`, D286).
const LESSONS_FILE: &str = "lessons.mmap";
/// When orch first saw each accept-line settlement (#1397, `settlement_seen`).
const SETTLEMENTS_FILE: &str = "settlement-seen.mmap";
/// #596 Phase A shadow rows, one per shadowed round (lel:596:shadow-record).
const SHADOWS_FILE: &str = "shadows.mmap";
/// #596 question records, one per ask that made a call (lel:596:question-record).
const QUESTIONS_FILE: &str = "questions.mmap";
/// Builder sessions, one record per BBP board (#600, `builder_session`).
const BUILDER_SESSIONS_FILE: &str = "builder-sessions.mmap";
/// Launch fence records, one per board, beside the sessions (#1635).
const BUILDER_LAUNCH_FILE: &str = "builder-launch.mmap";
const BUILDER_KEYED_FILE: &str = "builder-keyed.mmap";
const BUILDER_PIDS_FILE: &str = "builder-pids.mmap";
const LENS_REVISIONS_FILE: &str = "lens-revisions.mmap";
/// Present while `rusty_orch store migrate` or `rollback` is writing this
/// directory (#1354); nothing opens a directory that holds it.
const MIGRATING_FILE: &str = "migrating";

/// Everything a later process needs to continue a goal. The goal contract
/// itself is not stored: `fingerprint` ties the snapshot to the goal file
/// it was built from, and the caller re-reads that file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalState {
    /// Identifies the goal file's bytes; see [`fingerprint`].
    pub fingerprint: u64,
    pub plan: Plan,
    pub board: Board,
    pub ledger: Ledger,
}

impl GoalState {
    /// The goal both aggregates belong to.
    pub fn goal(&self) -> GoalId {
        self.plan.goal()
    }
}

/// Why the store could not do what was asked.
#[derive(Debug)]
pub enum StoreError {
    /// Another process has the directory open.
    Locked(PathBuf),
    /// The directory could not be locked or created.
    Lock(PathBuf, std::io::Error),
    /// The engine refused a read or write.
    Engine(DurabilityError),
    /// A saved snapshot does not rebuild into valid domain state.
    Corrupt(String),
    /// The plan and board handed to `save` belong to different goals.
    GoalMismatch { plan: GoalId, board: GoalId },
    /// A read-only reader found no such store file; nothing was made.
    Missing(PathBuf),
    /// The directory is the output of a migration or rollback that did
    /// not finish (#1354): it holds a `migrating` marker.
    Migrating(PathBuf),
    /// The directory, or one of its tables, is still on the map layout
    /// (#1354 slice 3): run `rusty_orch store migrate` on it.
    NeedsMigration(PathBuf),
    /// `rusty_orch store migrate` or `rollback` refused to start; the
    /// message says why. Nothing was written.
    MigrationRefused(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Locked(dir) => write!(f, "{} is in use by another process", dir.display()),
            Self::Lock(path, e) => write!(f, "cannot lock {}: {e}", path.display()),
            Self::Engine(e) => write!(f, "store: {e}"),
            Self::Corrupt(why) => write!(f, "saved state is corrupt: {why}"),
            Self::GoalMismatch { plan, board } => {
                write!(f, "plan is for {plan} but board is for {board}")
            }
            Self::Missing(path) => write!(f, "{} does not exist", path.display()),
            Self::Migrating(dir) => write!(
                f,
                "{} is an unfinished store migration ({MIGRATING_FILE} is present): \
                 delete it and migrate again from the source",
                dir.display()
            ),
            Self::MigrationRefused(why) => write!(f, "{why}"),
            Self::NeedsMigration(dir) => write!(
                f,
                "{} is on the old store layout: stop orch and run \
                 `rusty_orch store migrate --state <dir> --to <new dir>`",
                dir.display()
            ),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<DurabilityError> for StoreError {
    fn from(e: DurabilityError) -> Self {
        Self::Engine(e)
    }
}

impl From<DirLockError> for StoreError {
    fn from(e: DirLockError) -> Self {
        match e {
            DirLockError::Held(dir) => Self::Locked(dir),
            DirLockError::Io(path, e) => Self::Lock(path, e),
        }
    }
}

/// A stable hash of the goal file's text, stored with the snapshot so a
/// changed file is refused instead of resumed against a plan built from
/// another.
pub fn fingerprint(goal_json: &str) -> u64 {
    let mut hash = Fnv1a64::new();
    hash.update(goal_json.as_bytes());
    hash.finish()
}

/// One data directory, locked for this process, holding goal snapshots and
/// each goal's assignment record.
pub struct Store {
    goals: Table<GoalRecord>,
    assignments: Table<AssignmentRecord>,
    meters: Table<MeterRecord>,
    taints: Table<TaintRecord>,
    probes: Table<ProbeRecord>,
    hunts: Table<HuntRecord>,
    lens_states: Table<LensStateRecord>,
    builder_sessions: Table<BuilderSessionRecord>,
    builder_launches: Table<BuilderLaunchRecord>,
    builder_keyed: Table<BuilderKeyedRecord>,
    builder_pids: Table<BuilderPidsRecord>,
    lens_revisions: Table<LensRevisionsRecord>,
    watch: Table<WatchRecord>,
    lens_records: Table<LensRecordRecord>,
    lessons: Table<LessonRecord>,
    /// Opened on the first calibration read or stamp, so an ordinary open
    /// never creates or reads the calibration file (#1397).
    settlements: Option<Table<SettlementSeenRecord>>,
    /// Opened on the first shadow save, so a run without `--shadow` leaves
    /// no shadow file and never reads one (lel:596:shadow-record).
    shadows: Option<Table<ShadowRecord>>,
    /// Opened when first read or saved; a store that never asked has no
    /// question file (lel:596:question-record).
    questions: Option<Table<QuestionRecord>>,
    dir: PathBuf,
    _lock: DirLock,
}

impl Store {
    /// Open the store in `dir`, creating the directory and its files when
    /// they do not exist yet.
    ///
    /// # Errors
    ///
    /// [`StoreError::Locked`] when another process holds `dir`;
    /// [`StoreError::Lock`] or [`StoreError::Engine`] when the files
    /// cannot be made or read.
    pub fn open(dir: &Path) -> Result<Self, StoreError> {
        let lock = DirLock::acquire(dir, LOCK_FILE)?;
        refuse_migrating(dir)?;
        refuse_map_layout(dir)?;
        let path = dir.join(GOALS_FILE);
        let goals = open_table(&path)?;
        let path = dir.join(ASSIGNMENTS_FILE);
        let assignments = open_table(&path)?;
        let path = dir.join(METERS_FILE);
        let meters = open_table(&path)?;
        let path = dir.join(TAINTS_FILE);
        let taints = open_table(&path)?;
        let path = dir.join(PROBES_FILE);
        let probes = open_table(&path)?;
        let path = dir.join(HUNTS_FILE);
        let hunts = open_table(&path)?;
        let path = dir.join(LENS_STATES_FILE);
        let lens_states = open_table(&path)?;
        let path = dir.join(BUILDER_SESSIONS_FILE);
        let builder_sessions = open_table(&path)?;
        let path = dir.join(BUILDER_LAUNCH_FILE);
        let builder_launches = open_table(&path)?;
        let path = dir.join(BUILDER_KEYED_FILE);
        let builder_keyed = open_table(&path)?;
        let path = dir.join(BUILDER_PIDS_FILE);
        let builder_pids = open_table(&path)?;
        let path = dir.join(LENS_REVISIONS_FILE);
        let lens_revisions = open_table(&path)?;
        let path = dir.join(WATCH_FILE);
        let watch = open_table(&path)?;
        let path = dir.join(LENS_RECORDS_FILE);
        let lens_records = open_table(&path)?;
        let path = dir.join(LESSONS_FILE);
        let lessons = open_table(&path)?;
        Ok(Self {
            goals,
            assignments,
            meters,
            taints,
            probes,
            hunts,
            lens_states,
            builder_sessions,
            builder_launches,
            builder_keyed,
            builder_pids,
            lens_revisions,
            watch,
            lens_records,
            lessons,
            settlements: None,
            shadows: None,
            questions: None,
            dir: dir.to_path_buf(),
            _lock: lock,
        })
    }

    /// The saved state of `goal`, or `None` when nothing was saved for it.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the snapshot does not rebuild through
    /// the domain's own constructors.
    pub fn load(&self, goal: GoalId) -> Result<Option<GoalState>, StoreError> {
        self.goals
            .try_get(record::key(goal))?
            .map(GoalRecord::into_state)
            .transpose()
    }

    /// The persisted scannable checkpoint generation, or zero.
    ///
    /// Recovery after a failed replacement may expose the replacement's
    /// aggregate payload with the preceding generation, while recovery after a
    /// failed initial insert can synthesize generation one from the durable log.
    /// It therefore does not prove how many calls to [`Store::save`] returned
    /// successfully.
    ///
    /// # Errors
    ///
    /// [`StoreError::Engine`] when the record cannot be read.
    pub fn revision(&self, goal: GoalId) -> Result<u64, StoreError> {
        Ok(self
            .goals
            .try_get(record::key(goal))?
            .map_or(0, |r| r.revision as u64))
    }

    /// Save `state`, replacing the previous snapshot of its goal. A successful
    /// return means the aggregate and its new revision are durable. After an
    /// error, reopening may recover either the prior snapshot or the new
    /// aggregate payload with the prior revision; callers must not infer
    /// durability from the error alone.
    ///
    /// # Errors
    ///
    /// [`StoreError::GoalMismatch`] when the plan and board disagree on
    /// their goal; [`StoreError::Engine`] when the write fails.
    pub fn save(&mut self, state: &GoalState) -> Result<(), StoreError> {
        let (plan, board) = (state.plan.goal(), state.board.goal());
        if plan != board {
            return Err(StoreError::GoalMismatch { plan, board });
        }
        let revision = self.revision(plan)? + 1;
        let record = GoalRecord::from_state(state, revision);
        if revision == 1 {
            self.goals
                .insert(record)
                .map_err(|e| StoreError::Engine(engine_error(e)))
        } else {
            self.goals
                .replace(record)
                .map_err(|e| StoreError::Engine(engine_error(e)))
        }
    }
}

impl Store {
    /// The assignment record of `goal`, or an empty factory when none was
    /// saved.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record does not rebuild through
    /// [`Factory::restore`].
    pub fn load_factory(&self, goal: GoalId) -> Result<Factory, StoreError> {
        self.assignment_record(goal)?
            .map_or_else(|| Ok(Factory::default()), AssignmentRecord::into_factory)
    }

    /// The assignment record of `goal`, if one was saved.
    fn assignment_record(&self, goal: GoalId) -> Result<Option<AssignmentRecord>, StoreError> {
        Ok(self.assignments.try_get(record::key(goal))?)
    }

    /// Save `factory` as the assignment record of `goal`. A successful return
    /// means it is durable, so a generation taken over in it may be used.
    ///
    /// # Errors
    ///
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_factory(&mut self, goal: GoalId, factory: &Factory) -> Result<(), StoreError> {
        let existing = self.assignment_record(goal)?;
        let first = existing.is_none();
        let revision = existing.map_or(0, |r| r.revision as u64) + 1;
        let record = AssignmentRecord::from_factory(goal, factory, revision);
        if first {
            self.assignments
                .insert(record)
                .map_err(|e| StoreError::Engine(engine_error(e)))
        } else {
            self.assignments
                .replace(record)
                .map_err(|e| StoreError::Engine(engine_error(e)))
        }
    }
}

impl Store {
    /// The saved meter of lens experiment `experiment`, or `None` when
    /// none was saved. Restore it with `orch_lens::meter::Meter::restore`,
    /// which charges every reservation still held.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record under its key names another
    /// experiment or lists a task twice.
    pub fn load_meter(&self, experiment: &str) -> Result<Option<Snapshot>, StoreError> {
        self.meters
            .try_get(meters::key(experiment))?
            .map(|r| r.into_snapshot(experiment))
            .transpose()
    }

    /// Save `snapshot` as the meter of `experiment`. A successful return
    /// means it is durable, so a reservation in it may be spent.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another
    /// experiment's meter; [`StoreError::Engine`] when the write fails.
    pub fn save_meter(&mut self, experiment: &str, snapshot: &Snapshot) -> Result<(), StoreError> {
        let existing = self.meters.try_get(meters::key(experiment))?;
        if let Some(r) = &existing {
            if r.experiment != experiment {
                return Err(StoreError::Corrupt(format!(
                    "meter key for {experiment:?} holds {:?}",
                    r.experiment
                )));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = MeterRecord::new(experiment, snapshot, revision);
        let written = if existing.is_none() {
            self.meters.insert(record).map_err(engine_error)
        } else {
            self.meters.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// The slot `slot` of `app`; empty when nothing was saved for it.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record under its key names another
    /// app or slot.
    pub fn watch_slot(&self, app: &str, slot: &str) -> Result<WatchSlot, StoreError> {
        self.watch
            .try_get(watch::key(app, slot))?
            .map_or(Ok(WatchSlot::default()), |r| r.into_slot(app, slot))
    }

    /// Save `row` as the slot `slot` of `app`. A successful return means it
    /// is durable.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key holds another app or slot;
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_watch_slot(
        &mut self,
        app: &str,
        slot: &str,
        row: &WatchSlot,
    ) -> Result<(), StoreError> {
        let existing = self.watch.try_get(watch::key(app, slot))?;
        if let Some(r) = &existing {
            r.check(app, slot)?;
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = WatchRecord::new(app, slot, row, revision);
        let written = if existing.is_none() {
            self.watch.insert(record).map_err(engine_error)
        } else {
            self.watch.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }
}

impl Store {
    /// Save one alien-lens probe row, replacing an earlier save of the
    /// same probe (task, claim, candidate, site, mechanism).
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another probe;
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_probe(&mut self, row: &ProbeRow) -> Result<(), StoreError> {
        let existing = self.probes.try_get(probes::key(row))?;
        if let Some(r) = &existing {
            if !r.is(row) {
                return Err(StoreError::Corrupt(
                    "probe key holds another probe".to_owned(),
                ));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = ProbeRecord::new(row, revision);
        let written = if existing.is_none() {
            self.probes.insert(record).map_err(engine_error)
        } else {
            self.probes.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// Save one completed hunt, replacing an earlier save of the same
    /// (task, claim, candidate). Save it even when it wrote no probe, so
    /// the §8 bar counts it.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another hunt;
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_hunt(&mut self, row: &HuntRow) -> Result<(), StoreError> {
        let existing = self.hunts.try_get(hunts::key(row))?;
        if let Some(r) = &existing {
            if !r.is(row) {
                return Err(StoreError::Corrupt(
                    "hunt key holds another hunt".to_owned(),
                ));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = HuntRecord::new(row, revision);
        let written = if existing.is_none() {
            self.hunts.insert(record).map_err(engine_error)
        } else {
            self.hunts.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// Save one shadowed round (#596, lel:596:shadow-record), replacing an earlier save of
    /// the same (task, run, pass, lens).
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another round;
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_shadow(&mut self, row: &ShadowRow) -> Result<(), StoreError> {
        let table = self.shadow_table()?;
        let existing = table.try_get(shadows::key(row))?;
        if let Some(r) = &existing {
            if !r.is(row) {
                return Err(StoreError::Corrupt(
                    "shadow key holds another round".to_owned(),
                ));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = ShadowRecord::new(row, revision);
        let written = if existing.is_none() {
            table.insert(record).map_err(engine_error)
        } else {
            table.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// The shadow table, opened or created on first use under the store's lock.
    fn shadow_table(&mut self) -> Result<&mut Table<ShadowRecord>, StoreError> {
        let table = match self.shadows.take() {
            Some(table) => table,
            None => {
                let path = self.dir.join(SHADOWS_FILE);
                open_table(&path)?
            }
        };
        Ok(self.shadows.insert(table))
    }

    /// Every shadow row of `task` in the store in `dir`, read without
    /// changing anything, sorted by run, pass and lens; empty when none was
    /// saved.
    ///
    /// # Errors
    ///
    /// [`StoreError::Missing`] when `dir` holds no store;
    /// [`StoreError::Corrupt`] when a record does not check out.
    pub fn read_shadows(dir: &Path, task: &str) -> Result<Vec<ShadowRow>, StoreError> {
        let records = read_table::<ShadowRecord>(dir, SHADOWS_FILE)?.unwrap_or_default();
        let mut rows = Vec::new();
        for r in records {
            let row = r.into_row()?;
            if row.task == task {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| (&a.run, a.pass, &a.lens).cmp(&(&b.run, b.pass, &b.lens)));
        Ok(rows)
    }

    /// Save one ask that made a call (#596, lel:596:question-record),
    /// replacing an earlier save of the same (task, claim, epoch, gap, lens).
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another ask;
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_question(&mut self, row: &QuestionRow) -> Result<(), StoreError> {
        let table = self.question_table()?;
        let existing = table.try_get(questions::key(row))?;
        if let Some(r) = &existing {
            if !r.is(row) {
                return Err(StoreError::Corrupt(
                    "question key holds another ask".to_owned(),
                ));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = QuestionRecord::new(row, revision);
        let written = if existing.is_none() {
            table.insert(record).map_err(engine_error)
        } else {
            table.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// The question table, opened or created on first use under the store's lock.
    fn question_table(&mut self) -> Result<&mut Table<QuestionRecord>, StoreError> {
        let table = match self.questions.take() {
            Some(table) => table,
            None => {
                let path = self.dir.join(QUESTIONS_FILE);
                open_table(&path)?
            }
        };
        Ok(self.questions.insert(table))
    }

    /// Every question record of `task`, sorted by claim, epoch, gap and
    /// lens; empty, with no file made, when nothing was ever asked.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when a record does not check out.
    pub fn questions(&mut self, task: &str) -> Result<Vec<QuestionRow>, StoreError> {
        if self.questions.is_none() && !self.dir.join(QUESTIONS_FILE).exists() {
            return Ok(Vec::new());
        }
        let table = self.question_table()?;
        let mut rows = Vec::new();
        for id in table.all_ids() {
            let Some(record) = table.try_get(id)? else {
                continue;
            };
            let row = record.into_row()?;
            if row.task == task {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| {
            (a.claim, a.epoch, a.gap, &a.lens).cmp(&(b.claim, b.epoch, b.gap, &b.lens))
        });
        Ok(rows)
    }

    /// Every saved hunt, of `task` when given, sorted by task, claim and
    /// candidate.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when a record does not check out.
    pub fn hunts(&self, task: Option<&str>) -> Result<Vec<HuntRow>, StoreError> {
        let mut rows = Vec::new();
        for id in self.hunts.all_ids() {
            let Some(record) = self.hunts.try_get(id)? else {
                continue;
            };
            let row = record.into_row()?;
            if task.is_none_or(|t| t == row.task) {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| (&a.task, a.claim, a.candidate).cmp(&(&b.task, b.claim, b.candidate)));
        Ok(rows)
    }

    /// Every saved probe row, of `task` when given, sorted by task, claim,
    /// candidate, site and mechanism.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when a record does not check out.
    pub fn probes(&self, task: Option<&str>) -> Result<Vec<ProbeRow>, StoreError> {
        let mut rows = Vec::new();
        for id in self.probes.all_ids() {
            let Some(record) = self.probes.try_get(id)? else {
                continue;
            };
            let row = record.into_row()?;
            if task.is_none_or(|t| t == row.task) {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| {
            (&a.task, a.claim, a.candidate, &a.site, &a.mechanism).cmp(&(
                &b.task,
                b.claim,
                b.candidate,
                &b.site,
                &b.mechanism,
            ))
        });
        Ok(rows)
    }
    /// The saved lens scheduler memory of BBP board `board`, or `None` when
    /// none was saved. A board names one task in one BBP store directory;
    /// the caller builds it (`rusty_orch` uses the canonical directory and
    /// the task id). Rebuild it with `orch_lens::schedule::State::restore`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record under its key names another
    /// board.
    pub fn load_lens_state(&self, board: &str) -> Result<Option<Saved>, StoreError> {
        let Some(mut saved) = self
            .lens_states
            .try_get(lens_states::key(board))?
            .map(|r| r.into_saved(board))
            .transpose()?
        else {
            return Ok(None);
        };
        saved.revisions = self
            .lens_revisions
            .try_get(lens_revisions::key(board))?
            .map_or(Ok(Vec::new()), |r| r.into_rows(board))?;
        Ok(Some(saved))
    }

    /// Save `saved` as the lens scheduler memory of `board`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another board's
    /// memory; [`StoreError::Engine`] when the write fails.
    pub fn save_lens_state(&mut self, board: &str, saved: &Saved) -> Result<(), StoreError> {
        // The revision sidecar goes first: a stop between the two writes
        // leaves it ahead of the memory, which can only skip a revision or
        // the fresh round, never repeat one (the bounds hold).
        self.save_lens_revisions(board, &saved.revisions)?;
        let existing = self.lens_states.try_get(lens_states::key(board))?;
        if let Some(r) = &existing {
            if r.board != board {
                return Err(StoreError::Corrupt(format!(
                    "lens state key for {board:?} holds {:?}",
                    r.board
                )));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = LensStateRecord::new(board, saved, revision);
        let written = if existing.is_none() {
            self.lens_states.insert(record).map_err(engine_error)
        } else {
            self.lens_states.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// The sidecar row of `board`'s revision state; written only when there
    /// is something to keep or an old row to clear, so a board that never
    /// revised leaves the table empty.
    fn save_lens_revisions(
        &mut self,
        board: &str,
        rows: &[lens_revisions::Row],
    ) -> Result<(), StoreError> {
        let existing = self.lens_revisions.try_get(lens_revisions::key(board))?;
        if existing.is_none() && rows.is_empty() {
            return Ok(());
        }
        if let Some(r) = &existing {
            if r.board != board {
                return Err(StoreError::Corrupt(format!(
                    "lens revisions key for {board:?} holds {:?}",
                    r.board
                )));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = LensRevisionsRecord::new(board, rows, revision);
        let written = if existing.is_none() {
            self.lens_revisions.insert(record).map_err(engine_error)
        } else {
            self.lens_revisions.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }
}

impl Store {
    /// Every builder session of BBP board `board` (named as for
    /// [`Store::load_lens_state`]); empty when none was saved. Run
    /// `orch_lens::builder::recover` on them after a restart.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record names another board or a
    /// row does not check out.
    pub fn load_builder_sessions(&self, board: &str) -> Result<Vec<Session>, StoreError> {
        self.builder_sessions
            .try_get(builder_sessions::key(board))?
            .map_or(Ok(Vec::new()), |r| r.into_sessions(board))
    }

    /// [`Store::load_builder_sessions`] for the store in `dir`, read without
    /// changing anything, as [`Store::read_lens_reviews`]: the directory's
    /// existing lock, no file made, nothing written back.
    ///
    /// # Errors
    ///
    /// As [`Store::read_lens_reviews`]: [`StoreError::Missing`] when `dir`
    /// has no lock or builder session file; [`StoreError::Locked`],
    /// [`StoreError::Lock`]; [`StoreError::Engine`] when the table or its
    /// records companion cannot be read; [`StoreError::Corrupt`] when the
    /// board's record does not check out.
    pub fn read_builder_sessions(dir: &Path, board: &str) -> Result<Vec<Session>, StoreError> {
        let records = read_table::<BuilderSessionRecord>(dir, BUILDER_SESSIONS_FILE)?
            .ok_or_else(|| StoreError::Missing(dir.join(BUILDER_SESSIONS_FILE)))?;
        let id = builder_sessions::key(board);
        records
            .into_iter()
            .find(|r| r.id() == id)
            .map_or(Ok(Vec::new()), |r| r.into_sessions(board))
    }

    /// Save `sessions` as every builder session of `board`, replacing the
    /// board's record without checking its revision: load, admit and save
    /// under the one `&mut Store` the directory lock gives a process.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the sessions do not check out or the key
    /// already holds another board's; [`StoreError::Engine`] when the write
    /// fails.
    pub fn save_builder_sessions(
        &mut self,
        board: &str,
        sessions: &[Session],
    ) -> Result<(), StoreError> {
        orch_lens::builder::check(sessions).map_err(StoreError::Corrupt)?;
        let existing = self
            .builder_sessions
            .try_get(builder_sessions::key(board))?;
        if let Some(r) = &existing {
            if r.board != board {
                return Err(StoreError::Corrupt(format!(
                    "builder session key for {board:?} holds {:?}",
                    r.board
                )));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = BuilderSessionRecord::new(board, sessions, revision);
        let written = if existing.is_none() {
            self.builder_sessions.insert(record).map_err(engine_error)
        } else {
            self.builder_sessions.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }
}

impl Store {
    /// Every launch record of BBP board `board` (the fence of #1635);
    /// empty when none was saved.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record names another board or a row
    /// does not check out.
    pub fn load_builder_launches(&self, board: &str) -> Result<Vec<Launch>, StoreError> {
        self.builder_launches
            .try_get(builder_launches::key(board))?
            .map_or(Ok(Vec::new()), |r| r.into_launches(board))
    }

    /// Save `launches` as every launch record of `board`, replacing the
    /// board's record without checking its revision, as
    /// [`Store::save_builder_sessions`]: the fence's compare-and-set is the
    /// caller's, under the one `&mut Store` the directory lock gives.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the launches do not check out or the key
    /// already holds another board's; [`StoreError::Engine`] when the write
    /// fails.
    pub fn save_builder_launches(
        &mut self,
        board: &str,
        launches: &[Launch],
    ) -> Result<(), StoreError> {
        builder_launches::check(launches).map_err(StoreError::Corrupt)?;
        let existing = self
            .builder_launches
            .try_get(builder_launches::key(board))?;
        if let Some(r) = &existing {
            if r.board != board {
                return Err(StoreError::Corrupt(format!(
                    "builder launch key for {board:?} holds {:?}",
                    r.board
                )));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = BuilderLaunchRecord::new(board, launches, revision);
        let written = if existing.is_none() {
            self.builder_launches.insert(record).map_err(engine_error)
        } else {
            self.builder_launches.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }
}

impl Store {
    /// The launches of `board` made with a mux launch key, as `(claim, n)`:
    /// empty when none was saved. A launch not listed is unkeyed.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record names another board;
    /// [`StoreError::Engine`] when it cannot be read.
    pub fn load_builder_keyed(
        &self,
        board: &str,
    ) -> Result<Vec<(rusty_bbp::MsgId, u32)>, StoreError> {
        self.builder_keyed
            .try_get(builder_keyed::key(board))?
            .map_or(Ok(Vec::new()), |r| r.into_keyed(board))
    }

    /// Save `keyed` as every keyed launch of `board`, replacing the board's
    /// record under the one `&mut Store` the directory lock gives.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another board's;
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_builder_keyed(
        &mut self,
        board: &str,
        keyed: &[(rusty_bbp::MsgId, u32)],
    ) -> Result<(), StoreError> {
        let existing = self.builder_keyed.try_get(builder_keyed::key(board))?;
        if let Some(r) = &existing {
            if r.board != board {
                return Err(StoreError::Corrupt(format!(
                    "builder keyed key for {board:?} holds {:?}",
                    r.board
                )));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = BuilderKeyedRecord::new(board, keyed, revision);
        let written = if existing.is_none() {
            self.builder_keyed.insert(record).map_err(engine_error)
        } else {
            self.builder_keyed.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }
}

impl Store {
    /// The launcher process of each launch of `board`: empty when none was
    /// saved. A launch not listed has no known launcher.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record names another board;
    /// [`StoreError::Engine`] when it cannot be read.
    pub fn load_builder_pids(&self, board: &str) -> Result<Vec<Launcher>, StoreError> {
        self.builder_pids
            .try_get(builder_pids::key(board))?
            .map_or(Ok(Vec::new()), |r| r.into_launchers(board))
    }

    /// Save `launchers` as every launcher of `board`, replacing the board's
    /// record under the one `&mut Store` the directory lock gives.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another board's;
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_builder_pids(
        &mut self,
        board: &str,
        launchers: &[Launcher],
    ) -> Result<(), StoreError> {
        let existing = self.builder_pids.try_get(builder_pids::key(board))?;
        if let Some(r) = &existing {
            if r.board != board {
                return Err(StoreError::Corrupt(format!(
                    "builder pids key for {board:?} holds {:?}",
                    r.board
                )));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = BuilderPidsRecord::new(board, launchers, revision);
        let written = if existing.is_none() {
            self.builder_pids.insert(record).map_err(engine_error)
        } else {
            self.builder_pids.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }
}

impl Store {
    /// Save one blind review job of `board` for its lens's track record. A
    /// job saved again (re-asked after a refusal, or rerun after a crash)
    /// keeps the union of its items, so a restart never drops or doubles one.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another job;
    /// [`StoreError::Engine`] when the write fails.
    pub fn save_lens_review(&mut self, board: &str, row: &Review) -> Result<(), StoreError> {
        let existing = self.lens_records.try_get(lens_records::key(board, row))?;
        if existing.as_ref().is_some_and(|r| !r.is(board, row)) {
            return Err(StoreError::Corrupt(
                "lens record key holds another job".to_owned(),
            ));
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let merged = match existing.clone() {
            Some(r) => merge(r.into_row()?, row),
            None => row.clone(),
        };
        let record = LensRecordRecord::new(board, &merged, revision);
        let written = if existing.is_none() {
            self.lens_records.insert(record).map_err(engine_error)
        } else {
            self.lens_records.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// The `lesson_written` row for `claim`'s `trigger` lesson on `board`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key holds another lesson or the
    /// record does not check out.
    pub fn lesson(
        &self,
        board: &str,
        claim: u64,
        trigger: Trigger,
    ) -> Result<Option<Written>, StoreError> {
        let Some(r) = self.lessons.try_get(lessons::key(board, claim, trigger))? else {
            return Ok(None);
        };
        if !r.is(board, claim, trigger) {
            return Err(StoreError::Corrupt(
                "lesson key holds another lesson".to_owned(),
            ));
        }
        r.into_row().map(Some)
    }

    /// Save `row` as `board`'s lesson row: pending before any request byte
    /// is sent, then unsent or written. A written row never changes.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key holds another lesson, or `row`
    /// would change a written lesson; [`StoreError::Engine`] when
    /// the write fails.
    pub fn save_lesson(&mut self, board: &str, row: &Written) -> Result<(), StoreError> {
        let existing = self
            .lessons
            .try_get(lessons::key(board, row.claim, row.trigger))?;
        if let Some(r) = &existing {
            if !r.is(board, row.claim, row.trigger) {
                return Err(StoreError::Corrupt(
                    "lesson key holds another lesson".to_owned(),
                ));
            }
            let old = r.clone().into_row()?;
            if matches!(old.sent, Sent::Written(_)) && old.sent != row.sent {
                return Err(StoreError::Corrupt(
                    "a written lesson cannot change".to_owned(),
                ));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = LessonRecord::new(board, row, revision);
        let written = if existing.is_none() {
            self.lessons.insert(record).map_err(engine_error)
        } else {
            self.lessons.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// The `settlement_seen` stamp of `board`'s settlement `s` names
    /// (claim, epoch and rev; its times are ignored).
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key holds another settlement or the
    /// record does not check out; [`StoreError::Engine`] when the table, opened
    /// here on first use, can't be.
    pub fn settlement_seen(&mut self, board: &str, s: &Seen) -> Result<Option<Seen>, StoreError> {
        let Some(r) = self
            .settlement_table()?
            .try_get(settlements::key(board, s.claim, s.epoch, s.rev))?
        else {
            return Ok(None);
        };
        if !r.is(board, s) {
            return Err(StoreError::Corrupt(
                "settlement stamp key holds another settlement".to_owned(),
            ));
        }
        r.into_seen().map(Some)
    }

    /// Save `s` as `board`'s stamp for its settlement. A stamp is insert
    /// only: a saved one may gain its horizon (rev and time) once, and nothing else
    /// about it changes.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key holds another settlement or `s`
    /// would change a saved stamp; [`StoreError::Engine`] when the write
    /// fails.
    pub fn save_settlement_seen(&mut self, board: &str, s: &Seen) -> Result<(), StoreError> {
        let table = self.settlement_table()?;
        let existing = table.try_get(settlements::key(board, s.claim, s.epoch, s.rev))?;
        if let Some(r) = &existing {
            if !r.is(board, s) {
                return Err(StoreError::Corrupt(
                    "settlement stamp key holds another settlement".to_owned(),
                ));
            }
            let old = r.clone().into_seen()?;
            let gains_horizon = old.horizon_rev.is_none()
                && Seen {
                    horizon_rev: None,
                    horizon_ms: None,
                    ..*s
                } == old;
            if old == *s {
                return Ok(());
            }
            if !gains_horizon {
                return Err(StoreError::Corrupt(
                    "a settlement stamp cannot change".to_owned(),
                ));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = SettlementSeenRecord::new(board, s, revision);
        let written = if existing.is_none() {
            table.insert(record).map_err(engine_error)
        } else {
            table.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }

    /// The `settlement_seen` table, opened or created on first use under the
    /// store's lock.
    fn settlement_table(&mut self) -> Result<&mut Table<SettlementSeenRecord>, StoreError> {
        let table = match self.settlements.take() {
            Some(table) => table,
            None => {
                let path = self.dir.join(SETTLEMENTS_FILE);
                open_table(&path)?
            }
        };
        Ok(self.settlements.insert(table))
    }

    /// Every blind review job saved for `board`, sorted by lens, claim,
    /// epoch and kind.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when a record does not check out.
    pub fn lens_reviews(&self, board: &str) -> Result<Vec<Review>, StoreError> {
        let mut records = Vec::new();
        self.lens_records.for_each_overlaid(&mut |r| {
            records.push(r);
            Ok(())
        })?;
        reviews(records, board)
    }

    /// [`Store::lens_reviews`] for the store in `dir`, read without writing
    /// a record: it takes the directory's existing lock, making no lock
    /// file, and reads the lens record table as [`Store::open`] would
    /// recover it. The engine's housekeeping may still write the table's
    /// recovery hint on close (#1354 plan §3.3).
    ///
    /// # Errors
    ///
    /// [`StoreError::Missing`] when `dir` has no lock or lens record file;
    /// [`StoreError::Locked`] when another process holds `dir`;
    /// [`StoreError::Lock`] when the lock cannot be opened;
    /// [`StoreError::Engine`] or [`StoreError::Corrupt`] when the table
    /// cannot be read.
    pub fn read_lens_reviews(dir: &Path, board: &str) -> Result<Vec<Review>, StoreError> {
        let records = read_table::<LensRecordRecord>(dir, LENS_RECORDS_FILE)?
            .ok_or_else(|| StoreError::Missing(dir.join(LENS_RECORDS_FILE)))?;
        reviews(records, board)
    }

    /// [`Store::load_meter`] for the store in `dir`, read without writing a
    /// record, as [`Store::read_lens_reviews`]. `None` when no meter was
    /// saved under `experiment`, or the store has no meter table yet.
    ///
    /// # Errors
    ///
    /// As [`Store::read_lens_reviews`], without the missing table.
    pub fn read_meter(dir: &Path, experiment: &str) -> Result<Option<Snapshot>, StoreError> {
        let records = read_table::<MeterRecord>(dir, METERS_FILE)?.unwrap_or_default();
        let id = meters::key(experiment);
        records
            .into_iter()
            .find(|r| r.id() == id)
            .map(|r| r.into_snapshot(experiment))
            .transpose()
    }

    /// [`Store::load_taints`] for the store in `dir`, read without writing a
    /// record, as [`Store::read_lens_reviews`]; empty when none was saved.
    ///
    /// # Errors
    ///
    /// As [`Store::read_lens_reviews`], without the missing table.
    pub fn read_taints(dir: &Path, task: &str) -> Result<Taints, StoreError> {
        let records = read_table::<TaintRecord>(dir, TAINTS_FILE)?.unwrap_or_default();
        let id = taints::key(task);
        records
            .into_iter()
            .find(|r| r.id() == id)
            .map_or(Ok(Taints::default()), |r| r.into_taints(task))
    }

    /// BBP task `task`'s taint table; empty when none was saved.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the record under its key names another
    /// task or an unknown class.
    pub fn load_taints(&self, task: &str) -> Result<Taints, StoreError> {
        self.taints
            .try_get(taints::key(task))?
            .map_or(Ok(Taints::default()), |r| r.into_taints(task))
    }

    /// Save `taints` as task `task`'s table. Only ever grows: the caller
    /// loads, raises and saves under the store's lock.
    ///
    /// # Errors
    ///
    /// [`StoreError::Corrupt`] when the key already holds another task's
    /// table; [`StoreError::Engine`] when the write fails.
    pub fn save_taints(&mut self, task: &str, taints: &Taints) -> Result<(), StoreError> {
        let existing = self.taints.try_get(taints::key(task))?;
        if let Some(r) = &existing {
            if r.task != task {
                return Err(StoreError::Corrupt(format!(
                    "taint key for {task:?} holds {:?}",
                    r.task
                )));
            }
        }
        let revision = existing.as_ref().map_or(0, |r| r.revision as u64) + 1;
        let record = TaintRecord::new(task, taints, revision);
        let written = if existing.is_none() {
            self.taints.insert(record).map_err(engine_error)
        } else {
            self.taints.replace(record).map_err(engine_error)
        };
        written.map_err(StoreError::Engine)
    }
}

/// Fold the engine's typed write errors into its one durability error;
/// the id-shaped variants cannot happen after `revision` chose the path.
fn engine_error<E: fmt::Display>(e: E) -> DurabilityError {
    DurabilityError::Engine(e.to_string())
}

/// `row` saved over the job's stored row `old` (D92 write-ahead):
///
/// - A job rerun after a crash posts again: every item it posted is kept.
/// - A lost post stays unknown: `unsure` never clears.
/// - A write-ahead over a row still `pending` follows an attempt that
///   crashed or failed its save after it may have posted: unsure.
/// - The save after the posts clears `pending`.
fn merge(mut old: Review, row: &Review) -> Review {
    for m in &row.items {
        if !old.items.contains(m) {
            old.items.push(*m);
        }
    }
    old.unsure |= row.unsure || (row.pending && old.pending);
    old.pending = row.pending;
    old
}

/// One orch-store table on the engine's segment layout (#1354 slice 3).
type Table<R> = SegmentStore<R, ById, Revision>;

/// Bounds every orch-store record type meets.
pub(crate) trait OrchRecord:
    IndexedField<ById, Id = i64>
    + ScannableField<Revision, ScanValue = i64>
    + SchemaTag
    + Clone
    + serde::Serialize
    + serde::de::DeserializeOwned
{
}

impl<R> OrchRecord for R where
    R: IndexedField<ById, Id = i64>
        + ScannableField<Revision, ScanValue = i64>
        + SchemaTag
        + Clone
        + serde::Serialize
        + serde::de::DeserializeOwned
{
}

/// Open the table at `path`, or create it when it has no file yet. The
/// caller holds the directory's lock and has run [`refuse_map_layout`].
fn open_table<R: OrchRecord>(path: &Path) -> Result<Table<R>, StoreError> {
    let opened = if path.exists() {
        Table::open_segments(path, HeapOptions::default())
    } else {
        Table::create_segments(path, HeapOptions::default())
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    opened.map_err(|e| layout_error(dir, e))
}

/// The engine's `NeedsMigration` for a table of `dir` as
/// [`StoreError::NeedsMigration`] for the directory.
fn layout_error(dir: &Path, e: DurabilityError) -> StoreError {
    match e {
        DurabilityError::NeedsMigration { .. } => StoreError::NeedsMigration(dir.to_path_buf()),
        e => StoreError::Engine(e),
    }
}

/// Refuse `dir` while any table, or the v1 `assignments.mmap`, is still on
/// the map layout, before anything is opened or created: an old-layout or
/// mixed directory is migrated with `rusty_orch store migrate`, never
/// opened or converted in place (paged-records design §11).
fn refuse_map_layout(dir: &Path) -> Result<(), StoreError> {
    let old = dir.join(LEGACY_ASSIGNMENTS_FILE).exists()
        || migrate::table_files().any(|file| blob_path(&dir.join(file)).exists());
    if old {
        return Err(StoreError::NeedsMigration(dir.to_path_buf()));
    }
    Ok(())
}

/// Refuse `dir` while it holds a `migrating` marker (#1354). Called with
/// the directory's lock held, so a migration cannot start or finish
/// between the check and the open.
fn refuse_migrating(dir: &Path) -> Result<(), StoreError> {
    if dir.join(MIGRATING_FILE).exists() {
        return Err(StoreError::Migrating(dir.to_path_buf()));
    }
    Ok(())
}

/// Every saved record of the table `file` in the store at `dir`, read under
/// the directory's existing lock and recovered as [`Store::open`] would;
/// `None` when the table file doesn't exist. It writes no record: the
/// engine's own housekeeping (the table's `<file>.lock`, torn-tail recovery,
/// the active segment's hint on close) is all it changes. A table
/// [`Store::open`] would refuse fails here too.
fn read_table<R: OrchRecord>(dir: &Path, file: &str) -> Result<Option<Vec<R>>, StoreError> {
    let _lock = DirLock::acquire_existing(dir, LOCK_FILE).map_err(|e| match e {
        DirLockError::Io(path, e) if e.kind() == std::io::ErrorKind::NotFound => {
            StoreError::Missing(path)
        }
        e => e.into(),
    })?;
    refuse_migrating(dir)?;
    refuse_map_layout(dir)?;
    let path = dir.join(file);
    if !path.is_file() {
        return Ok(None);
    }
    let table = Table::<R>::open_segments(&path, HeapOptions::default())
        .map_err(|e| layout_error(dir, e))?;
    let mut records = Vec::new();
    table.for_each_overlaid(&mut |r| {
        records.push(r);
        Ok(())
    })?;
    table.close()?;
    Ok(Some(records))
}

/// Every blind review job in `records` saved for `board`, sorted by lens,
/// claim, epoch and kind.
fn reviews(
    records: impl IntoIterator<Item = LensRecordRecord>,
    board: &str,
) -> Result<Vec<Review>, StoreError> {
    let mut rows = Vec::new();
    for record in records {
        if record.board() == board {
            rows.push(record.into_row()?);
        }
    }
    rows.sort_by(|a, b| {
        (&a.lens, a.claim, a.epoch, a.look_harder).cmp(&(&b.lens, b.claim, b.epoch, b.look_harder))
    });
    Ok(rows)
}
