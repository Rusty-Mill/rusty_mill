//! P1A through its deliberately unregistered authenticated model entry point.
use rusty_mill_board::{
    api::{self, Identity, Shared},
    board::{Board, Roles},
    domain::{Card, Event, EventKind},
    projects::Projects,
    sqlite::SqliteStore,
    store::Store,
};
use serde_json::{Value, json};
use uuid::Uuid;

fn identity() -> Identity {
    serde_json::from_value(json!({"actor":"fixture-owner","role":"human"}))
        .expect("fixture operation succeeds")
}
fn setup(path: &std::path::Path, cards: &[Card]) -> Shared {
    let store = SqliteStore::open(path).expect("fixture operation succeeds");
    for card in cards {
        store
            .insert(card, Event::of(card, EventKind::Created, "fixture"))
            .expect("fixture operation succeeds");
    }
    let mut roles = Roles::default();
    roles
        .0
        .insert("advisory-fixture".into(), Default::default());
    Board::with_clock(Box::new(store) as Box<dyn Store>, roles, || 100)
        .with_projects(Projects::parse(r#"{"version":2,"repos":{"rusty_mill":{"github":"Rusty-Mill/rusty_mill"}},"projects":{}}"#).expect("fixture operation succeeds"))
}
fn temp() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("p1a-{}", Uuid::new_v4()));
    std::fs::create_dir(&dir).expect("fixture operation succeeds");
    dir.join("fixture.db")
}
fn card() -> Card {
    let mut c = Card::new("fixture", "", vec![], 1).expect("fixture operation succeeds");
    c.project = "rusty_mill".into();
    c
}
fn candidate() -> Value {
    json!({"pull":{"repository":"Rusty-Mill/rusty_mill","repository_id":1000,"pr":1,"pr_id":101},"head":"a".repeat(40),"target":"main","base":null})
}
fn request(id: Uuid, rev: u64, c: Value, mut update: Option<Value>) -> Value {
    if let Some(u) = update.as_mut()
        && u["change"]["kind"] == "declare"
    {
        u["change"]["coverage"] = json!([id]);
    }
    json!({"id":id,"revision":rev,"candidate":c,"update":update})
}
fn update(rev: u64, change: Value) -> Value {
    json!({"id":Uuid::new_v4(),"if_rev":rev,"change":change})
}
fn declare(rev: u64, c: Value, deps: Value) -> Value {
    update(
        rev,
        json!({"kind":"declare","candidate":c,"dependencies":deps}),
    )
}
fn call(b: &Shared, args: Value) -> Value {
    api::pr_source_model(b, Some(&identity()), args).expect("fixture operation succeeds")
}

#[test]
fn exact_identity_empty_roundtrip_and_authenticated_scope() {
    let path = temp();
    let card = card();
    let b = setup(&path, std::slice::from_ref(&card));
    let c = candidate();
    let read = request(card.id, 0, c.clone(), None);
    assert!(api::pr_source_model(&b, None, read.clone()).is_err());
    assert!(
        api::pr_source_model(&b, Some(&identity()), read).is_err(),
        "legacy is undeclared"
    );
    let u = declare(0, c.clone(), json!([]));
    let args = request(card.id, 0, c.clone(), Some(u));
    let p = call(&b, args.clone());
    assert_eq!(p["holds"], json!([]));
    assert_eq!(p["dependencies"], json!([]));
    assert_eq!(p["coverage"], json!([card.id]));
    assert_eq!(p["complete"], true);
    assert_eq!(call(&b, args.clone()), p, "delivery idempotent");
    let mut collision = args.clone();
    collision["update"]["change"]["candidate"]["head"] = json!("c".repeat(40));
    collision["candidate"]["head"] = json!("c".repeat(40));
    assert!(
        api::pr_source_model(&b, Some(&identity()), collision).is_err(),
        "conflicting duplicate id"
    );
    let mut partial = args.clone();
    partial["update"]["id"] = json!(Uuid::new_v4());
    partial["update"]["change"]["coverage"] = json!([]);
    assert!(
        api::pr_source_model(&b, Some(&identity()), partial).is_err(),
        "coverage is explicit"
    );
    assert_eq!(call(&b, request(card.id, 1, c.clone(), None)), p);
    for field in ["head", "base", "target"] {
        let mut wrong = c.clone();
        wrong[field] = json!("b".repeat(40));
        assert!(
            api::pr_source_model(&b, Some(&identity()), request(card.id, 1, wrong, None)).is_err()
        );
    }
    for field in ["pr", "pr_id", "repository_id"] {
        let mut wrong = c.clone();
        wrong["pull"][field] = json!(999);
        assert!(
            api::pr_source_model(&b, Some(&identity()), request(card.id, 1, wrong, None)).is_err()
        );
    }
    let mut wrong = c.clone();
    wrong["pull"]["repository"] = json!("elsewhere/repo");
    assert!(api::pr_source_model(&b, Some(&identity()), request(card.id, 1, wrong, None)).is_err());
    assert!(
        api::pr_source_model(&b, Some(&identity()), request(card.id, 0, c.clone(), None)).is_err()
    );
    let mut scoped = identity();
    scoped.projects = Some(vec!["other".into()]);
    assert!(api::pr_source_model(&b, Some(&scoped), request(card.id, 1, c.clone(), None)).is_err());
    let mut builder = identity();
    builder.role = "builder".into();
    assert!(
        api::pr_source_model(
            &b,
            Some(&builder),
            request(card.id, 1, c.clone(), Some(declare(1, c, json!([]))))
        )
        .is_err()
    );
    drop(b);
    std::fs::remove_dir_all(path.parent().expect("fixture operation succeeds"))
        .expect("fixture operation succeeds");
}

#[test]
fn immutable_holds_aba_concurrency_head_change_and_restart() {
    let path = temp();
    let card = card();
    let b = setup(&path, std::slice::from_ref(&card));
    let mut c = candidate();
    call(
        &b,
        request(
            card.id,
            0,
            c.clone(),
            Some(declare(0, c.clone(), json!([]))),
        ),
    );
    let place = update(1, json!({"kind":"place","head":null,"reason":"owner hold"}));
    let placement = place["id"].clone();
    let placed = call(&b, request(card.id, 1, c.clone(), Some(place.clone())));
    assert_eq!(placed["holds"], json!([placement]));
    let stale = update(1, json!({"kind":"place","head":null,"reason":"stale"}));
    assert!(
        api::pr_source_model(
            &b,
            Some(&identity()),
            request(card.id, 1, c.clone(), Some(stale))
        )
        .is_err()
    );
    let release = update(2, json!({"kind":"release","placement":placement}));
    let released = call(&b, request(card.id, 2, c.clone(), Some(release)));
    assert_eq!(released["holds"], json!([]));
    let place2 = update(
        3,
        json!({"kind":"place","head":null,"reason":"new incarnation"}),
    );
    let new_id = place2["id"].clone();
    call(&b, request(card.id, 3, c.clone(), Some(place2)));
    let stale_release = update(4, json!({"kind":"release","placement":placement}));
    assert!(
        api::pr_source_model(
            &b,
            Some(&identity()),
            request(card.id, 4, c.clone(), Some(stale_release))
        )
        .is_err()
    );
    let old = c.clone();
    c["head"] = json!("b".repeat(40));
    let p = call(
        &b,
        request(
            card.id,
            4,
            c.clone(),
            Some(declare(4, c.clone(), json!([]))),
        ),
    );
    assert_eq!(p["holds"], json!([new_id]));
    assert!(api::pr_source_model(&b, Some(&identity()), request(card.id, 5, old, None)).is_err());
    let mut erased = b.get(card.id).expect("fixture operation succeeds");
    erased.pr_source = None;
    erased.rev += 1;
    let separate = SqliteStore::open(&path).expect("fixture operation succeeds");
    assert!(
        separate
            .replace(&erased, Event::of(&erased, EventKind::Edited, "fixture"))
            .is_err()
    );
    drop(separate);
    drop(b);
    let b = setup(&path, &[]);
    assert_eq!(call(&b, request(card.id, 5, c, None)), p);
    drop(b);
    std::fs::remove_dir_all(path.parent().expect("fixture operation succeeds"))
        .expect("fixture operation succeeds");
}

#[test]
fn rollback_duplicate_ownership_and_restored_revision_fence() {
    let path = temp();
    let a = card();
    let bcard = card();
    let b = setup(&path, &[a.clone(), bcard.clone()]);
    let c = candidate();
    call(
        &b,
        request(a.id, 0, c.clone(), Some(declare(0, c.clone(), json!([])))),
    );
    assert!(
        api::pr_source_model(
            &b,
            Some(&identity()),
            request(
                bcard.id,
                0,
                c.clone(),
                Some(declare(0, c.clone(), json!([])))
            )
        )
        .is_err()
    );
    let sql = rusty_sqlite::rusqlite::Connection::open(&path).expect("fixture operation succeeds");
    sql.execute_batch("CREATE TRIGGER no_events BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT, 'fixture disk failure'); END;").expect("fixture operation succeeds");
    let hold = update(1, json!({"kind":"place","head":null,"reason":"fixture"}));
    assert!(
        api::pr_source_model(
            &b,
            Some(&identity()),
            request(a.id, 1, c.clone(), Some(hold))
        )
        .is_err()
    );
    assert_eq!(
        call(&b, request(a.id, 1, c.clone(), None))["holds"],
        json!([])
    );
    assert_eq!(
        b.get(a.id)
            .expect("fixture operation succeeds")
            .pr_source
            .expect("fixture operation succeeds")
            .history
            .len(),
        1
    );
    sql.execute_batch("DROP TRIGGER no_events")
        .expect("fixture operation succeeds");
    drop(sql);
    // A checkpoint predating a later hold cannot satisfy that later revision.
    drop(b);
    let checkpoint = path.with_file_name("checkpoint.db");
    std::fs::copy(&path, &checkpoint).expect("fixture operation succeeds");
    let b = setup(&path, &[]);
    call(
        &b,
        request(
            a.id,
            1,
            c.clone(),
            Some(update(
                1,
                json!({"kind":"place","head":null,"reason":"later"}),
            )),
        ),
    );
    let restored = setup(&checkpoint, &[]);
    assert!(
        api::pr_source_model(
            &restored,
            Some(&identity()),
            request(a.id, 2, c.clone(), None)
        )
        .is_err()
    );
    assert!(api::pr_source_model(&b, Some(&identity()), request(a.id, 1, c, None)).is_err());
    drop(restored);
    drop(b);
    std::fs::remove_dir_all(path.parent().expect("fixture operation succeeds"))
        .expect("fixture operation succeeds");
}

#[test]
fn rust_projection_matches_the_adapter_fixture_and_dependency_edges() {
    let raw: Value = serde_json::from_str(include_str!(
        "../../../../docs/integration-observe/p1a/source.json"
    ))
    .expect("fixture operation succeeds");
    let path = temp();
    let mut a = card();
    a.id = serde_json::from_value(raw["card"]["id"].clone()).expect("fixture operation succeeds");
    a.deps =
        serde_json::from_value(raw["card"]["deps"].clone()).expect("fixture operation succeeds");
    let mut dep = card();
    dep.id = a.deps[0];
    let b = setup(&path, &[a.clone(), dep]);
    let c = raw["projection"]["candidate"].clone();
    let update = raw["projection"]["history"][0]["update"].clone();
    assert_eq!(
        call(&b, request(a.id, 0, c.clone(), Some(update))),
        raw["projection"]
    );
    // Changing existing edges invalidates old completeness; no parallel graph.
    let actor = b
        .roles()
        .actor("fixture-owner", "human")
        .expect("fixture operation succeeds");
    b.plan(
        a.id,
        &actor,
        &rusty_mill_board::domain::Plan {
            deps: Some(vec![]),
            ..Default::default()
        },
    )
    .expect("fixture operation succeeds");
    assert!(api::pr_source_model(&b, Some(&identity()), request(a.id, 2, c, None)).is_err());
    drop(b);
    std::fs::remove_dir_all(path.parent().expect("fixture operation succeeds"))
        .expect("fixture operation succeeds");
}

#[test]
fn head_scoped_hold_never_clears_a_later_head_and_bound_is_fail_closed() {
    let path = temp();
    let a = card();
    let b = setup(&path, std::slice::from_ref(&a));
    let mut c = candidate();
    call(
        &b,
        request(a.id, 0, c.clone(), Some(declare(0, c.clone(), json!([])))),
    );
    let u = update(
        1,
        json!({"kind":"place","head":"a".repeat(40),"reason":"exact head"}),
    );
    let p = call(&b, request(a.id, 1, c.clone(), Some(u.clone())));
    assert_eq!(p["holds"], json!([u["id"]]));
    assert_eq!(
        call(&b, request(a.id, 1, c.clone(), Some(u))),
        p,
        "hold duplicate delivery"
    );
    c["head"] = json!("b".repeat(40));
    assert!(
        api::pr_source_model(&b, Some(&identity()), request(a.id, 2, c.clone(), None)).is_err(),
        "later head undeclared"
    );
    let p = call(
        &b,
        request(a.id, 2, c.clone(), Some(declare(2, c.clone(), json!([])))),
    );
    assert_eq!(
        p["holds"],
        json!([]),
        "new complete declaration is required"
    );
    let mut current = b.get(a.id).expect("fixture operation succeeds");
    let mut bad = current
        .pr_source
        .clone()
        .expect("fixture operation succeeds");
    bad.source = "unknown".into();
    assert!(bad.project(&current).is_err());
    bad = current
        .pr_source
        .clone()
        .expect("fixture operation succeeds");
    bad.history.clear();
    assert!(bad.project(&current).is_err());
    bad = current
        .pr_source
        .clone()
        .expect("fixture operation succeeds");
    bad.history.extend(vec![bad.history[0].clone(); 128]);
    assert!(bad.project(&current).is_err());
    current
        .pr_source
        .as_mut()
        .expect("fixture operation succeeds")
        .history[0]
        .actor = "rewritten".into();
    current.rev += 1;
    let store = SqliteStore::open(&path).expect("fixture operation succeeds");
    assert!(
        store
            .replace(&current, Event::of(&current, EventKind::Edited, "fixture"))
            .is_err()
    );
    drop(store);
    drop(b);
    std::fs::remove_dir_all(path.parent().expect("fixture operation succeeds"))
        .expect("fixture operation succeeds");
}

#[test]
fn two_independent_connections_same_revision_have_one_winner() {
    let path = temp();
    let a = card();
    let b = setup(&path, std::slice::from_ref(&a));
    let c = candidate();
    call(
        &b,
        request(a.id, 0, c.clone(), Some(declare(0, c.clone(), json!([])))),
    );
    drop(b);
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let path = path.clone();
            let c = c.clone();
            let id = a.id;
            std::thread::spawn(move || {
                let b = setup(&path, &[]);
                api::pr_source_model(
                    &b,
                    Some(&identity()),
                    request(
                        id,
                        1,
                        c,
                        Some(update(
                            1,
                            json!({"kind":"place","head":null,"reason":"concurrent"}),
                        )),
                    ),
                )
                .is_ok()
            })
        })
        .collect();
    assert_eq!(
        threads
            .into_iter()
            .map(|t| usize::from(t.join().expect("fixture operation succeeds")))
            .sum::<usize>(),
        1
    );
    let b = setup(&path, &[]);
    assert_eq!(
        call(&b, request(a.id, 2, c, None))["history"]
            .as_array()
            .expect("fixture operation succeeds")
            .len(),
        2
    );
    drop(b);
    std::fs::remove_dir_all(path.parent().expect("fixture operation succeeds"))
        .expect("fixture operation succeeds");
}

#[test]
fn saturated_valid_history_refuses_hold_and_never_proves_adapter_clearance() {
    let path = temp();
    let a = card();
    let b = setup(&path, std::slice::from_ref(&a));
    let c = candidate();
    // Distinct, valid operations fill the actual bounded append-only history.
    for revision in 0..rusty_mill_board::pr_source::LIMIT as u64 {
        let p = call(
            &b,
            request(
                a.id,
                revision,
                c.clone(),
                Some(declare(revision, c.clone(), json!([]))),
            ),
        );
        assert_eq!(
            p["complete"],
            revision + 1 < rusty_mill_board::pr_source::LIMIT as u64
        );
    }
    let revision = rusty_mill_board::pr_source::LIMIT as u64;
    let before = b.get(a.id).expect("stored saturated card");
    let projection = call(&b, request(a.id, revision, c.clone(), None));
    assert_eq!(projection["holds"], json!([]));
    assert_eq!(projection["complete"], false);
    assert!(
        api::pr_source_model(
            &b,
            Some(&identity()),
            request(
                a.id,
                revision,
                c.clone(),
                Some(update(
                    revision,
                    json!({"kind":"place","head":null,"reason":"new authenticated hold"})
                ))
            )
        )
        .is_err()
    );
    assert_eq!(b.get(a.id).expect("card after refusal"), before);
    assert_eq!(call(&b, request(a.id, revision, c, None)), projection);
    // The offline adapter uses POSIX fcntl locks. Only this subprocess bridge
    // is Unix-specific; all Board saturation/refusal/immutability assertions
    // above run on Windows too. CI's Ubuntu plan-tests lane also auto-discovers
    // the equivalent saturated-state Python CLI regression.
    #[cfg(unix)]
    {
        // Feed the actual disposable Board result into the existing raw fixture CLI
        // and its existing evaluator/ledger, rather than asserting a Rust flag alone.
        let payload = path.with_file_name("saturated.json");
        std::fs::write(
            &payload,
            serde_json::to_vec(&json!({"card":before,"projection":projection}))
                .expect("fixture JSON"),
        )
        .expect("write fixture");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let result = std::process::Command::new("python3").arg("-c").arg(r#"
import json, pathlib, subprocess, sys
from test_integration_board_source import fixture
from test_integration_services import ROOT
payload=pathlib.Path(sys.argv[1]);actual=json.loads(payload.read_text());data=fixture()
data['board']=[dict(card=actual['card'])];data['board_projections']=[actual['projection']]
data['config']['card_id']=actual['card']['id']
raw=payload.with_name('raw.json');raw.write_text(json.dumps(data))
for complete in [False, True]:
    # Even a contradictory assertion of completeness at the cap is refused.
    data['board_projections'][0]['complete']=complete;raw.write_text(json.dumps(data))
    process=subprocess.run([sys.executable,str(ROOT/'.github/scripts/integration_service_fixture.py'),'--once','--opt-in','--raw-fixture',str(raw),'--db',str(payload.with_name(str(complete)+'.db')),'--at','200'],capture_output=True,text=True)
    assert process.returncode==0,process.stderr
    result=json.loads(process.stdout)
    assert not result['shadow']['current'][0]['would_admit'],result
    assert any('board_projection_invalid_or_incomplete' in g for g in result['gaps']),result['gaps']
"#).arg(&payload).env("PYTHONPATH", root.join(".github/scripts")).output().expect("run adapter CLI regression");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    drop(b);
    std::fs::remove_dir_all(path.parent().expect("fixture directory")).expect("cleanup");
}

/// Deterministically commits an ordinary competing edit before returning the
/// source write's successful CAS result to Board::apply.
struct EditAfterCommit {
    inner: SqliteStore,
    fired: std::sync::atomic::AtomicBool,
}
impl Store for EditAfterCommit {
    fn keeps_pr_source(&self) -> bool {
        true
    }
    fn get(&self, id: Uuid) -> Result<Option<Card>, rusty_mill_board::domain::BoardError> {
        self.inner.get(id)
    }
    fn list(&self) -> Result<Vec<Card>, rusty_mill_board::domain::BoardError> {
        self.inner.list()
    }
    fn insert(
        &self,
        card: &Card,
        event: Event,
    ) -> Result<u64, rusty_mill_board::domain::BoardError> {
        self.inner.insert(card, event)
    }
    fn replace(
        &self,
        card: &Card,
        event: Event,
    ) -> Result<u64, rusty_mill_board::domain::BoardError> {
        let committed = self.inner.replace(card, event)?;
        if !self.fired.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let mut competing = card.clone();
            competing.rev += 1;
            competing.title = "concurrent ordinary edit".into();
            self.inner.replace(
                &competing,
                Event::of(&competing, EventKind::Edited, "other authenticated actor"),
            )?;
        }
        Ok(committed)
    }
    fn events_since(
        &self,
        after: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<Event>, rusty_mill_board::domain::BoardError> {
        self.inner.events_since(after, limit)
    }
    fn last_event_id(&self) -> Result<Option<Uuid>, rusty_mill_board::domain::BoardError> {
        self.inner.last_event_id()
    }
    fn reserve_number(
        &self,
        card: Uuid,
        floor: u64,
    ) -> Result<u64, rusty_mill_board::domain::BoardError> {
        self.inner.reserve_number(card, floor)
    }
}

#[test]
fn competing_edit_after_commit_preserves_ack_and_operation_id_reconciliation() {
    let path = temp();
    let a = card();
    let store = SqliteStore::open(&path).expect("disposable store");
    store
        .insert(&a, Event::of(&a, EventKind::Created, "fixture"))
        .expect("insert");
    let b:Shared=Board::with_clock(Box::new(EditAfterCommit { inner:store,fired:Default::default() }) as Box<dyn Store>,Roles::default(),||100)
        .with_projects(Projects::parse(r#"{"version":2,"repos":{"rusty_mill":{"github":"Rusty-Mill/rusty_mill"}},"projects":{}}"#).expect("projects"));
    let c = candidate();
    let args = request(a.id, 0, c.clone(), Some(declare(0, c, json!([]))));
    let ack = call(&b, args.clone());
    assert_eq!(ack["revision"], 1, "ack is the committed source snapshot");
    assert_eq!(ack["history"][0]["update"]["id"], args["update"]["id"]);
    assert_eq!(b.get(a.id).expect("concurrent card").rev, 2);
    let reconciled = call(&b, args);
    assert_eq!(reconciled["revision"], 2);
    assert_eq!(
        reconciled["history"], ack["history"],
        "operation id reconciles without a second write"
    );
    assert_eq!(b.get(a.id).expect("reconciled card").rev, 2);
    drop(b);
    std::fs::remove_dir_all(path.parent().expect("directory")).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn authenticated_base_scoped_read_reaches_offline_advisory_bridge() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let raw: Value = serde_json::from_str(include_str!(
        "../../../../docs/integration-observe/p1a/source.json"
    ))
    .expect("fixture operation succeeds");
    let path = temp();
    let mut a = card();
    a.id = serde_json::from_value(raw["card"]["id"].clone()).expect("fixture operation succeeds");
    a.deps =
        serde_json::from_value(raw["card"]["deps"].clone()).expect("fixture operation succeeds");
    let mut dependency = card();
    dependency.id = a.deps[0];
    let board = setup(&path, &[a.clone(), dependency]);
    let mut candidate = raw["projection"]["candidate"].clone();
    candidate["base"] = json!("b".repeat(40));
    let mut update = raw["projection"]["history"][0]["update"].clone();
    update["change"]["candidate"] = candidate.clone();
    call(&board, request(a.id, 0, candidate.clone(), Some(update)));
    let mut reader = identity();
    reader.actor = "advisory-fixture".into();
    reader.role = "advisory-fixture".into();
    reader.projects = Some(vec!["rusty_mill".into()]);
    let projection = api::pr_source_model(
        &board,
        Some(&reader),
        request(a.id, 1, candidate.clone(), None),
    )
    .expect("authenticated read-only projection");
    assert!(
        api::pr_source_model(
            &board,
            Some(&reader),
            request(
                a.id,
                1,
                candidate.clone(),
                Some(declare(1, candidate, json!([])))
            )
        )
        .is_err()
    );
    let actual = json!({"card":board.get(a.id).expect("card"),"projection":projection});
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut child = Command::new("python3")
        .current_dir(root)
        .args([
            ".github/scripts/test_integration_board_bridge.py",
            "--model-bridge",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Python bridge");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(&serde_json::to_vec(&actual).expect("JSON"))
        .expect("write");
    let output = child.wait_with_output().expect("bridge completion");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    drop(board);
    std::fs::remove_dir_all(path.parent().expect("parent")).expect("cleanup");
}
