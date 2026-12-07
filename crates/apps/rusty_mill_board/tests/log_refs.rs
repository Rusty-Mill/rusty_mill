//! Cards point at remind-me's decision and question log (#1711): only the pointer is stored,
//! and what the card shows is looked up when it is read.

use std::sync::Arc;
use std::time::Duration;

use rusty_mill_board::board::{Board, Roles};
use rusty_mill_board::domain::{Actor, BoardError, Card, Edit};
use rusty_mill_board::logref::{Cached, DecisionLog, FakeLog, LogEntry};
use rusty_mill_board::store::MemStore;

const NOW: i64 = 1_800_000_000_000;

fn entry(text: &str) -> LogEntry {
    LogEntry {
        text: text.into(),
        live: true,
        superseded_by: None,
        answered_by: None,
        blocking: false,
        url: Some("https://remind.test/m/1".into()),
    }
}

fn setup() -> (Board<MemStore>, Arc<FakeLog>, Actor, Card) {
    let fake = Arc::new(FakeLog::default());
    let cached: Arc<dyn DecisionLog> =
        Arc::new(Cached::new(Arc::clone(&fake), Duration::from_secs(60)));
    let b = Board::with_clock(MemStore::default(), Roles::default(), || NOW).with_log(cached);
    let nano = b.roles().actor("nano", "human").expect("role");
    let card = b.add(&nano, "a card", "", vec![]).expect("add");
    (b, fake, nano, card)
}

fn point(b: &Board<MemStore>, who: &Actor, c: &Card, refs: &[&str]) -> Result<Card, BoardError> {
    let edit = Edit {
        log_refs: Some(refs.iter().map(|r| (*r).to_owned()).collect()),
        ..Edit::default()
    };
    b.edit_at(c.id, who, None, &edit)
}

#[test]
fn a_card_stores_the_pointer_and_shows_the_live_text() {
    let (b, fake, nano, card) = setup();
    fake.set("D1004", Ok(Some(entry("use REST")))).expect("ref");
    let c = point(&b, &nano, &card, &["D1004"]).expect("point");
    assert_eq!(c.log_refs.len(), 1);
    let json = serde_json::to_string(&c).expect("json");
    assert!(
        json.contains("\"D1004\"") && !json.contains("use REST"),
        "text must not be stored"
    );
    let shown = b.resolve_logs(&c);
    assert_eq!(shown[0]["status"], "live");
    assert_eq!(shown[0]["text"], "use REST");
}

#[test]
fn an_unknown_ref_is_shown_as_unknown() {
    let (b, _fake, nano, card) = setup();
    let c = point(&b, &nano, &card, &["D1999"]).expect("accepted");
    assert_eq!(b.resolve_logs(&c)[0]["status"], "unknown");
}

#[test]
fn a_superseded_decision_names_its_successor() {
    let (b, fake, nano, card) = setup();
    let mut old = entry("old");
    old.live = false;
    old.superseded_by = Some("D1005".into());
    fake.set("D1004", Ok(Some(old))).expect("ref");
    let c = point(&b, &nano, &card, &["D1004"]).expect("point");
    let shown = &b.resolve_logs(&c)[0];
    assert_eq!(
        (shown["status"].as_str(), shown["superseded_by"].as_str()),
        (Some("superseded"), Some("D1005"))
    );
}

#[test]
fn an_unreachable_log_is_shown_not_dropped() {
    let (b, fake, nano, card) = setup();
    fake.set("D1004", Err("remind-me: connection refused".into()))
        .expect("ref");
    let c = point(&b, &nano, &card, &["D1004", "rusty_term D44"]).expect("point");
    let shown = b.resolve_logs(&c);
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0]["status"], "unreachable");
    assert_eq!(shown[0]["detail"], "remind-me: connection refused");
}

#[test]
fn no_log_configured_means_unreachable() {
    let b = Board::with_clock(MemStore::default(), Roles::default(), || NOW);
    let nano = b.roles().actor("nano", "human").expect("role");
    let card = b.add(&nano, "c", "", vec![]).expect("add");
    let c = point(&b, &nano, &card, &["D1004"]).expect("point");
    assert_eq!(b.resolve_logs(&c)[0]["status"], "unreachable");
}

#[test]
fn bad_refs_are_refused_and_nothing_is_saved() {
    let (b, _fake, nano, card) = setup();
    for bad in [&["D44"][..], &["nonsense"], &["D1004", "D1004"]] {
        assert!(
            matches!(
                point(&b, &nano, &card, bad),
                Err(BoardError::InvalidOwned(_))
            ),
            "{bad:?}"
        );
    }
    assert!(b.get(card.id).expect("card").log_refs.is_empty());
}

#[test]
fn an_open_blocking_question_flags_the_card_once_looked_up() {
    let (b, fake, nano, card) = setup();
    let mut q = entry("which store?");
    q.blocking = true;
    fake.set("Q1007", Ok(Some(q.clone()))).expect("ref");
    let c = point(&b, &nano, &card, &["Q1007"]).expect("point");
    assert!(
        !b.log_blocked(&c),
        "nothing looked up yet: the list never calls the log"
    );
    assert_eq!(b.resolve_logs(&c)[0]["status"], "open");
    assert!(b.log_blocked(&c));
    q.answered_by = Some("D1008".into());
    fake.set("Q1007", Ok(Some(q))).expect("ref");
    let other = Cached::new(Arc::clone(&fake), Duration::from_secs(60));
    assert!(!rusty_mill_board::logref::is_open_blocker(
        &c.log_refs[0],
        &other.lookup(&c.log_refs[0])
    ));
}

#[test]
fn clearing_the_list_removes_the_pointers() {
    let (b, _fake, nano, card) = setup();
    let c = point(&b, &nano, &card, &["D1004"]).expect("point");
    assert!(
        point(&b, &nano, &c, &[])
            .expect("clear")
            .log_refs
            .is_empty()
    );
}

/// One canned HTTP answer on a loopback port; returns the base URL and the request it saw.
fn serve_once(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let seen = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 4096];
        let n = s.read(&mut buf).expect("read");
        s.write_all(reply.as_bytes()).expect("write");
        String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    (url, seen)
}

#[test]
fn the_rest_adapter_reads_a_decision_with_a_bearer_token() {
    use rusty_mill_board::logref::{LogRef, RemindMeLog};
    let body = r#"[{"id":"mem_1","content":"one global log","project":"rusty-remind-me","deleted_at":null,"superseded_by":null,"metadata":{"decision_ref":"D1001"}}]"#;
    let (url, seen) = serve_once("200 OK", body);
    let log = RemindMeLog::new(&url, "s3cret").expect("log");
    let got = log
        .lookup(&LogRef::parse("D1001").expect("ref"))
        .expect("reachable")
        .expect("found");
    assert_eq!(got.text, "one global log");
    let request = seen.join().expect("request");
    assert!(
        request.starts_with("GET /api/memories?tags=D1001 "),
        "{request}"
    );
    assert!(
        request
            .to_lowercase()
            .contains("authorization: bearer s3cret")
    );
}

#[test]
fn the_rest_adapter_reports_a_failing_log_as_unreachable() {
    use rusty_mill_board::logref::{LogRef, RemindMeLog};
    let (url, _seen) = serve_once("503 Service Unavailable", "down");
    let log = RemindMeLog::new(&url, "t").expect("log");
    let err = log
        .lookup(&LogRef::parse("D1001").expect("ref"))
        .expect_err("503");
    assert!(err.contains("503"), "{err}");
    let dead = RemindMeLog::new("http://127.0.0.1:1", "t").expect("log");
    assert!(dead.lookup(&LogRef::parse("D1001").expect("ref")).is_err());
}
