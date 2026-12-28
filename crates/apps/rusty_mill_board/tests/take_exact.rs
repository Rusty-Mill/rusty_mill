//! `Board::take_exact` and `untake_exact`: an exclusive, fenced start of one named card.

use std::sync::{Arc, Barrier};
use std::thread;

use rusty_mill_board::board::{Board, Roles, TakeFence};
use rusty_mill_board::domain::{Actor, BoardError, Capability, Column, Edit, Plan};
use rusty_mill_board::store::MemStore;

const APPROVED: &str = "design-approved";

fn board() -> Board<MemStore> {
    Board::new(MemStore::default(), Roles::default())
}

fn who(b: &Board<MemStore>, name: &str, role: &str) -> Actor {
    b.roles().actor(name, role).expect("role")
}

/// An approved card in Ready, as the human left it.
fn ready(b: &Board<MemStore>) -> rusty_mill_board::domain::Card {
    let h = who(b, "nano", "human");
    let c = b.add(&h, "a", "", vec![APPROVED.into()]).expect("add");
    b.move_card(c.id, &Column::READY, &h).expect("ready")
}

fn fence<'a>(
    rev: u64,
    project: &'a str,
    require: &'a [String],
    forbid: &'a [String],
) -> TakeFence<'a> {
    TakeFence {
        rev,
        project,
        require,
        forbid,
    }
}

fn go(
    b: &Board<MemStore>,
    by: &Actor,
    c: &rusty_mill_board::domain::Card,
) -> Result<rusty_mill_board::domain::Card, BoardError> {
    let (req, forbid) = ([APPROVED.to_owned()], ["needs-nano".to_owned()]);
    b.take_exact(by, c.id, &fence(c.rev, &c.project, &req, &forbid))
}

#[test]
fn an_exact_take_enters_and_claims_and_returns_the_acquisition_rev() {
    let b = board();
    let c = ready(&b);
    let dev = who(&b, "claude", "builder");
    let t = go(&b, &dev, &c).expect("take");
    assert_eq!(
        (t.column.clone(), t.claim.as_deref(), t.rev > c.rev),
        (Column::BUILDING, Some("claude"), true)
    );
    assert_eq!(b.get(c.id).expect("get").rev, t.rev);
}

#[test]
fn a_stale_rev_changed_approval_hold_or_project_takes_nothing() {
    let b = board();
    let h = who(&b, "nano", "human");
    let dev = who(&b, "claude", "builder");
    let edit = |c: &rusty_mill_board::domain::Card, tags: Vec<String>| {
        b.edit_at(
            c.id,
            &h,
            None,
            &Edit {
                tags: Some(tags),
                ..Edit::default()
            },
        )
        .expect("edit")
    };
    let c = ready(&b);
    let seen = edit(&c, vec![APPROVED.into()]);
    // Seen at an older rev: refused whole.
    assert!(matches!(go(&b, &dev, &c), Err(BoardError::StaleRev { .. })));
    // Approval withdrawn after the read, with the fence refreshed: the tag check refuses.
    let no_approval = edit(&seen, vec![]);
    assert!(matches!(
        go(&b, &dev, &no_approval),
        Err(BoardError::Invalid(_))
    ));
    // A hold added.
    let held = edit(&no_approval, vec![APPROVED.into(), "needs-nano".into()]);
    assert!(matches!(go(&b, &dev, &held), Err(BoardError::Invalid(_))));
    // Read in another project.
    let ok = edit(&held, vec![APPROVED.into()]);
    let (req, none) = ([APPROVED.to_owned()], []);
    let other = b.take_exact(&dev, ok.id, &fence(ok.rev, "elsewhere", &req, &none));
    assert!(matches!(other, Err(BoardError::Invalid(_))));
    let still = b.get(ok.id).expect("get");
    assert_eq!(
        (still.column, still.claim, still.rev),
        (Column::READY, None, ok.rev),
        "nothing was written"
    );
}

#[test]
fn a_changed_dependency_or_prompt_is_refused() {
    let b = board();
    let h = who(&b, "nano", "human");
    let dev = who(&b, "claude", "builder");
    let dep = b.add(&h, "dep", "", vec![]).expect("dep");
    let c = ready(&b);
    let planned = b
        .plan(
            c.id,
            &h,
            &Plan {
                deps: Some(vec![dep.id]),
                ..Plan::default()
            },
        )
        .expect("plan");
    assert!(matches!(go(&b, &dev, &c), Err(BoardError::StaleRev { .. })));
    assert!(go(&b, &dev, &planned).is_err(), "a dependency is open");
    let edited = b
        .edit_at(
            planned.id,
            &h,
            None,
            &Edit {
                prompt: Some("changed"),
                ..Edit::default()
            },
        )
        .expect("edit");
    assert!(matches!(
        go(&b, &dev, &planned),
        Err(BoardError::StaleRev { .. })
    ));
    assert_eq!(b.get(c.id).expect("get").rev, edited.rev);
}

#[test]
fn the_same_actor_cannot_take_twice_and_another_cannot_take_a_held_card() {
    let b = board();
    let c = ready(&b);
    let a = who(&b, "claude", "builder");
    let other = who(&b, "codex", "builder");
    let t = go(&b, &a, &c).expect("take");
    let again = b.take_exact(&a, c.id, &fence(t.rev, &t.project, &[], &[]));
    assert!(matches!(again, Err(BoardError::Claimed(h)) if h == "claude"));
    let rival = b.take_exact(&other, c.id, &fence(t.rev, &t.project, &[], &[]));
    assert!(matches!(rival, Err(BoardError::Claimed(_))));
    // A legacy take still resumes the holder's own claim.
    let resumed = b.take(&a, Some(c.id)).expect("legacy").expect("card");
    assert_eq!(resumed.claim.as_deref(), Some("claude"));
}

#[test]
fn concurrent_starters_with_one_credential_or_many_have_exactly_one_winner() {
    const N: usize = 8;
    let b = Arc::new(board());
    let c = ready(&b);
    let start = Arc::new(Barrier::new(N));
    let handles: Vec<_> = (0..N)
        .map(|w| {
            let (b, start, c) = (Arc::clone(&b), Arc::clone(&start), c.clone());
            thread::spawn(move || {
                // Half share one credential name, half are distinct.
                let name = if w % 2 == 0 {
                    "shared".to_owned()
                } else {
                    format!("w{w}")
                };
                let me = b.roles().actor(&name, "builder").expect("role");
                start.wait();
                go(&b, &me, &c).is_ok()
            })
        })
        .collect();
    let wins = handles
        .into_iter()
        .map(|h| h.join().expect("worker"))
        .filter(|ok| *ok)
        .count();
    assert_eq!(wins, 1);
}

#[test]
fn untake_returns_an_untouched_acquisition_to_the_queue_and_a_restart_works() {
    let b = board();
    let c = ready(&b);
    let dev = who(&b, "claude", "builder");
    let t = go(&b, &dev, &c).expect("take");
    let back = b.untake_exact(c.id, &dev, t.rev).expect("untake");
    assert_eq!(
        (back.column.clone(), back.claim.clone()),
        (Column::READY, None)
    );
    let again = go(&b, &dev, &back).expect("restart");
    assert_eq!(again.column, Column::BUILDING);
}

#[test]
fn untake_refuses_other_holders_stale_revs_and_unentered_cards() {
    let b = board();
    let c = ready(&b);
    let dev = who(&b, "claude", "builder");
    let other = who(&b, "codex", "builder");
    // Not taken: nothing to undo.
    assert!(b.untake_exact(c.id, &dev, c.rev).is_err());
    let t = go(&b, &dev, &c).expect("take");
    // Another actor cannot release it.
    assert!(matches!(
        b.untake_exact(c.id, &other, t.rev),
        Err(BoardError::Refused(_) | BoardError::NotClaimant)
    ));
    // Any write since the take (a comment) makes the start not "unstarted".
    let commented = b.comment(c.id, &dev, "note").expect("comment");
    assert!(matches!(
        b.untake_exact(c.id, &dev, t.rev),
        Err(BoardError::Refused(_) | BoardError::StaleRev { .. })
    ));
    let held = b.get(c.id).expect("get");
    assert_eq!(
        (held.column, held.claim.as_deref(), held.rev),
        (Column::BUILDING, Some("claude"), commented.rev)
    );
}

#[test]
fn a_paused_project_hands_out_no_exact_take() {
    use rusty_mill_board::domain::ProjectStatus;
    let b = board();
    let c = ready(&b);
    let dev = who(&b, "claude", "builder");
    b.set_project_status(&c.project, ProjectStatus::Paused, |_| Ok(()))
        .expect("pause");
    assert!(go(&b, &dev, &c).is_err());
    assert_eq!(b.get(c.id).expect("get").column, Column::READY);
}

#[test]
fn an_untake_goes_back_to_the_queue_the_take_left_not_one_the_caller_picks() {
    use rusty_mill_board::workflow::{ColumnDef, Kind, Transition, Workflow};
    let base = Workflow::default();
    let rush = Column::new("rush").expect("id");
    let mut columns = base.columns().to_vec();
    columns.insert(
        2,
        ColumnDef {
            id: rush.clone(),
            label: "rush".into(),
            kind: Kind::Queue,
            takers: Default::default(),
        },
    );
    let mut transitions = base.transitions().to_vec();
    for (from, to, cap) in [
        (Column::BACKLOG, rush.clone(), Capability::Triage),
        (rush.clone(), Column::BUILDING, Capability::Build),
    ] {
        transitions.push(Transition {
            from,
            to,
            cap,
            gate: false,
        });
    }
    let b = board().with_workflow(Workflow::new(columns, transitions).expect("valid"));
    let h = who(&b, "nano", "human");
    let dev = who(&b, "claude", "builder");
    let c = b.add(&h, "a", "", vec![APPROVED.into()]).expect("add");
    let c = b.move_card(c.id, &rush, &h).expect("rush");
    let t = go(&b, &dev, &c).expect("take");
    let back = b.untake_exact(c.id, &dev, t.rev).expect("untake");
    assert_eq!(back.column, rush, "back where it was taken from, not Ready");
}

#[test]
fn only_the_conditional_take_is_a_receipt() {
    let b = board();
    let h = who(&b, "nano", "human");
    let dev = who(&b, "claude", "builder");
    // A legacy take at its current rev cannot be undone.
    let legacy = ready(&b);
    let t = b.take(&dev, Some(legacy.id)).expect("take").expect("card");
    assert!(matches!(
        b.untake_exact(legacy.id, &dev, t.rev),
        Err(BoardError::Refused(_))
    ));
    // Nor can a conditional one once anything was written, even at the newest rev.
    let c = b.add(&h, "b", "", vec![APPROVED.into()]).expect("add");
    let c = b.move_card(c.id, &Column::READY, &h).expect("ready");
    let t = go(&b, &dev, &c).expect("take");
    let noted = b.comment(c.id, &dev, "note").expect("comment");
    assert!(matches!(
        b.untake_exact(c.id, &dev, noted.rev),
        Err(BoardError::Refused(_))
    ));
    assert_eq!(b.get(c.id).expect("get").claim.as_deref(), Some("claude"));
    assert!(t.rev < noted.rev);
}

#[test]
fn an_untake_works_once_from_the_durable_receipt_after_a_restart() {
    use rusty_mill_board::sqlite::SqliteStore;
    let dir = std::env::temp_dir().join(format!("mill_untake_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("board.db");
    let (id, rev) = {
        let b = Board::new(SqliteStore::open(&path).expect("open"), Roles::default());
        let h = b.roles().actor("nano", "human").expect("role");
        let dev = b.roles().actor("claude", "builder").expect("role");
        let c = b.add(&h, "a", "", vec![APPROVED.into()]).expect("add");
        let c = b.move_card(c.id, &Column::READY, &h).expect("ready");
        let (req, forbid) = ([APPROVED.to_owned()], []);
        let t = b
            .take_exact(&dev, c.id, &fence(c.rev, &c.project, &req, &forbid))
            .expect("take");
        (c.id, t.rev)
    };
    let b = Board::new(SqliteStore::open(&path).expect("reopen"), Roles::default());
    let dev = b.roles().actor("claude", "builder").expect("role");
    let back = b.untake_exact(id, &dev, rev).expect("untake after restart");
    assert_eq!(back.column, Column::READY);
    assert!(b.untake_exact(id, &dev, back.rev).is_err(), "once only");
    assert!(b.untake_exact(id, &dev, rev).is_err());
}

#[test]
fn a_take_leaves_the_project_status_lock_free() {
    use rusty_mill_board::domain::ProjectStatus;
    let b = board();
    let c = ready(&b);
    let dev = who(&b, "claude", "builder");
    go(&b, &dev, &c).expect("take");
    b.set_project_status(&c.project, ProjectStatus::Paused, |_| Ok(()))
        .expect("a pause is not blocked after the take");
}

#[test]
fn an_imported_card_with_an_empty_log_undoes_to_the_source_the_take_recorded() {
    use rusty_mill_board::sqlite::{Import, SqliteStore};
    let dir = std::env::temp_dir().join(format!("mill_untake_import_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let store = SqliteStore::open(dir.join("board.db")).expect("open");
    let mut card =
        rusty_mill_board::domain::Card::new("a", "", vec![APPROVED.into()], 1).expect("card");
    card.column = Column::READY;
    card.rev = 3;
    store
        .import(&Import {
            cards: std::slice::from_ref(&card),
            numbers: &[(1, card.id)],
            moves: &[],
            milestones: &[],
            source: &[],
        })
        .expect("import");
    let b = Board::new(store, Roles::default());
    let dev = b.roles().actor("claude", "builder").expect("role");
    let (req, forbid) = ([APPROVED.to_owned()], []);
    let t = b
        .take_exact(
            &dev,
            card.id,
            &fence(card.rev, &card.project, &req, &forbid),
        )
        .expect("take");
    let back = b.untake_exact(card.id, &dev, t.rev).expect("untake");
    assert_eq!(back.column, Column::READY);
}

/// A Ready card imported with an empty log, taken once; then the workflow is replaced.
fn imported_then_taken(
    name: &str,
    next: rusty_mill_board::workflow::Workflow,
) -> (
    Board<rusty_mill_board::sqlite::SqliteStore>,
    Actor,
    rusty_mill_board::domain::Card,
) {
    use rusty_mill_board::sqlite::{Import, SqliteStore};
    let dir = std::env::temp_dir().join(format!("mill_untake_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let store = SqliteStore::open(dir.join("board.db")).expect("open");
    let mut card =
        rusty_mill_board::domain::Card::new("a", "", vec![APPROVED.into()], 1).expect("card");
    card.column = Column::READY;
    card.rev = 3;
    store
        .import(&Import {
            cards: std::slice::from_ref(&card),
            numbers: &[(1, card.id)],
            moves: &[],
            milestones: &[],
            source: &[],
        })
        .expect("import");
    let b = Board::new(store, Roles::default());
    let dev = b.roles().actor("claude", "builder").expect("role");
    let (req, forbid) = ([APPROVED.to_owned()], []);
    let t = b
        .take_exact(
            &dev,
            card.id,
            &fence(card.rev, &card.project, &req, &forbid),
        )
        .expect("take");
    b.set_workflow(next, |_| Ok(()))
        .expect("replace the workflow");
    (b, dev, t)
}

#[test]
fn a_workflow_replaced_after_the_take_refuses_and_writes_nothing() {
    use rusty_mill_board::workflow::{ColumnDef, Kind, Transition, Workflow};
    let base = Workflow::default();
    let rush = Column::new("rush").expect("id");
    let mut columns = base.columns().to_vec();
    columns.insert(
        2,
        ColumnDef {
            id: rush.clone(),
            label: "rush".into(),
            kind: Kind::Queue,
            takers: Default::default(),
        },
    );
    // Ready no longer enters Building; Rush does.
    let mut transitions: Vec<Transition> = base
        .transitions()
        .iter()
        .filter(|t| !(t.from == Column::READY && t.to == Column::BUILDING))
        .cloned()
        .collect();
    transitions.push(Transition {
        from: rush,
        to: Column::BUILDING,
        cap: Capability::Build,
        gate: false,
    });
    let next = Workflow::new(columns, transitions).expect("valid");
    let (b, dev, t) = imported_then_taken("flow", next);
    let before = b.get(t.id).expect("get");
    let events = b.events(None, 100).expect("events").len();
    // Neither the recorded Ready nor the now-unique Rush is taken on faith.
    assert!(matches!(
        b.untake_exact(t.id, &dev, t.rev),
        Err(BoardError::Refused(_))
    ));
    let after = b.get(t.id).expect("get");
    assert_eq!(after, before, "no revision or claim changed");
    assert_eq!(b.events(None, 100).expect("events").len(), events);
}

#[test]
fn an_unchanged_workflow_undoes_the_imported_take_to_the_recorded_ready() {
    use rusty_mill_board::workflow::Workflow;
    let (b, dev, t) = imported_then_taken("same", Workflow::default());
    assert_eq!(
        b.untake_exact(t.id, &dev, t.rev).expect("untake").column,
        Column::READY
    );
}
