//! A snapshot survives a reopen, every lifecycle and entry shape round
//! trips, and the store refuses what it should.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use orch_core::board::{Author, Board, Confidence, EntryKind, NewEntry, Verdict};
use orch_core::task::{AgentId, Plan, Role, TaskSpec};
use orch_core::{EntryId, GoalId, Ref, TaskId, Text};
use orch_dispatch::Ledger;
use orch_store::{fingerprint, GoalState, Store, StoreError};
use rusty_multimodal_db_engine::test_support::fresh_temp_dir;
use rusty_multimodal_db_engine::test_support::{arm_fault, Fault};

const CODEX: AgentId = AgentId::from_static("codex");
const LOCAL: AgentId = AgentId::from_static("local");

fn dir(label: &str) -> PathBuf {
    fresh_temp_dir(&format!("orch_store_{label}")).expect("temp dir")
}

fn text(s: &str) -> Text {
    Text::new(s).expect("non-blank")
}

fn spec(role: Role, depends_on: &[u64]) -> TaskSpec {
    TaskSpec {
        role,
        instruction: text("do it"),
        acceptance: vec![text("done")],
        refs: vec![
            Ref::Path(text("src/lib.rs")),
            Ref::Commit(text("abc123")),
            Ref::Url(text("https://example.invalid")),
        ],
        depends_on: depends_on.iter().map(|d| TaskId::from_raw(*d)).collect(),
        max_calls: NonZeroU32::new(3).expect("non-zero"),
    }
}

fn entry(task: Option<u64>, author: Author, kind: EntryKind, refs: Vec<Ref>) -> NewEntry {
    NewEntry {
        task: task.map(TaskId::from_raw),
        author,
        kind,
        body: text("body"),
        refs,
        supersedes: None,
    }
}

/// Every `TaskState` and every `EntryKind`, plus a supersession, on one
/// goal, built the way the dispatcher would build them.
fn full_state() -> GoalState {
    let goal = GoalId::from_raw(1);
    let mut plan = Plan::new(goal);
    let t1 = plan.add(spec(Role::Research, &[])).expect("add");
    let t2 = plan.add(spec(Role::Design, &[1])).expect("add");
    let t3 = plan.add(spec(Role::Triage, &[])).expect("add");
    let t4 = plan.add(spec(Role::Implement, &[])).expect("add");
    let t5 = plan
        .add(spec(Role::Review { target: t1 }, &[]))
        .expect("add");
    let _t6 = plan.add(spec(Role::Research, &[])).expect("add");

    let mut board = Board::new(goal);
    let codex = Author::Agent(CODEX);
    let e1 = board
        .append(entry(
            Some(1),
            codex,
            EntryKind::Finding {
                confidence: Confidence::Medium,
            },
            vec![],
        ))
        .expect("append");
    let e2 = board
        .append(entry(
            Some(1),
            codex,
            EntryKind::Question,
            vec![Ref::Entry(e1)],
        ))
        .expect("append");
    let e3 = board
        .append(entry(
            None,
            Author::Human,
            EntryKind::Answer { to: e2 },
            vec![],
        ))
        .expect("append");
    let e4 = board
        .append(entry(
            Some(5),
            Author::Agent(LOCAL),
            EntryKind::Review {
                of: t1,
                verdict: Verdict::Approve,
            },
            vec![Ref::Entry(e1)],
        ))
        .expect("append");
    let e5 = board
        .append(entry(
            Some(1),
            codex,
            EntryKind::Decision,
            vec![Ref::Entry(e4)],
        ))
        .expect("append");
    let e6 = board
        .append(entry(Some(1), codex, EntryKind::Assumption, vec![]))
        .expect("append");
    let _e7 = board
        .append(entry(
            Some(1),
            codex,
            EntryKind::Artifact,
            vec![Ref::Path(text("out.md"))],
        ))
        .expect("append");
    let superseding = NewEntry {
        supersedes: Some(e6),
        ..entry(Some(1), codex, EntryKind::Assumption, vec![])
    };
    board.append(superseding).expect("append");
    let _ = (e3, e5);

    plan.start(t1, CODEX).expect("start");
    plan.complete(t1, vec![e1]).expect("complete");
    plan.start(t2, CODEX).expect("start");
    plan.block(t2, e2).expect("block");
    plan.start(t3, LOCAL).expect("start");
    plan.start(t4, CODEX).expect("start");
    plan.fail(t4, text("no adapter")).expect("fail");
    plan.start(t5, LOCAL).expect("start");
    plan.complete(t5, vec![e4]).expect("complete");

    let ledger = Ledger::from_counts(5, [(t1, 1), (t2, 2), (t4, 1), (t5, 1)]);
    GoalState {
        fingerprint: fingerprint("{\"goal\":\"g\"}"),
        plan,
        board,
        ledger,
    }
}

#[test]
fn a_snapshot_round_trips_through_a_reopen() {
    let dir = dir("roundtrip");
    let state = full_state();
    {
        let mut store = Store::open(&dir).expect("open");
        assert_eq!(store.load(state.goal()).expect("load"), None);
        store.save(&state).expect("save");
        assert_eq!(store.revision(state.goal()).expect("revision"), 1);
    }
    let store = Store::open(&dir).expect("reopen");
    let loaded = store.load(state.goal()).expect("load").expect("saved");
    assert_eq!(loaded, state);
    assert_eq!(store.revision(state.goal()).expect("revision"), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn saving_again_replaces_the_snapshot_and_bumps_the_revision() {
    let dir = dir("replace");
    let mut state = full_state();
    let mut store = Store::open(&dir).expect("open");
    store.save(&state).expect("first save");
    let t6 = TaskId::from_raw(6);
    state.plan.start(t6, CODEX).expect("start");
    state.ledger = Ledger::from_counts(6, [(t6, 1)]);
    store.save(&state).expect("second save");
    assert_eq!(store.revision(state.goal()).expect("revision"), 2);
    drop(store);
    let store = Store::open(&dir).expect("reopen");
    let loaded = store.load(state.goal()).expect("load").expect("saved");
    assert_eq!(loaded, state);
    assert_eq!(loaded.ledger.calls(), 6);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn failed_replace_can_recover_new_aggregate_with_previous_revision() {
    let dir = dir("replace_after_log");
    let mut before = full_state();
    let mut store = Store::open(&dir).expect("open");
    store.save(&before).expect("first save");

    let t6 = TaskId::from_raw(6);
    before.plan.start(t6, CODEX).expect("start");
    before
        .board
        .append(entry(
            Some(6),
            Author::Human,
            EntryKind::Artifact,
            vec![Ref::Path(text("recovered.txt"))],
        ))
        .expect("append");
    before.fingerprint = 99;
    before.ledger = Ledger::from_counts(6, [(t6, 1)]);
    arm_fault(Fault::ReplaceAfterLog);
    assert!(matches!(store.save(&before), Err(StoreError::Engine(_))));
    drop(store);

    let store = Store::open(&dir).expect("portable reopen");
    let recovered = store.load(before.goal()).expect("load").expect("record");
    assert_eq!(
        recovered, before,
        "the whole aggregate payload is recovered"
    );
    assert_eq!(
        store.revision(before.goal()).expect("revision"),
        1,
        "the replacement log does not advance the existing scannable slot"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn failed_initial_insert_can_recover_with_a_synthesized_first_revision() {
    let dir = dir("insert_after_log");
    let state = full_state();
    let mut store = Store::open(&dir).expect("open");

    arm_fault(Fault::InsertAfterLog);
    assert!(matches!(store.save(&state), Err(StoreError::Engine(_))));
    drop(store);

    let store = Store::open(&dir).expect("portable reopen");
    let recovered = store.load(state.goal()).expect("load").expect("record");
    assert_eq!(recovered, state, "the durable insert log is recovered");
    assert_eq!(
        store.revision(state.goal()).expect("revision"),
        1,
        "recovery synthesizes the initial scannable slot despite the save error"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn assignments_generations_and_links_survive_a_reopen() {
    use orch_core::factory::{
        Assignment, ExecutionLink, ExecutionState, Factory, FactoryError, Grant, Identity, Lease,
    };
    let dir = dir("assignments");
    let goal = GoalId::from_raw(1);
    let identity = || Identity {
        id: "orch".into(),
        target: "rusty_orch run".into(),
    };
    let grant = |projects: &[&str], delegation_budget, call_budget| Grant {
        projects: projects.iter().map(|p| (*p).into()).collect(),
        delegation_budget,
        call_budget,
        lease: Some(Lease {
            read: vec![format!("/src/{call_budget}")],
            write: vec!["/src".into()],
            expires: Some(100 + u64::from(call_budget)),
        }),
    };
    let mut factory = Factory::default();
    {
        let mut store = Store::open(&dir).expect("open");
        assert_eq!(store.load_factory(goal).expect("load"), Factory::default());
        factory
            .take_over("root", identity(), grant(&["orch"], 1, 4))
            .expect("first holder");
        factory
            .delegate(
                "root",
                1,
                Assignment {
                    id: "worker".into(),
                    generation: 1,
                    identity: identity(),
                    parent: Some("root".into()),
                    grant: grant(&["orch"], 0, 2),
                    active: true,
                },
            )
            .expect("delegate");
        factory
            .initiate_or_adopt(ExecutionLink {
                card: "card".into(),
                execution: "execution".into(),
                goal: "goal".into(),
                bbp_task: "bbp".into(),
                attempt: "attempt".into(),
                assignment: "root".into(),
                generation: 1,
                state: ExecutionState::Running,
            })
            .expect("link");
        store.save_factory(goal, &factory).expect("save");
        factory
            .take_over("root", identity(), grant(&["orch"], 1, 4))
            .expect("second holder");
        store.save_factory(goal, &factory).expect("save again");
    }
    let store = Store::open(&dir).expect("reopen");
    let loaded = store.load_factory(goal).expect("load");
    assert_eq!(loaded, factory);
    assert_eq!(loaded.authorize("root", 2), Ok(()));
    assert_eq!(
        loaded.authorize("worker", 1),
        Err(FactoryError::StaleGeneration)
    );
    assert_eq!(
        store.load_factory(GoalId::from_raw(2)).expect("other goal"),
        Factory::default()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_directory_is_held_by_one_process_at_a_time() {
    let dir = dir("lock");
    let first = Store::open(&dir).expect("open");
    match Store::open(&dir) {
        Err(StoreError::Locked(held)) => assert_eq!(held, dir),
        Err(other) => panic!("expected Locked, got {other}"),
        Ok(_) => panic!("a second open succeeded"),
    }
    drop(first);
    Store::open(&dir).expect("reopens once released");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_plan_and_board_for_different_goals_are_refused() {
    let dir = dir("mismatch");
    let mut store = Store::open(&dir).expect("open");
    let state = GoalState {
        fingerprint: 0,
        plan: Plan::new(GoalId::from_raw(1)),
        board: Board::new(GoalId::from_raw(2)),
        ledger: Ledger::new(),
    };
    match store.save(&state) {
        Err(StoreError::GoalMismatch { plan, board }) => {
            assert_eq!((plan.get(), board.get()), (1, 2));
        }
        other => panic!("expected GoalMismatch, got {other:?}"),
    }
    assert_eq!(store.revision(GoalId::from_raw(1)).expect("revision"), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn goals_are_kept_apart_by_id() {
    let dir = dir("two_goals");
    let mut store = Store::open(&dir).expect("open");
    let one = full_state();
    let two = GoalState {
        fingerprint: 7,
        plan: Plan::new(GoalId::from_raw(2)),
        board: Board::new(GoalId::from_raw(2)),
        ledger: Ledger::new(),
    };
    store.save(&one).expect("save one");
    store.save(&two).expect("save two");
    assert_eq!(store.load(GoalId::from_raw(2)).expect("load"), Some(two));
    assert_eq!(store.load(GoalId::from_raw(1)).expect("load"), Some(one));
    assert_eq!(store.load(GoalId::from_raw(3)).expect("load"), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_fingerprint_follows_the_text() {
    assert_eq!(fingerprint("a"), fingerprint("a"));
    assert_ne!(fingerprint("a"), fingerprint("a "));
    let _ = EntryId::from_raw(1);
}

#[test]
fn hosted_handle_gate_fence_and_charge_survive_a_store_reopen() {
    use orch_core::goal::{Goal, GoalDraft, StopRule};
    use orch_dispatch::{
        fake::{FakeAgent, FakeHost},
        Dispatcher, GateContext, Outcome, Progress, Routing, RoutingConfig,
    };
    let dir = dir("hosted");
    let goal = Goal::try_from(GoalDraft {
        outcome: Some("ship".into()),
        done_when: vec!["tests pass".into()],
        out_of_scope: Some(vec![]),
        max_calls: Some(1),
        wall_clock_secs: Some(60),
        stop: Some(StopRule::Checkpoint),
        ..GoalDraft::default()
    })
    .unwrap();
    let mut plan = Plan::new(GoalId::from_raw(1));
    let id = plan.add(spec(Role::Implement, &[])).unwrap();
    let mut board = Board::new(plan.goal());
    let mut ledger = Ledger::new();
    let host = FakeHost::default();
    host.0
        .borrow_mut()
        .progress
        .push_back(Ok(Progress::Gate(GateContext {
            prompt: text("approve-plan art:2"),
            rev: 42,
            ids: vec![text("art:2")],
        })));
    let route = Routing::try_from(RoutingConfig {
        research: CODEX,
        design: CODEX,
        implement: CODEX,
        triage: LOCAL,
        reviewers: vec![LOCAL, CODEX],
    })
    .unwrap();
    let make = || {
        Dispatcher::new(route.clone(), FakeAgent::new([])).with_host(
            host.clone(),
            orch_dispatch::Fence {
                assignment: text("goal-orchestrator"),
                generation: 1,
                holder: text("test"),
                lease: None,
            },
        )
    };
    let mut dispatcher = make();
    assert_eq!(
        dispatcher.run(&goal, &mut plan, &mut board, &mut ledger),
        Ok(Outcome::Blocked(vec![id]))
    );
    let original = GoalState {
        fingerprint: 42,
        plan,
        board,
        ledger,
    };
    {
        let mut store = Store::open(&dir).unwrap();
        store.save(&original).unwrap();
    }
    drop(dispatcher);
    let mut loaded = Store::open(&dir)
        .unwrap()
        .load(GoalId::from_raw(1))
        .unwrap()
        .unwrap();
    assert_eq!(loaded, original);
    let question = loaded.board.open_questions()[0].content();
    assert!(question.refs.contains(&Ref::Url(text("host:rev:42"))));
    assert_eq!(loaded.ledger.calls(), 1);
    let mut dispatcher = make();
    assert_eq!(
        dispatcher.run(
            &goal,
            &mut loaded.plan,
            &mut loaded.board,
            &mut loaded.ledger
        ),
        Ok(Outcome::Blocked(vec![id]))
    );
    assert_eq!(host.0.borrow().opens, 1);
    assert_eq!(loaded.ledger.calls(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

mod meters {
    use orch_lens::meter::{Ceilings, Meter, Snapshot};
    use orch_store::{Store, StoreError};

    use super::dir;

    const CEIL: Ceilings = Ceilings {
        experiment: 100,
        task: 50,
        task_calls: 10,
    };

    fn snapshot() -> Snapshot {
        let mut m = Meter::new(CEIL, 3);
        let t = m.reserve("task-1", 4).expect("room");
        m.settle(t, 2);
        let _held = m.reserve("task-1", 5).expect("room");
        m.snapshot()
    }

    #[test]
    fn a_meter_is_read_without_changing_the_store() {
        let d = dir("meter_read_only");
        Store::open(&d).expect("make");
        assert_eq!(Store::read_meter(&d, "dedup").expect("no table"), None);
        let snap = snapshot();
        Store::open(&d)
            .and_then(|mut s| s.save_meter("dedup", &snap))
            .expect("saved");
        let before = super::lens_records::files(&d);
        let read = Store::read_meter(&d, "dedup")
            .expect("read")
            .expect("saved");
        assert_eq!(read.tasks, snap.tasks);
        assert_eq!(Store::read_meter(&d, "other").expect("read"), None);
        assert_eq!(
            super::lens_records::files(&d),
            before,
            "the read changed nothing"
        );
    }

    #[test]
    fn a_meter_survives_reopening_and_restores_held_reservations_as_spent() {
        let d = dir("meter_reopen");
        let snap = snapshot();
        {
            let mut s = Store::open(&d).expect("open");
            assert_eq!(s.load_meter("dedup").expect("load"), None);
            s.save_meter("dedup", &snap).expect("save");
        }
        let s = Store::open(&d).expect("reopen");
        let loaded = s.load_meter("dedup").expect("load").expect("saved");
        assert_eq!(loaded, snap);
        let m = Meter::restore(CEIL, &loaded);
        assert_eq!((m.task_spent("task-1"), m.calls("task-1")), (2 + 5, 2));
        assert_eq!(m.reserved(), 0);
        assert_eq!(s.load_meter("other").expect("load"), None, "per experiment");
    }

    #[test]
    fn a_later_save_replaces_the_meter() {
        let d = dir("meter_replace");
        let mut s = Store::open(&d).expect("open");
        s.save_meter("dedup", &snapshot()).expect("first");
        let mut m = Meter::restore(CEIL, &snapshot());
        let t = m.reserve("task-2", 1).expect("room");
        m.settle(t, 1);
        s.save_meter("dedup", &m.snapshot()).expect("second");
        let loaded = s.load_meter("dedup").expect("load").expect("saved");
        assert_eq!(loaded, m.snapshot());
    }

    #[test]
    fn a_meter_listing_a_task_twice_is_refused() {
        let d = dir("meter_dupe");
        let mut s = Store::open(&d).expect("open");
        let bad = Snapshot {
            experiment_spent: 0,
            tasks: vec![("t".to_owned(), 1, 1), ("t".to_owned(), 2, 2)],
            reserved: Vec::new(),
        };
        s.save_meter("dedup", &bad).expect("save");
        assert!(matches!(s.load_meter("dedup"), Err(StoreError::Corrupt(_))));
    }
}

mod lens_states {
    use orch_lens::saved::{Saved, SavedPass, SavedProgress, SavedQuestion};
    use orch_store::Store;

    use super::dir;

    fn saved() -> Saved {
        Saved {
            progress: vec![SavedProgress {
                lens: "adversary".to_owned(),
                claim: 7,
                blind: Some(SavedPass {
                    provider: "claude".to_owned(),
                    posted: 1,
                    found_counter: true,
                }),
                look_harder: None,
                foreign_seen: 2,
                epoch: 1,
            }],
            questions: vec![SavedQuestion {
                claim: 3,
                used: vec!["codex".to_owned()],
                settled: vec![0],
                tried: vec![(None, vec!["local".to_owned()])],
                rebel_landed: false,
                rebel_failures: 1,
                attacks: vec![(11, 1, 2)],
            }],
            revisions: vec![(3, vec![10, 12], true)],
        }
    }

    #[test]
    fn revision_state_is_kept_beside_the_memory_and_cleared_with_it() {
        let d = dir("lens_state_revisions");
        let mut s = Store::open(&d).expect("open");
        s.save_lens_state("task-1", &saved()).expect("save");
        s.save_lens_state("task-2", &saved()).expect("save other");
        let mut none = saved();
        none.revisions.clear();
        s.save_lens_state("task-1", &none).expect("clear");
        assert_eq!(s.load_lens_state("task-1").expect("load"), Some(none));
        assert_eq!(s.load_lens_state("task-2").expect("load"), Some(saved()));
    }

    #[test]
    fn a_boards_runner_memory_survives_reopening() {
        let d = dir("lens_state_reopen");
        {
            let mut s = Store::open(&d).expect("open");
            assert_eq!(s.load_lens_state("task-1").expect("load"), None);
            s.save_lens_state("task-1", &saved()).expect("save");
        }
        let s = Store::open(&d).expect("reopen");
        assert_eq!(s.load_lens_state("task-1").expect("load"), Some(saved()));
        assert_eq!(
            s.load_lens_state("task-2").expect("load"),
            None,
            "per board"
        );
    }

    #[test]
    fn a_later_save_replaces_the_memory() {
        let d = dir("lens_state_replace");
        let mut s = Store::open(&d).expect("open");
        s.save_lens_state("task-1", &saved()).expect("first");
        s.save_lens_state("task-1", &Saved::default())
            .expect("second");
        assert_eq!(
            s.load_lens_state("task-1").expect("load"),
            Some(Saved::default())
        );
    }

    #[test]
    fn the_memory_and_a_meter_of_the_same_name_are_kept_apart() {
        let d = dir("lens_state_meter");
        let mut s = Store::open(&d).expect("open");
        s.save_lens_state("dedup", &saved()).expect("save");
        assert!(matches!(s.load_meter("dedup"), Ok(None)));
        assert_eq!(s.load_lens_state("dedup").expect("load"), Some(saved()));
    }
}

mod probes {
    use orch_lens::alien::{judge, summarize, Bar, HuntRow, Outcome, ProbeRow};
    use orch_store::Store;

    use super::dir;

    fn row(task: &str, claim: u64, site: &str, outcome: Outcome) -> ProbeRow {
        ProbeRow {
            task: task.to_owned(),
            claim,
            candidate: 9,
            site: site.to_owned(),
            mechanism: "rs-path".to_owned(),
            novel: true,
            outcome,
            runs: 2,
            probe_sha256: "ab".repeat(32),
        }
    }

    #[test]
    fn probe_rows_survive_reopening_sorted_and_filtered_by_task() {
        let d = dir("probe_reopen");
        let rows = [
            row("t2", 1, "a::f", Outcome::Pass),
            row("t1", 7, "b::g", Outcome::Regression),
            row("t1", 3, "a::f", Outcome::PreExisting),
        ];
        {
            let mut s = Store::open(&d).expect("open");
            assert!(s.probes(None).expect("empty").is_empty());
            for r in &rows {
                s.save_probe(r).expect("save");
            }
        }
        let s = Store::open(&d).expect("reopen");
        assert_eq!(
            s.probes(None).expect("all"),
            [rows[2].clone(), rows[1].clone(), rows[0].clone()]
        );
        assert_eq!(s.probes(Some("t2")).expect("t2"), [rows[0].clone()]);
        assert!(s.probes(Some("t3")).expect("none").is_empty());
    }

    #[test]
    fn saving_the_same_probe_again_replaces_it() {
        let d = dir("probe_replace");
        let mut s = Store::open(&d).expect("open");
        s.save_probe(&row("t", 1, "a::f", Outcome::Error))
            .expect("first");
        let fixed = row("t", 1, "a::f", Outcome::Regression);
        s.save_probe(&fixed).expect("second");
        assert_eq!(s.probes(None).expect("load"), [fixed]);
    }

    fn hunt(task: &str, claim: u64, probes: u32) -> HuntRow {
        HuntRow {
            task: task.to_owned(),
            claim,
            candidate: 9,
            suspects: 4,
            probes,
            tokens: 500,
            cost: 0,
            started: 100 + claim,
        }
    }

    #[test]
    fn twenty_zero_probe_hunts_survive_reopening_and_are_judged() {
        let d = dir("hunt_zero");
        {
            let mut s = Store::open(&d).expect("open");
            for c in 0..20 {
                s.save_hunt(&hunt("t", c, 0)).expect("save");
            }
            s.save_hunt(&hunt("t", 0, 0)).expect("save again");
        }
        let s = Store::open(&d).expect("reopen");
        let hunts = s.hunts(None).expect("hunts");
        assert_eq!(hunts.len(), 20, "idempotent: one row per hunt");
        let summary = summarize(&hunts, &s.probes(None).expect("probes"));
        assert_eq!((summary.hunts, summary.probes), (20, 0));
        assert_eq!(judge(&hunts, &[], None), Bar::RateNotMet);
        assert_eq!(hunts[0].started, 100, "start time survives reopening");
    }

    #[test]
    fn a_mixed_cohort_counts_each_hunt_once() {
        let d = dir("hunt_mixed");
        let mut s = Store::open(&d).expect("open");
        s.save_hunt(&hunt("t", 1, 1)).expect("hunt with a probe");
        s.save_hunt(&hunt("t", 2, 0)).expect("hunt without");
        s.save_hunt(&hunt("u", 1, 0)).expect("other task");
        s.save_probe(&row("t", 1, "a::f", Outcome::Regression))
            .expect("probe");
        let all = summarize(&s.hunts(None).expect("h"), &s.probes(None).expect("p"));
        assert_eq!((all.hunts, all.probes, all.regressions), (3, 1, 1));
        let t = summarize(
            &s.hunts(Some("t")).expect("h"),
            &s.probes(Some("t")).expect("p"),
        );
        assert_eq!((t.hunts, t.probes, t.tokens), (2, 1, 1_000));
    }
}

mod taints {
    use orch_lens::taint::Taints;
    use orch_lens::DataClass::{Internal, Sensitive};
    use orch_store::Store;

    use super::dir;

    #[test]
    fn a_taint_table_survives_reopening_per_task() {
        let d = dir("taint_reopen");
        let first = Taints::from_entries([(3, Internal), (9, Sensitive)]);
        let t = Taints::from_entries([(3, Sensitive), (3, Internal), (9, Sensitive)]);
        {
            let mut s = Store::open(&d).expect("open");
            assert_eq!(s.load_taints("T").expect("load"), Taints::default());
            s.save_taints("T", &first).expect("save");
            s.save_taints("T", &t).expect("save again");
        }
        let s = Store::open(&d).expect("reopen");
        assert_eq!(s.load_taints("T").expect("load"), t);
        assert_eq!(s.load_taints("U").expect("load"), Taints::default());
    }

    #[test]
    fn a_taint_table_is_read_without_changing_the_store() {
        let d = dir("taint_read_only");
        assert!(Store::read_taints(&d, "T").is_err(), "no store, no lock");
        let t = Taints::from_entries([(3, Sensitive)]);
        Store::open(&d)
            .and_then(|mut s| s.save_taints("T", &t))
            .expect("saved");
        let before = super::lens_records::files(&d);
        assert_eq!(Store::read_taints(&d, "T").expect("read"), t);
        assert_eq!(
            Store::read_taints(&d, "U").expect("read"),
            Taints::default()
        );
        assert_eq!(
            super::lens_records::files(&d),
            before,
            "the read changed nothing"
        );
    }
}

mod watch {
    use orch_store::{PendingPost, Store, WatchFinding, WatchSlot};

    use super::dir;

    fn row(key: &str, claim: u64, pending: Option<&str>) -> WatchSlot {
        WatchSlot {
            posted: Some(WatchFinding {
                key: key.to_owned(),
                claim,
            }),
            pending: pending.map(|k| PendingPost {
                key: k.to_owned(),
                post: format!("{{\"op\":\"{k}\"}}"),
            }),
        }
    }

    #[test]
    fn a_watch_slot_survives_reopening_and_is_per_app_and_slot() {
        let d = dir("watch_reopen");
        {
            let mut s = Store::open(&d).expect("open");
            let empty = s.watch_slot("demo", "updates").expect("load");
            assert_eq!(empty, WatchSlot::default());
            let pending = row("updates:aa", 3, Some("updates:bb"));
            s.save_watch_slot("demo", "updates", &pending)
                .expect("save");
        }
        let mut s = Store::open(&d).expect("reopen");
        let got = s.watch_slot("demo", "updates").expect("load");
        assert_eq!(got, row("updates:aa", 3, Some("updates:bb")));
        assert_eq!(
            s.watch_slot("other", "updates").expect("load"),
            WatchSlot::default()
        );
        let tool = s.watch_slot("demo", "toolchain:rust").expect("load");
        assert_eq!(tool, WatchSlot::default());
        s.save_watch_slot("demo", "updates", &row("updates:bb", 7, None))
            .expect("replace");
        let got = s.watch_slot("demo", "updates").expect("load");
        assert_eq!(got, row("updates:bb", 7, None), "a later save replaces it");
    }
}

mod lens_records {
    use super::*;
    use orch_lens::record::{MsgId, Review};

    fn review(lens: &str, claim: u64, look_harder: bool, items: &[u64]) -> Review {
        Review {
            lens: lens.to_owned(),
            claim: MsgId(claim),
            epoch: 0,
            look_harder,
            items: items.iter().copied().map(MsgId).collect(),
            unsure: false,
            pending: false,
        }
    }

    fn ahead(lens: &str, claim: u64) -> Review {
        Review {
            pending: true,
            ..review(lens, claim, false, &[])
        }
    }

    #[test]
    fn lens_reviews_survive_reopening_per_board_and_replace_the_same_job() {
        let d = dir("lens_records_reopen");
        {
            let mut s = Store::open(&d).expect("open");
            assert!(s.lens_reviews("b1").expect("load").is_empty());
            s.save_lens_review("b1", &review("sec", 7, false, &[]))
                .expect("save");
            s.save_lens_review("b1", &review("ops", 7, false, &[11]))
                .expect("save");
            s.save_lens_review("b1", &review("sec", 7, true, &[12]))
                .expect("save");
            s.save_lens_review("b2", &review("sec", 7, false, &[13]))
                .expect("save");
        }
        let mut s = Store::open(&d).expect("reopen");
        // Asked again after a refused reply: the job's row gains the post.
        s.save_lens_review("b1", &review("sec", 7, false, &[14]))
            .expect("replace");
        assert_eq!(
            s.lens_reviews("b1").expect("load"),
            [
                review("ops", 7, false, &[11]),
                review("sec", 7, false, &[14]),
                review("sec", 7, true, &[12]),
            ]
        );
        assert_eq!(
            s.lens_reviews("b2").expect("load"),
            [review("sec", 7, false, &[13])]
        );
    }

    /// The row was saved but the scheduler state wasn't, so after a restart
    /// the job ran again and posted anew: the reopened store holds the job
    /// once, with every item it posted.
    #[test]
    fn a_job_rerun_after_a_crash_keeps_every_item_once() {
        let d = dir("lens_records_rerun");
        {
            let mut s = Store::open(&d).expect("open");
            s.save_lens_review("b1", &review("sec", 7, false, &[11, 12]))
                .expect("save");
        }
        {
            let mut s = Store::open(&d).expect("reopen");
            s.save_lens_review("b1", &review("sec", 7, false, &[12, 15]))
                .expect("save again");
            s.save_lens_review("b1", &review("sec", 7, false, &[]))
                .expect("save empty");
        }
        let s = Store::open(&d).expect("reopen");
        assert_eq!(
            s.lens_reviews("b1").expect("load"),
            [review("sec", 7, false, &[11, 12, 15])]
        );
    }

    /// A lost post may have landed: once a save says so, the job stays
    /// unsure through every later save and reopen.
    #[test]
    fn a_lost_post_keeps_the_job_unsure() {
        let d = dir("lens_records_unsure");
        {
            let mut s = Store::open(&d).expect("open");
            let lost = Review {
                unsure: true,
                ..review("sec", 7, false, &[11])
            };
            s.save_lens_review("b1", &lost).expect("save");
            s.save_lens_review("b1", &review("sec", 7, false, &[16]))
                .expect("retry");
        }
        let s = Store::open(&d).expect("reopen");
        let want = Review {
            unsure: true,
            ..review("sec", 7, false, &[11, 16])
        };
        assert_eq!(s.lens_reviews("b1").expect("load"), [want]);
    }

    /// The read-only reader makes nothing: it refuses a directory with no
    /// store or no lens record table, and reads one that has them.
    #[test]
    fn lens_reviews_are_read_without_making_a_store() {
        let d = dir("lens_records_read_only");
        let missing = |file: &str| format!("{} does not exist", d.join(file).display());
        let err = Store::read_lens_reviews(&d, "b1").expect_err("no store");
        assert_eq!(err.to_string(), missing("lock"));
        assert_eq!(
            std::fs::read_dir(&d).expect("ls").count(),
            0,
            "nothing made"
        );
        Store::open(&d)
            .and_then(|mut s| s.save_lens_review("b1", &review("sec", 7, false, &[11])))
            .expect("saved");
        std::fs::remove_file(d.join("lens-records.mmap")).expect("rm");
        let before = files(&d);
        let err = Store::read_lens_reviews(&d, "b1").expect_err("no table");
        assert_eq!(err.to_string(), missing("lens-records.mmap"));
        assert_eq!(files(&d), before, "nothing made");
    }

    /// The read returns an insert and a replacement that turned a pending
    /// row unsure, and leaves every file but the recovery hints byte for
    /// byte as it was: it writes no record.
    #[test]
    fn lens_reviews_read_sees_every_saved_row_and_writes_no_record() {
        let d = dir("lens_records_read_log");
        Store::open(&d)
            .expect("make")
            .save_lens_review("b1", &ahead("ops", 7))
            .expect("first");
        {
            let mut s = Store::open(&d).expect("open");
            s.save_lens_review("b1", &review("sec", 7, false, &[11]))
                .expect("insert");
            s.save_lens_review("b1", &ahead("ops", 7)).expect("replace");
        }
        let before = files(&d);
        let unsure = Review {
            unsure: true,
            pending: true,
            ..review("ops", 7, false, &[])
        };
        let clean = review("sec", 7, false, &[11]);
        assert_eq!(
            Store::read_lens_reviews(&d, "b1").expect("read"),
            [unsure.clone(), clean.clone()]
        );
        assert_eq!(files(&d), before, "the read changed nothing");
        let s = Store::open(&d).expect("recover");
        assert_eq!(s.lens_reviews("b1").expect("load"), [unsure, clean]);
    }

    /// Every file in `d` by name, with its bytes, except the segment
    /// stores' recovery hints: closing a table may write one, which is
    /// housekeeping, not a record (plan §3.3).
    pub(super) fn files(d: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(d)
            .expect("ls")
            .filter(|e| {
                let name = e.as_ref().expect("entry").file_name();
                !name.to_string_lossy().contains(".hint-")
            })
            .map(|e| {
                let e = e.expect("entry");
                let bytes = std::fs::read(e.path()).expect("read");
                (e.file_name().to_string_lossy().into_owned(), bytes)
            })
            .collect()
    }

    /// D92 write-ahead: the save after the posts clears `pending` and keeps
    /// the items; a second write-ahead over a row still pending follows an
    /// attempt that may have posted, so the job turns unsure for good.
    #[test]
    fn a_write_ahead_over_a_pending_row_makes_the_job_unsure() {
        let d = dir("lens_records_ahead");
        {
            let mut s = Store::open(&d).expect("open");
            s.save_lens_review("b1", &ahead("sec", 7)).expect("ahead");
            s.save_lens_review("b1", &review("sec", 7, false, &[11]))
                .expect("posted");
            s.save_lens_review("b1", &ahead("ops", 7)).expect("ahead");
        }
        let s = Store::open(&d).expect("reopen");
        let still = Review {
            pending: true,
            ..review("ops", 7, false, &[])
        };
        let clean = review("sec", 7, false, &[11]);
        assert_eq!(s.lens_reviews("b1").expect("load"), [still, clean]);
        drop(s);
        {
            let mut s = Store::open(&d).expect("open");
            s.save_lens_review("b1", &ahead("ops", 7)).expect("rerun");
            s.save_lens_review("b1", &review("ops", 7, false, &[12]))
                .expect("posted");
        }
        let s = Store::open(&d).expect("reopen");
        let unsure = Review {
            unsure: true,
            ..review("ops", 7, false, &[12])
        };
        let clean = review("sec", 7, false, &[11]);
        assert_eq!(s.lens_reviews("b1").expect("load"), [unsure, clean]);
    }

    /// An interrupted attempt is recovered as unsure even when the retry
    /// posts nothing, and the ids an earlier attempt saved are kept. Here:
    /// attempt 1 saved 11; attempt 2 wrote ahead and posted, then crashed
    /// before its row; attempt 3 writes ahead and ends with an empty row.
    #[test]
    fn a_retry_with_nothing_posted_keeps_an_interrupted_job_unsure() {
        {
            let d = dir("lens_records_recover");
            {
                let mut s = Store::open(&d).expect("open");
                s.save_lens_review("b1", &ahead("sec", 7)).expect("ahead 1");
                s.save_lens_review("b1", &review("sec", 7, false, &[11]))
                    .expect("row 1");
                s.save_lens_review("b1", &ahead("sec", 7)).expect("ahead 2");
            }
            {
                let mut s = Store::open(&d).expect("restart");
                s.save_lens_review("b1", &ahead("sec", 7)).expect("ahead 3");
                s.save_lens_review("b1", &review("sec", 7, false, &[]))
                    .expect("row 3");
            }
            let s = Store::open(&d).expect("reopen");
            let want = Review {
                unsure: true,
                ..review("sec", 7, false, &[11])
            };
            assert_eq!(s.lens_reviews("b1").expect("load"), [want]);
        }
    }
}

mod lessons {
    use super::*;
    use orch_lens::lesson::{Sent, Trigger, Written};

    fn row(claim: u64, trigger: Trigger, memory_id: Option<&str>) -> Written {
        let sent = memory_id.map_or(Sent::Pending, |id| Sent::Written(id.to_owned()));
        Written {
            claim,
            trigger,
            rev: 9,
            sent,
        }
    }

    #[test]
    fn a_pending_lesson_survives_reopening_and_is_confirmed_once() {
        let d = dir("lessons_reopen");
        {
            let mut s = Store::open(&d).expect("open");
            assert_eq!(s.lesson("b1", 4, Trigger::Choose).expect("read"), None);
            s.save_lesson("b1", &row(4, Trigger::Choose, None))
                .expect("pending");
            s.save_lesson("b1", &row(4, Trigger::Revert, Some("mem_r")))
                .expect("written");
            s.save_lesson("b2", &row(4, Trigger::Choose, Some("mem_b2")))
                .expect("other board");
        }
        let mut s = Store::open(&d).expect("reopen");
        let pending = s.lesson("b1", 4, Trigger::Choose).expect("read");
        assert_eq!(pending, Some(row(4, Trigger::Choose, None)));
        assert!(pending.is_some_and(|w| w.sent == Sent::Pending));
        let unsent = Written {
            sent: Sent::Unsent,
            ..row(5, Trigger::Choose, None)
        };
        s.save_lesson("b1", &unsent).expect("unsent");
        assert_eq!(
            s.lesson("b1", 5, Trigger::Choose).expect("read"),
            Some(unsent)
        );
        s.save_lesson("b1", &row(4, Trigger::Choose, Some("mem_c")))
            .expect("confirm");
        assert_eq!(
            s.lesson("b1", 4, Trigger::Choose).expect("read"),
            Some(row(4, Trigger::Choose, Some("mem_c")))
        );
        assert_eq!(
            s.lesson("b2", 4, Trigger::Choose).expect("read"),
            Some(row(4, Trigger::Choose, Some("mem_b2")))
        );
        assert_eq!(s.lesson("b1", 4, Trigger::DropLine).expect("read"), None);
    }

    #[test]
    fn a_written_lesson_never_changes() {
        let d = dir("lessons_no_unwrite");
        let mut s = Store::open(&d).expect("open");
        s.save_lesson("b1", &row(4, Trigger::Choose, Some("mem_c")))
            .expect("written");
        for other in [
            row(4, Trigger::Choose, None),
            row(4, Trigger::Choose, Some("mem_other")),
        ] {
            assert!(matches!(
                s.save_lesson("b1", &other),
                Err(StoreError::Corrupt(_))
            ));
        }
        s.save_lesson("b1", &row(4, Trigger::Choose, Some("mem_c")))
            .expect("the same written row again");
        assert_eq!(
            s.lesson("b1", 4, Trigger::Choose).expect("read"),
            Some(row(4, Trigger::Choose, Some("mem_c")))
        );
    }
}

mod shadows {
    use orch_lens::schedule::Slot;
    use orch_lens::shadow::ShadowRow;
    use orch_store::{Store, StoreError};

    use super::dir;

    fn row(task: &str, run: &str, pass: u32, lens: &str) -> ShadowRow {
        ShadowRow {
            task: task.to_owned(),
            run: run.to_owned(),
            pass,
            lens: lens.to_owned(),
            policy: "event".to_owned(),
            shadow_policy: "value:2".to_owned(),
            ran: vec![(7, Slot::Review), (8, Slot::Propose(0))],
            shadow: vec![(8, Slot::Propose(0))],
            values: vec![(7, 100), (8, 400)],
        }
    }

    #[test]
    fn shadow_rows_survive_reopening_per_task_in_order() {
        let d = dir("shadow_reopen");
        {
            let mut s = Store::open(&d).expect("open");
            s.save_shadow(&row("t", "r2", 1, "adversary"))
                .expect("save");
            s.save_shadow(&row("t", "r1", 2, "operator")).expect("save");
            s.save_shadow(&row("t", "r1", 1, "operator")).expect("save");
            s.save_shadow(&row("u", "r1", 1, "operator"))
                .expect("other task");
            s.save_shadow(&row("t", "r1", 1, "operator"))
                .expect("save again");
        }
        let rows = Store::read_shadows(&d, "t").expect("read");
        let keys: Vec<(&str, u32, &str)> = rows
            .iter()
            .map(|r| (r.run.as_str(), r.pass, r.lens.as_str()))
            .collect();
        assert_eq!(
            keys,
            [
                ("r1", 1, "operator"),
                ("r1", 2, "operator"),
                ("r2", 1, "adversary")
            ],
            "one row per round, sorted, other tasks left out"
        );
        assert_eq!(rows[0], row("t", "r1", 1, "operator"));
    }

    #[test]
    fn reading_without_a_store_is_missing_and_an_empty_store_has_none() {
        let d = dir("shadow_missing");
        assert!(matches!(
            Store::read_shadows(&d.join("nowhere"), "t"),
            Err(StoreError::Missing(_))
        ));
        drop(Store::open(&d).expect("open"));
        assert_eq!(Store::read_shadows(&d, "t").expect("read"), vec![]);
    }

    #[test]
    fn a_plain_open_leaves_no_shadow_file_until_the_first_save() {
        let d = dir("shadow_lazy");
        let file = d.join("shadows.mmap");
        drop(Store::open(&d).expect("open"));
        assert!(!file.exists(), "an unshadowed run writes no shadow table");
        let mut s = Store::open(&d).expect("reopen");
        s.save_shadow(&row("t", "r1", 1, "operator")).expect("save");
        drop(s);
        assert!(file.exists(), "the first save creates it");
        assert_eq!(
            Store::read_shadows(&d, "t").expect("read"),
            vec![row("t", "r1", 1, "operator")]
        );
    }

    #[test]
    fn a_bad_shadow_file_fails_only_its_reader() {
        let d = dir("shadow_bad");
        drop(Store::open(&d).expect("open"));
        std::fs::write(d.join("shadows.mmap"), b"not a table").expect("write");
        drop(Store::open(&d).expect("an unshadowed open never reads it"));
        assert!(Store::read_shadows(&d, "t").is_err(), "the report sees it");
    }
}

mod questions {
    use orch_core::AgentId;
    use orch_lens::ask::{Gap, QuestionRow};
    use orch_store::Store;

    use super::dir;

    fn row(task: &str, claim: u64, gap: Gap, lens: &str) -> QuestionRow {
        QuestionRow {
            task: task.to_owned(),
            run: "r".to_owned(),
            pass: 1,
            claim,
            epoch: 0,
            gap,
            lens: lens.to_owned(),
            provider: AgentId::new("claude").expect("id"),
            value: 400,
            asked_ms: 5,
            answered: true,
            posts: vec![100],
        }
    }

    #[test]
    fn question_records_survive_reopening_once_per_ask() {
        let d = dir("question_reopen");
        {
            let mut s = Store::open(&d).expect("open");
            s.save_question(&row("t", 8, Gap::Contested, "operator"))
                .expect("save");
            s.save_question(&row("t", 7, Gap::NoSource, "adversary"))
                .expect("save");
            s.save_question(&row("u", 7, Gap::NoSource, "adversary"))
                .expect("other task");
            let mut again = row("t", 7, Gap::NoSource, "adversary");
            again.answered = false;
            again.posts = vec![];
            s.save_question(&again).expect("save again");
        }
        let mut s = Store::open(&d).expect("reopen");
        let rows = s.questions("t").expect("questions");
        let keys: Vec<(u64, Gap)> = rows.iter().map(|r| (r.claim, r.gap)).collect();
        assert_eq!(keys, [(7, Gap::NoSource), (8, Gap::Contested)]);
        assert!(!rows[0].answered, "the later save replaced the row");
        assert!(s.questions("v").expect("none").is_empty());
    }

    #[test]
    fn reading_or_opening_never_asked_makes_no_question_file() {
        let d = dir("question_lazy");
        let file = d.join("questions.mmap");
        let mut s = Store::open(&d).expect("open");
        assert!(s.questions("t").expect("none").is_empty());
        assert!(!file.exists(), "nothing asked, nothing made");
        s.save_question(&row("t", 7, Gap::NoSource, "adversary"))
            .expect("save");
        drop(s);
        assert!(file.exists(), "the first save creates it");
        let mut s = Store::open(&d).expect("reopen");
        assert_eq!(s.questions("t").expect("read").len(), 1);
    }

    #[test]
    fn a_bad_question_file_fails_only_its_reader() {
        let d = dir("question_bad");
        drop(Store::open(&d).expect("open"));
        std::fs::write(d.join("questions.mmap"), b"not a table").expect("write");
        let mut s = Store::open(&d).expect("a plain open never reads it");
        assert!(s.questions("t").is_err(), "an asking run sees it");
    }
}

mod settlements {
    use super::*;
    use orch_lens::calibrate::Seen;
    use orch_lens::record::MsgId;

    fn seen(claim: u64, horizon_rev: Option<u64>) -> Seen {
        Seen {
            claim: MsgId(claim),
            epoch: 1,
            rev: 7,
            seen_ms: 1_000,
            horizon_rev,
            horizon_ms: horizon_rev.map(|_| 5_000),
        }
    }

    #[test]
    fn a_stamp_survives_reopening_and_gains_its_horizon_once() {
        let d = dir("settlements_reopen");
        {
            let mut s = Store::open(&d).expect("open");
            assert_eq!(s.settlement_seen("b1", &seen(4, None)).expect("read"), None);
            s.save_settlement_seen("b1", &seen(4, None)).expect("stamp");
            s.save_settlement_seen("b2", &seen(4, Some(3)))
                .expect("other board");
        }
        let mut s = Store::open(&d).expect("reopen");
        assert_eq!(
            s.settlement_seen("b1", &seen(4, Some(99))).expect("read"),
            Some(seen(4, None))
        );
        s.save_settlement_seen("b1", &seen(4, None))
            .expect("the same stamp again");
        s.save_settlement_seen("b1", &seen(4, Some(9)))
            .expect("horizon");
        assert_eq!(
            s.settlement_seen("b1", &seen(4, None)).expect("read"),
            Some(seen(4, Some(9)))
        );
        assert_eq!(
            s.settlement_seen("b2", &seen(4, None)).expect("read"),
            Some(seen(4, Some(3)))
        );
    }

    #[test]
    fn a_stamp_never_changes_its_time_or_horizon() {
        let d = dir("settlements_no_change");
        let mut s = Store::open(&d).expect("open");
        s.save_settlement_seen("b1", &seen(4, None)).expect("stamp");
        let later = Seen {
            seen_ms: 2_000,
            ..seen(4, None)
        };
        assert!(matches!(
            s.save_settlement_seen("b1", &later),
            Err(StoreError::Corrupt(_))
        ));
        s.save_settlement_seen("b1", &seen(4, Some(9)))
            .expect("horizon");
        for other in [seen(4, None), seen(4, Some(10))] {
            assert!(matches!(
                s.save_settlement_seen("b1", &other),
                Err(StoreError::Corrupt(_))
            ));
        }
    }

    #[test]
    fn a_plain_open_leaves_no_settlement_file_until_calibration_asks() {
        let d = dir("settlements_lazy");
        let file = d.join("settlement-seen.mmap");
        drop(Store::open(&d).expect("open"));
        assert!(
            !file.exists(),
            "an ordinary open writes no calibration state"
        );
        let mut s = Store::open(&d).expect("reopen");
        s.save_settlement_seen("b1", &seen(4, None)).expect("stamp");
        drop(s);
        assert!(file.exists(), "the first stamp creates it");
    }

    #[test]
    fn a_bad_settlement_file_fails_only_calibration() {
        let d = dir("settlements_bad");
        drop(Store::open(&d).expect("open"));
        std::fs::write(d.join("settlement-seen.mmap"), b"not a table").expect("write");
        let mut s = Store::open(&d).expect("an ordinary open never reads it");
        assert!(
            s.settlement_seen("b1", &seen(4, None)).is_err(),
            "calibration's read fails closed"
        );
        assert!(
            s.save_settlement_seen("b1", &seen(4, None)).is_err(),
            "and so does its stamp"
        );
    }
}
