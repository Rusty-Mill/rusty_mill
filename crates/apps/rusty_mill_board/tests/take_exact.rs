//! `Board::take_exact` and `untake_exact`: an exclusive, fenced start of one named card.

use std::sync::{Arc, Barrier};
use std::thread;

use rusty_mill_board::board::{Board, Roles, TakeFence};
use rusty_mill_board::domain::{Actor, BoardError, Column, Edit, Plan};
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
    let back = b
        .untake_exact(c.id, &dev, t.rev, &Column::READY)
        .expect("untake");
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
    assert!(b.untake_exact(c.id, &dev, c.rev, &Column::READY).is_err());
    let t = go(&b, &dev, &c).expect("take");
    // Another actor cannot release it.
    assert!(matches!(
        b.untake_exact(c.id, &other, t.rev, &Column::READY),
        Err(BoardError::NotClaimant)
    ));
    // Any write since the take (a comment) makes the start not "unstarted".
    let commented = b.comment(c.id, &dev, "note").expect("comment");
    assert!(matches!(
        b.untake_exact(c.id, &dev, t.rev, &Column::READY),
        Err(BoardError::StaleRev { .. })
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
fn an_untake_goes_back_to_the_queue_named_and_only_one_that_enters_the_column() {
    use rusty_mill_board::workflow::{ColumnDef, Kind, Transition, Workflow};
    let base = Workflow::default();
    let mut columns = base.columns().to_vec();
    columns.insert(
        2,
        ColumnDef {
            id: Column::new("rush").expect("id"),
            label: "rush".into(),
            kind: Kind::Queue,
            takers: Default::default(),
        },
    );
    let mut transitions = base.transitions().to_vec();
    transitions.push(Transition {
        from: Column::BACKLOG,
        to: Column::new("rush").expect("id"),
        cap: rusty_mill_board::domain::Capability::Triage,
        gate: false,
    });
    transitions.push(Transition {
        from: Column::new("rush").expect("id"),
        to: Column::BUILDING,
        cap: rusty_mill_board::domain::Capability::Build,
        gate: false,
    });
    let flow = Workflow::new(columns, transitions).expect("valid");
    let b = board().with_workflow(flow);
    let h = who(&b, "nano", "human");
    let dev = who(&b, "claude", "builder");
    let rush = Column::new("rush").expect("id");
    // Put the card in the second queue, then take it from there.
    let c = b.add(&h, "a", "", vec![APPROVED.into()]).expect("add");
    let c = b.move_card(c.id, &rush, &h).expect("rush");
    let t = go(&b, &dev, &c).expect("take");
    // Not a queue that enters Building, nor the other queue's name for it by mistake.
    assert!(b.untake_exact(c.id, &dev, t.rev, &Column::BACKLOG).is_err());
    let back = b.untake_exact(c.id, &dev, t.rev, &rush).expect("untake");
    assert_eq!(back.column, rush, "back where it was taken from");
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
