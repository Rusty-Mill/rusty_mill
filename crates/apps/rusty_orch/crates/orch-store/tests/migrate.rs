//! `orch_store::migrate` (#1354 slice 2, PAGED-T7 on orch-store's shapes):
//! every table round trips map -> segments -> map; locks, markers and
//! unexpected directories are refused.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use orch_core::board::Board;
use orch_core::factory::{Factory, Grant, Identity};
use orch_core::task::{Plan, Role, TaskSpec};
use orch_core::{AgentId, GoalId, Text};
use orch_dispatch::Ledger;
use orch_lens::alien::{HuntRow, Outcome, ProbeRow};
use orch_lens::ask::{Gap, QuestionRow};
use orch_lens::builder::{End, Phase, Session};
use orch_lens::calibrate::Seen;
use orch_lens::launch::Launch;
use orch_lens::lesson::{Sent, Trigger, Written};
use orch_lens::meter::{Ceilings, Meter};
use orch_lens::record::{MsgId, Review};
use orch_lens::saved::Saved;
use orch_lens::schedule::Slot;
use orch_lens::shadow::ShadowRow;
use orch_lens::taint::Taints;
use orch_lens::DataClass::Sensitive;
use orch_store::migrate::{self, Layout};
use orch_store::{fingerprint, GoalState, Store, StoreError, WatchFinding, WatchSlot};
use rusty_multimodal_db_engine::dir_lock::DirLock;
use rusty_multimodal_db_engine::durability::DurabilityError;
use rusty_multimodal_db_engine::test_support::fresh_temp_dir;

/// An empty memory with one revision row, so the sidecar table has a record.
fn saved() -> Saved {
    Saved {
        revisions: vec![(3, vec![10], true)],
        ..Saved::default()
    }
}

const ALL_TABLES: usize = 18;

fn dir(label: &str) -> PathBuf {
    fresh_temp_dir(&format!("orch_store_migrate_{label}")).expect("temp dir")
}

fn text(s: &str) -> Text {
    Text::new(s).expect("non-blank")
}

fn goal_state() -> GoalState {
    let goal = GoalId::from_raw(1);
    let mut plan = Plan::new(goal);
    plan.add(TaskSpec {
        role: Role::Research,
        instruction: text("do it"),
        acceptance: vec![text("done")],
        refs: vec![],
        depends_on: vec![],
        max_calls: NonZeroU32::new(3).expect("non-zero"),
    })
    .expect("add");
    GoalState {
        fingerprint: fingerprint("{}"),
        plan,
        board: Board::new(goal),
        ledger: Ledger::default(),
    }
}

fn factory() -> Factory {
    let mut f = Factory::default();
    f.take_over(
        "root",
        Identity {
            id: "orch".into(),
            target: "rusty_orch run".into(),
        },
        Grant {
            projects: vec!["orch".into()],
            delegation_budget: 1,
            call_budget: 4,
            lease: None,
        },
    )
    .expect("holder");
    f
}

fn session() -> Session {
    Session {
        claim: rusty_bbp::MsgId(7),
        n: 1,
        started: 1_000,
        phase: Phase::Ended {
            end: End::Failed,
            at: 2_000,
        },
        tokens_in: 1,
        tokens_out: 2,
        run: None,
    }
}

fn launch() -> Launch {
    Launch {
        claim: rusty_bbp::MsgId(7),
        n: 1,
        generation: 2,
        launch_by: 1_500,
        open_by: Some(1_800),
        block: Some("blk".into()),
    }
}

fn shadow() -> ShadowRow {
    ShadowRow {
        task: "t".to_owned(),
        run: "r".to_owned(),
        pass: 1,
        lens: "operator".to_owned(),
        policy: "event".to_owned(),
        shadow_policy: "value:2".to_owned(),
        ran: vec![(7, Slot::Review)],
        shadow: vec![],
        values: vec![(7, 100)],
    }
}

fn question() -> QuestionRow {
    QuestionRow {
        task: "t".to_owned(),
        run: "r".to_owned(),
        pass: 1,
        claim: 7,
        epoch: 0,
        gap: Gap::NoSource,
        lens: "adversary".to_owned(),
        provider: AgentId::new("claude").expect("id"),
        value: 400,
        asked_ms: 5,
        answered: true,
        posts: vec![100],
    }
}

fn review() -> Review {
    Review {
        lens: "adversary".to_owned(),
        claim: MsgId(3),
        epoch: 0,
        look_harder: false,
        items: vec![MsgId(4)],
        unsure: false,
        pending: false,
    }
}

fn seen() -> Seen {
    Seen {
        claim: MsgId(4),
        epoch: 1,
        rev: 7,
        seen_ms: 1_000,
        horizon_rev: None,
        horizon_ms: None,
    }
}

fn watch() -> WatchSlot {
    WatchSlot {
        posted: Some(WatchFinding {
            key: "updates:aa".to_owned(),
            claim: 5,
        }),
        pending: None,
    }
}

fn taints() -> Taints {
    Taints::from_entries([(3, Sensitive)])
}

/// A map-layout store in `root/map`, copied by `to_map` from a segment store
/// in `root/map-src`: this build writes only segment stores. With `full`,
/// every table holds a record.
fn map_store(root: &Path, full: bool) -> PathBuf {
    let seg = root.join("map-src");
    if full {
        populate(&seg);
    } else {
        drop(Store::open(&seg).expect("open"));
    }
    let map = root.join("map");
    migrate::to_map(&seg, &map).expect("to map");
    map
}

/// The map-layout store in `map` still holds what `populate` saved: checked
/// on a segment copy in `root/<label>`, since `Store` refuses the map layout.
fn assert_map_populated(root: &Path, map: &Path, label: &str) {
    let check = root.join(label);
    migrate::to_segments(map, &check).expect("check copy");
    assert_populated(&check);
}

/// A segment store in `d` with a record in every one of its tables.
fn populate(d: &Path) {
    let goal = GoalId::from_raw(1);
    let mut s = Store::open(d).expect("open");
    s.save(&goal_state()).expect("goal");
    s.save_factory(goal, &factory()).expect("factory");
    let ceilings = Ceilings {
        experiment: 100,
        task: 50,
        task_calls: 10,
    };
    s.save_meter("exp", &Meter::new(ceilings, 3).snapshot())
        .expect("meter");
    s.save_taints("T", &taints()).expect("taints");
    s.save_probe(&ProbeRow {
        task: "t".to_owned(),
        claim: 1,
        candidate: 9,
        site: "a::f".to_owned(),
        mechanism: "rs-path".to_owned(),
        novel: true,
        outcome: Outcome::Pass,
        runs: 2,
        probe_sha256: "ab".repeat(32),
    })
    .expect("probe");
    s.save_hunt(&HuntRow {
        task: "t".to_owned(),
        claim: 1,
        candidate: 9,
        suspects: 4,
        probes: 0,
        tokens: 500,
        cost: 0,
        started: 101,
    })
    .expect("hunt");
    s.save_lens_state("b1", &saved()).expect("lens state");
    s.save_builder_sessions("b1", &[session()])
        .expect("builder session");
    s.save_builder_launches("b1", &[launch()])
        .expect("builder launch");
    s.save_builder_keyed("b1", &[(launch().claim, launch().n)])
        .expect("builder keyed");
    s.save_builder_pids("b1", &[launcher()])
        .expect("builder pids");
    s.save_watch_slot("demo", "updates", &watch())
        .expect("watch");
    s.save_lens_review("b1", &review()).expect("review");
    s.save_lesson(
        "b1",
        &Written {
            claim: 4,
            trigger: Trigger::Choose,
            rev: 9,
            sent: Sent::Written("mem_1".to_owned()),
        },
    )
    .expect("lesson");
    s.save_settlement_seen("b1", &seen()).expect("settlement");
    s.save_shadow(&shadow()).expect("shadow");
    s.save_question(&question()).expect("question");
}

fn launcher() -> orch_store::Launcher {
    orch_store::Launcher {
        claim: launch().claim,
        n: launch().n,
        pid: 4242,
        start: 777,
        boot: "boot".to_owned(),
    }
}

/// What `populate` saved, read back from the segment store in `d`.
fn assert_populated(d: &Path) {
    let goal = GoalId::from_raw(1);
    let mut s = Store::open(d).expect("open");
    assert_eq!(s.load(goal).expect("goal"), Some(goal_state()));
    assert_eq!(s.load_factory(goal).expect("factory"), factory());
    assert_eq!(s.load_taints("T").expect("taints"), taints());
    assert_eq!(s.probes(None).expect("probes").len(), 1);
    assert_eq!(s.hunts(None).expect("hunts").len(), 1);
    assert_eq!(s.load_lens_state("b1").expect("state"), Some(saved()));
    assert_eq!(
        s.load_builder_sessions("b1").expect("sessions"),
        [session()]
    );
    assert_eq!(s.load_builder_launches("b1").expect("launches"), [launch()]);
    assert_eq!(
        s.load_builder_keyed("b1").expect("keyed"),
        [(launch().claim, launch().n)]
    );
    assert_eq!(s.load_builder_pids("b1").expect("pids"), [launcher()]);
    assert_eq!(s.watch_slot("demo", "updates").expect("watch"), watch());
    assert_eq!(s.lens_reviews("b1").expect("reviews"), [review()]);
    assert!(s
        .lesson("b1", 4, Trigger::Choose)
        .expect("lesson")
        .is_some());
    assert_eq!(
        s.settlement_seen("b1", &seen()).expect("seen"),
        Some(seen())
    );
    assert_eq!(s.questions("t").expect("questions"), [question()]);
    drop(s);
    assert!(Store::read_meter(d, "exp").expect("meter").is_some());
    assert_eq!(Store::read_shadows(d, "t").expect("shadows"), [shadow()]);
}

fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .expect("read dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn refused(r: Result<migrate::Report, StoreError>) -> String {
    match r {
        Err(StoreError::MigrationRefused(why)) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn every_table_round_trips_through_segments_and_back() {
    let root = dir("round_trip");
    let (src, seg, back) = (map_store(&root, true), root.join("seg"), root.join("back"));
    assert!(matches!(
        Store::open(&src),
        Err(StoreError::NeedsMigration(_))
    ));
    assert!(matches!(
        Store::read_taints(&src, "T"),
        Err(StoreError::NeedsMigration(_))
    ));

    let there = migrate::to_segments(&src, &seg).expect("migrate");
    assert_eq!(there.to, Layout::Segments);
    assert_eq!(there.tables.len(), ALL_TABLES);
    for t in &there.tables {
        assert_eq!(t.records, Some(1), "{} copied", t.file);
    }
    let files = names(&seg);
    assert!(!files.contains(&"migrating".to_owned()), "cutover reached");
    assert!(files.contains(&"migration.json".to_owned()));
    let record = std::fs::read_to_string(seg.join("migration.json")).expect("record");
    assert!(record.contains("\"layout\": \"segments\""), "{record}");
    assert!(record.contains("\"goals.mmap\": 1"), "{record}");
    assert_populated(&seg);

    let home = migrate::to_map(&seg, &back).expect("rollback");
    assert_eq!(home.to, Layout::Map);
    assert_eq!(home.tables, there.tables);
    assert_map_populated(&root, &back, "back-check");
    assert_map_populated(&root, &src, "src-check");
}

#[test]
fn a_table_the_source_never_made_stays_absent() {
    let root = dir("lazy");
    let (src, dst) = (map_store(&root, false), root.join("seg"));
    let report = migrate::to_segments(&src, &dst).expect("migrate");
    for lazy in ["settlement-seen.mmap", "shadows.mmap", "questions.mmap"] {
        let t = report.tables.iter().find(|t| t.file == lazy).expect("row");
        assert_eq!(t.records, None);
        assert!(!dst.join(lazy).exists(), "{lazy} not made");
    }
    let goals = report.tables.iter().find(|t| t.file == "goals.mmap");
    assert_eq!(goals.and_then(|t| t.records), Some(0));
}

#[test]
fn a_running_orch_makes_both_commands_fail_locked() {
    let root = dir("locked");
    let (src, seg) = (map_store(&root, false), root.join("seg"));
    let held = DirLock::acquire(&src, "lock").expect("hold");
    assert!(matches!(
        migrate::to_segments(&src, &seg),
        Err(StoreError::Locked(_))
    ));
    assert!(!seg.exists(), "nothing made");
    drop(held);
    migrate::to_segments(&src, &seg).expect("migrate once free");
    // A running orch holds the segment directory.
    let held = Store::open(&seg).expect("open");
    assert!(matches!(
        migrate::to_map(&seg, &root.join("back")),
        Err(StoreError::Locked(_))
    ));
    drop(held);
}

#[test]
fn a_non_empty_target_is_refused_and_left_alone() {
    let root = dir("non_empty");
    let (src, dst) = (map_store(&root, false), root.join("seg"));
    std::fs::create_dir_all(&dst).expect("dst");
    std::fs::write(dst.join("keep.txt"), b"mine").expect("write");
    assert!(refused(migrate::to_segments(&src, &dst)).contains("not empty"));
    assert_eq!(names(&dst), ["keep.txt"]);
}

#[test]
fn a_target_inside_the_source_is_refused_and_not_made() {
    let root = dir("nested");
    let src = map_store(&root, true);
    let before = names(&src);
    for to in [src.join("seg"), src.join("a").join("..").join("seg2")] {
        assert!(refused(migrate::to_segments(&src, &to)).contains("inside the source"));
    }
    assert_eq!(names(&src), before, "nothing made in the source");
}

#[test]
fn a_missing_source_is_missing_and_makes_no_target() {
    let root = dir("missing");
    let dst = root.join("seg");
    assert!(matches!(
        migrate::to_segments(&root.join("nowhere"), &dst),
        Err(StoreError::Missing(_))
    ));
    assert!(!dst.exists());
}

#[test]
fn a_bad_legacy_table_and_unknown_files_are_refused() {
    let root = dir("unknown");
    let src = map_store(&root, false);
    std::fs::write(src.join("assignments.mmap"), b"v1").expect("legacy");
    assert!(
        refused(migrate::to_map(&src, &root.join("a"))).contains("only"),
        "rollback never folds"
    );
    assert!(
        matches!(
            migrate::to_segments(&src, &root.join("a2")),
            Err(StoreError::Engine(_))
        ),
        "a v1 file that does not open stops the fold"
    );
    assert!(
        src.join("assignments.mmap").exists(),
        "and is left in place"
    );
    std::fs::remove_file(src.join("assignments.mmap")).expect("rm");
    std::fs::write(src.join("future.mmap"), b"?").expect("unknown");
    assert!(refused(migrate::to_segments(&src, &root.join("b"))).contains("future.mmap"));
}

#[test]
fn a_tokens_dir_beside_the_store_is_left_alone_and_not_copied() {
    let root = dir("tokens");
    let src = map_store(&root, true);
    let tokens = src.join("tokens");
    std::fs::create_dir_all(tokens.join("1")).expect("tokens");
    std::fs::write(tokens.join("revoked.jsonl"), b"{}\n").expect("revoked");
    let before = names(&src);

    let seg = root.join("seg");
    migrate::to_segments(&src, &seg).expect("migrate");
    assert_populated(&seg);
    assert!(!seg.join("tokens").exists(), "not copied");
    assert_eq!(names(&src), before, "source untouched");
    assert_eq!(
        std::fs::read(tokens.join("revoked.jsonl")).expect("read"),
        b"{}\n"
    );

    // Rolling back from a segment store that also holds tokens/ works too.
    std::fs::create_dir(seg.join("tokens")).expect("tokens");
    let back = root.join("back");
    migrate::to_map(&seg, &back).expect("rollback");
    assert!(!back.join("tokens").exists(), "not copied back");
}

#[test]
fn a_tokens_file_or_link_is_still_an_unknown_name() {
    let root = dir("tokens_other");
    let src = map_store(&root, false);
    std::fs::write(src.join("tokens"), b"x").expect("file");
    assert!(refused(migrate::to_segments(&src, &root.join("a"))).contains("tokens"));
}

#[cfg(unix)]
#[test]
fn a_tokens_symlink_is_still_an_unknown_name() {
    let root = dir("tokens_link");
    let src = map_store(&root, false);
    std::os::unix::fs::symlink(&root, src.join("tokens")).expect("link");
    assert!(refused(migrate::to_segments(&src, &root.join("b"))).contains("tokens"));
}

#[test]
fn an_interrupted_copy_is_closed_to_every_entry_point() {
    let root = dir("interrupted");
    let (src, dst) = (map_store(&root, true), root.join("out"));
    // A map-layout source fails rollback after the marker is written, the
    // way a crash mid-copy would leave it.
    assert!(matches!(
        migrate::to_map(&src, &dst),
        Err(StoreError::Engine(DurabilityError::NeedsMigration { .. }))
    ));
    assert!(dst.join("migrating").exists());

    let marked = |r: Result<_, StoreError>| matches!(r, Err(StoreError::Migrating(_)));
    assert!(marked(Store::open(&dst).map(drop)));
    assert!(marked(Store::read_taints(&dst, "T").map(drop)));
    assert!(marked(Store::read_meter(&dst, "exp").map(drop)));
    assert!(marked(Store::read_lens_reviews(&dst, "b1").map(drop)));
    assert!(marked(Store::read_builder_sessions(&dst, "b1").map(drop)));
    assert!(marked(Store::read_shadows(&dst, "t").map(drop)));
    assert!(marked(
        migrate::to_segments(&dst, &root.join("a")).map(drop)
    ));
    assert!(marked(migrate::to_map(&dst, &root.join("b")).map(drop)));
    assert!(refused(migrate::to_segments(&src, &dst)).contains("not empty"));
    assert_map_populated(&root, &src, "check");
}

#[test]
fn rolling_back_a_map_store_or_migrating_a_segment_store_fails() {
    let root = dir("wrong_layout");
    let (src, seg) = (map_store(&root, true), root.join("seg"));
    migrate::to_segments(&src, &seg).expect("migrate");
    assert!(matches!(
        migrate::to_segments(&seg, &root.join("again")),
        Err(StoreError::Engine(DurabilityError::LayoutMismatch { .. }))
    ));
    assert!(
        !root.join("again").join("migrating").exists(),
        "refused before the marker"
    );
}

/// Plan §3.3: a write made after cutover survives a rollback, and a
/// directory that mixes layouts is refused as the old layout.
#[test]
fn a_write_after_cutover_survives_rollback_and_a_mixed_directory_is_refused() {
    let root = dir("after_cutover");
    let (src, seg, back) = (map_store(&root, true), root.join("seg"), root.join("back"));
    migrate::to_segments(&src, &seg).expect("migrate");
    let later = Taints::from_entries([(9, Sensitive)]);
    Store::open(&seg)
        .and_then(|mut s| s.save_taints("U", &later))
        .expect("write after cutover");
    migrate::to_map(&seg, &back).expect("rollback");
    let check = root.join("check");
    migrate::to_segments(&back, &check).expect("check copy");
    assert_eq!(Store::read_taints(&check, "U").expect("read"), later);
    assert_populated(&check);

    std::fs::copy(
        src.join("taints.mmap.records"),
        seg.join("taints.mmap.records"),
    )
    .expect("a map companion beside segments");
    assert!(matches!(
        Store::open(&seg),
        Err(StoreError::NeedsMigration(_))
    ));
    assert!(matches!(
        Store::read_taints(&seg, "T"),
        Err(StoreError::NeedsMigration(_))
    ));
}
