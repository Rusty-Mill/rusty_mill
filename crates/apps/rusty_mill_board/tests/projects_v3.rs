//! The offline move to a version 3 projects file (card #1873): matched snapshots, and a restore
//! that gives the previous binary exactly the files it left.

use std::path::{Path, PathBuf};

use rusty_mill_board::board::{Board, Roles};
use rusty_mill_board::projects::Projects;
use rusty_mill_board::projects_v3::{restore, run, snapshot_of};
use rusty_mill_board::sqlite::SqliteStore;
use rusty_mill_board::store::Store;

const OLD: &str = r#"{"version": 2, "repos": {"rusty_nexus": {}},
    "projects": {"nexus": {"repos": {"rusty_nexus": ["crates"]}}}}"#;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("projects-v3-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        Self(d)
    }
    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The project of every card, by title, as the previous binary would find them.
fn assignments(db: &Path) -> Vec<(String, String)> {
    let store = SqliteStore::open(db).expect("open");
    let mut cards: Vec<_> = store
        .list()
        .expect("list")
        .into_iter()
        .map(|c| (c.title, c.project))
        .collect();
    cards.sort();
    cards
}

/// A board as the previous version left it: an older file and cards under the repository project.
fn before(dir: &Dir) -> (PathBuf, PathBuf) {
    let (file, db) = (dir.at("projects.json"), dir.at("cards.db"));
    std::fs::write(&file, OLD).expect("write");
    let board = Board::new(SqliteStore::open(&db).expect("db"), Roles::default())
        .with_projects(Projects::load(&file).expect("load"));
    let human = board.roles().actor("nano", "human").expect("role");
    for (project, title) in [("rusty_nexus", "twin"), ("nexus", "kept")] {
        board
            .add_in(&human, project, title, "", vec![])
            .expect("add");
    }
    (file, db)
}

#[test]
fn a_failure_after_the_move_is_undone_by_restoring_the_matched_pair() {
    let dir = Dir::new("restore");
    let (file, db) = before(&dir);
    let original = std::fs::read(&file).expect("read");
    let cards = assignments(&db);
    assert!(cards.contains(&("twin".into(), "rusty_nexus".into())));

    let report = run(&file, &db).expect("run").expect("an older file");
    assert_eq!(report.cards_moved, 1);
    assert_eq!(
        report.folds,
        [("rusty_nexus".to_owned(), "nexus".to_owned())]
    );
    // Moved: the file is version 3 and the card sits in the project the twin folded into.
    let (migrated, legacy) =
        Projects::parse_versioned(&std::fs::read_to_string(&file).expect("read")).expect("v3");
    assert!(!legacy && !migrated.contains("rusty_nexus"));
    assert!(assignments(&db).contains(&("twin".into(), "nexus".into())));

    // Restoring the pair returns exactly what the previous binary left, and removes the snapshots.
    restore(&file, &db).expect("restore");
    assert_eq!(std::fs::read(&file).expect("read"), original);
    assert_eq!(assignments(&db), cards, "original card assignments");
    let (old, legacy) = Projects::parse_versioned(&std::fs::read_to_string(&file).expect("read"))
        .expect("the previous version's file still loads");
    assert!(legacy && old.contains("rusty_nexus"));
    assert!(!snapshot_of(&file).exists() && !snapshot_of(&db).exists());

    // And the move can be tried again.
    assert!(run(&file, &db).expect("again").is_some());
}

#[test]
fn it_refuses_to_run_over_existing_snapshots_and_does_nothing_to_a_current_file() {
    let dir = Dir::new("refuse");
    let (file, db) = before(&dir);
    run(&file, &db).expect("first");
    // A second run finds a version 3 file: nothing to do (the snapshots are kept).
    assert!(run(&file, &db).expect("second").is_none());
    assert!(snapshot_of(&file).exists() && snapshot_of(&db).exists());
    // An older file with a snapshot already there is refused, whatever the snapshot is.
    std::fs::write(&file, OLD).expect("write");
    let e = run(&file, &db).expect_err("refused");
    assert!(e.contains("pre-v3"), "{e}");
    // A missing half of the pair restores nothing.
    std::fs::remove_file(snapshot_of(&db)).expect("remove");
    let before = std::fs::read(&file).expect("read");
    assert!(restore(&file, &db).is_err());
    assert_eq!(std::fs::read(&file).expect("read"), before);
}

#[test]
fn a_registry_edit_before_the_migration_is_refused_and_cannot_consume_it() {
    let dir = Dir::new("edit-first");
    let (file, db) = before(&dir);
    let original = std::fs::read(&file).expect("read");
    let board = Board::new(SqliteStore::open(&db).expect("db"), Roles::default())
        .with_projects(Projects::load(&file).expect("load"))
        .with_projects_sink(rusty_mill_board::settings::projects_sink(file.clone()));
    let admin = board.roles().actor("nano", "human").expect("role");
    // Every registry writer goes through the sink: an edit is refused, the file is untouched
    // and the live registry unchanged.
    let e = board
        .add_project(&admin, "rusty_nexus", "extra", &["docs".to_owned()])
        .expect_err("refused");
    assert!(format!("{e:?}").contains("--migrate-projects"), "{e:?}");
    assert_eq!(std::fs::read(&file).expect("read"), original);
    assert!(!board.projects().contains("extra"));
    drop(board);
    // The migration still sees an older file, and its folds and card moves still run.
    let report = run(&file, &db).expect("run").expect("still an older file");
    assert_eq!(
        report.folds,
        [("rusty_nexus".to_owned(), "nexus".to_owned())]
    );
    assert_eq!(report.cards_moved, 1);
    // Once migrated, edits save again.
    let board = Board::new(SqliteStore::open(&db).expect("db"), Roles::default())
        .with_projects(Projects::load(&file).expect("load"))
        .with_projects_sink(rusty_mill_board::settings::projects_sink(file.clone()));
    let admin = board.roles().actor("nano", "human").expect("role");
    board
        .add_project(&admin, "rusty_nexus", "extra", &["docs".to_owned()])
        .expect("saved");
}

#[test]
fn an_unreadable_or_invalid_registry_file_is_never_replaced() {
    let dir = Dir::new("invalid");
    let file = dir.at("projects.json");
    let sink = rusty_mill_board::settings::projects_sink(file.clone());
    let registry = Projects::default();
    // Missing: created.
    sink(&registry).expect("created");
    assert!(Projects::load(&file).is_ok());
    // Malformed or unsupported: refused, bytes untouched.
    for bad in ["{not json", r#"{"version": 9}"#, "[]"] {
        std::fs::write(&file, bad).expect("write");
        let e = sink(&registry).expect_err(bad);
        assert!(e.contains("not replaced"), "{e}");
        assert_eq!(std::fs::read_to_string(&file).expect("read"), bad);
    }
    // Unreadable (a directory where the file should be): refused, not treated as missing.
    std::fs::remove_file(&file).expect("remove");
    std::fs::create_dir(&file).expect("dir");
    assert!(sink(&registry).expect_err("dir").contains("not replaced"));
}
