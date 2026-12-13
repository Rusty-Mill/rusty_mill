//! The GitHub adapter against a recording mock server: the exact requests
//! sent, pagination, PR filtering and error mapping.

use std::cell::Cell;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rusty_mill_board::api::Shared;
use rusty_mill_board::board::{Board, Roles};
use rusty_mill_board::github::{GithubConfig, GithubForge, GithubMerged};
use rusty_mill_board::mergewatch::MergedPulls;
use rusty_mill_board::projects::Projects;
use rusty_mill_board::store::{MemStore, Store};
use rusty_mill_board::sync::{Forge, SyncError, reconcile};
use rusty_mill_board::syncer::Syncer;

/// What the mock saw: request line, lowercase headers, body.
#[derive(Debug, Clone)]
struct Seen {
    line: String,
    headers: String,
    body: String,
}

/// Serve `(status, body)` pairs in order, one connection each; returns the
/// base URL and the shared request log.
fn mock(replies: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<Seen>>>) {
    mock_with(replies, |_| {})
}

/// [`mock`], running `before_reply` on each request line once it is logged.
fn mock_with(
    replies: Vec<(u16, String)>,
    before_reply: impl Fn(&str) + Send + 'static,
) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&log);
    thread::spawn(move || {
        for (status, body) in replies {
            let (mut sock, _) = listener.accept().expect("accept");
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head_end, want) = loop {
                let n = sock.read(&mut chunk).expect("read");
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    break (i + 4, len);
                }
                assert!(n > 0, "closed before headers");
            };
            while buf.len() < head_end + want {
                let n = sock.read(&mut chunk).expect("read body");
                assert!(n > 0, "closed before body");
                buf.extend_from_slice(&chunk[..n]);
            }
            let head = String::from_utf8_lossy(&buf[..head_end - 4]).into_owned();
            let (line, headers) = head.split_once("\r\n").unwrap_or((&head, ""));
            seen.lock().expect("log").push(Seen {
                line: line.to_owned(),
                headers: headers.to_lowercase(),
                body: String::from_utf8_lossy(&buf[head_end..]).into_owned(),
            });
            before_reply(line);
            let reason = if status == 200 { "OK" } else { "Error" };
            let reply = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(reply.as_bytes()).expect("reply");
        }
    });
    (base, log)
}

fn forge(base: &str) -> GithubForge {
    GithubForge::new(GithubConfig::new(base, "o/r", "s3cret").expect("config")).expect("forge")
}

fn issue_json(n: u64, title: &str, labels: &[&str], state: &str) -> String {
    let labels: Vec<_> = labels
        .iter()
        .map(|l| format!(r#"{{"name":"{l}"}}"#))
        .collect();
    format!(
        r#"{{"number":{n},"title":"{title}","body":null,"labels":[{}],"state":"{state}","updated_at":"2026-10-13T14:48:34Z"}}"#,
        labels.join(",")
    )
}

#[test]
fn unlinked_card_creates_an_issue_with_the_right_request() {
    let (base, log) = mock(vec![
        (200, "[]".into()),
        (
            201,
            issue_json(1, "Ship", &["board:backlog", "bbp"], "open"),
        ),
    ]);
    let board: Shared = Board::new(Box::new(MemStore::default()), Roles::default());
    let human = board.roles().actor("nano", "human").expect("role");
    let card = board
        .add(&human, "Ship", "details", vec!["bbp".into()])
        .expect("add");

    let report = reconcile(&board, &forge(&base)).expect("sync");
    assert_eq!(report.issues_created, 1);
    assert_eq!(board.get(card.id).expect("card").issue, Some(1));

    let log = log.lock().expect("log");
    assert_eq!(
        log[0].line,
        "GET /repos/o/r/issues?state=all&per_page=100&page=1 HTTP/1.1"
    );
    assert!(log[0].headers.contains("authorization: bearer s3cret"));
    assert!(
        log[0]
            .headers
            .contains("accept: application/vnd.github+json")
    );
    assert!(log[0].headers.contains("user-agent: rusty_mill_board"));
    assert_eq!(log[1].line, "POST /repos/o/r/issues HTTP/1.1");
    let body: serde_json::Value = serde_json::from_str(&log[1].body).expect("json body");
    assert_eq!(body["title"], "Ship");
    let sent = body["body"].as_str().expect("body");
    assert!(sent.starts_with("details"), "{sent}");
    assert!(
        sent.contains(&format!("<!-- mill-board:card={} text=", card.id)) && sent.ends_with("-->"),
        "the issue carries a hidden marker naming its card and creation text, so a retry can adopt it: {sent}"
    );
    assert_eq!(body["labels"], serde_json::json!(["board:backlog", "bbp"]));
}

#[test]
fn pull_requests_are_skipped_and_pages_are_followed() {
    let item = |n: u64| issue_json(n, "i", &[], "open");
    let page1: Vec<String> = (1..=100).map(item).collect();
    // The last entry of page 2 is a pull request: the issues API lists those too.
    let pr = r#"{"number":102,"title":"pr","body":"","labels":[],"state":"open","updated_at":"2026-10-13T14:48:34Z","pull_request":{}}"#;
    let page2 = [item(101), pr.to_owned()];
    let (base, log) = mock(vec![
        (200, format!("[{}]", page1.join(","))),
        (200, format!("[{}]", page2.join(","))),
    ]);

    let issues = forge(&base).list_issues().expect("list");
    assert_eq!(issues.len(), 101);
    assert!(issues.iter().all(|i| i.number != 102));
    assert!(log.lock().expect("log")[1].line.contains("page=2"));
}

#[test]
fn done_card_without_issue_is_created_then_closed() {
    use rusty_mill_board::sync::Draft;
    let (base, log) = mock(vec![
        (201, issue_json(7, "t", &["board:done"], "open")),
        (200, issue_json(7, "t", &["board:done"], "closed")),
    ]);
    let draft = Draft {
        title: "t".into(),
        body: String::new(),
        labels: vec!["board:done".into()],
        closed: true,
    };
    let issue = forge(&base).create_issue(&draft).expect("create");
    assert!(issue.closed);
    let log = log.lock().expect("log");
    assert!(log[0].line.starts_with("POST /repos/o/r/issues "));
    assert!(log[1].line.starts_with("PATCH /repos/o/r/issues/7 "));
    assert!(log[1].body.contains(r#""state":"closed""#));
}

#[test]
fn api_errors_name_the_status_and_never_the_token() {
    let (base, _) = mock(vec![(
        403,
        r#"{"message":"Resource not accessible"}"#.into(),
    )]);
    let err = forge(&base).list_issues().expect_err("403");
    let SyncError::Forge(msg) = &err else {
        panic!("{err}")
    };
    assert!(
        msg.contains("403") && msg.contains("Resource not accessible"),
        "{msg}"
    );
    assert!(!msg.contains("s3cret"));
}

/// A syncer for a board holding one card with no issue, its repository registered as `o/r`.
fn mirror_rig() -> Syncer {
    let projects = Projects::parse(r#"{"version":2,"repos":{"r":{"github":"o/r"}},"projects":{}}"#)
        .expect("projects");
    let board: Arc<Shared> = Arc::new(
        Board::new(
            Box::new(MemStore::default()) as Box<dyn Store>,
            Roles::default(),
        )
        .with_projects(projects),
    );
    let human = board.roles().actor("nano", "human").expect("role");
    board.add(&human, "Ship", "details", vec![]).expect("add");
    Syncer::new(board)
}

fn start(syncer: &Syncer, base: &str, issue_sync: bool) {
    let config = GithubConfig::new(base, "o/r", "s3cret").expect("config");
    syncer
        .start(config, "o/r", Duration::from_secs(3600), false, issue_sync)
        .expect("start");
}

fn lines(log: &Mutex<Vec<Seen>>) -> Vec<String> {
    log.lock()
        .expect("log")
        .iter()
        .map(|s| s.line.clone())
        .collect()
}

/// Wait for `count` requests, then long enough for any that would follow them.
fn settled(log: &Mutex<Vec<Seen>>, count: usize) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while log.lock().expect("log").len() < count && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(500));
    lines(log)
}

/// A mock that answers empty lists but holds the first request starting with `prefix` until
/// the returned sender is used.
fn held_mock(prefix: &'static str) -> (String, Arc<Mutex<Vec<Seen>>>, Sender<()>) {
    let (release, gate) = channel::<()>();
    let held = Cell::new(false);
    let (base, log) = mock_with(vec![(200, "[]".into()); 6], move |line| {
        if line.starts_with(prefix) && !held.replace(true) {
            // A dropped sender (the test failed) releases it too.
            let _ = gate.recv_timeout(Duration::from_secs(10));
        }
    });
    (base, log, release)
}

fn issue_writes(lines: &[String]) -> usize {
    lines
        .iter()
        .filter(|l| !l.starts_with("GET ") && l.contains("/issues"))
        .count()
}

#[test]
fn without_issue_sync_only_merged_pull_requests_are_read() {
    let (base, log) = mock(vec![(200, "[]".into()); 4]);
    let syncer = mirror_rig();
    start(&syncer, &base, false);
    let lines = settled(&log, 1);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("GET /repos/o/r/pulls?"), "{lines:?}");
}

#[test]
fn with_issue_sync_an_unlinked_card_is_sent_as_an_issue() {
    let (base, log) = mock(vec![(200, "[]".into()); 4]);
    let syncer = mirror_rig();
    start(&syncer, &base, true);
    let lines = settled(&log, 3);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("POST /repos/o/r/issues")),
        "{lines:?}"
    );
}

#[test]
fn a_run_replaced_during_its_merge_watch_never_mirrors() {
    let (base, log, release) = held_mock("GET /repos/o/r/pulls?");
    let syncer = mirror_rig();
    start(&syncer, &base, true);
    assert_eq!(settled(&log, 1).len(), 1);
    // Returns while the old run still waits on its pull requests.
    start(&syncer, &base, false);
    release.send(()).expect("release");
    let lines = settled(&log, 2);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().all(|l| l.contains("/pulls?")), "{lines:?}");
}

#[test]
fn turning_the_mirror_off_waits_for_a_run_that_is_mirroring() {
    let (base, log, release) = held_mock("GET /repos/o/r/issues?");
    let syncer = Arc::new(mirror_rig());
    start(&syncer, &base, true);
    assert_eq!(settled(&log, 2).len(), 2);
    let replacing = {
        let (syncer, base) = (Arc::clone(&syncer), base.clone());
        thread::spawn(move || start(&syncer, &base, false))
    };
    thread::sleep(Duration::from_millis(500));
    assert!(
        !replacing.is_finished(),
        "returned while a run was mirroring"
    );
    release.send(()).expect("release");
    replacing.join().expect("replaced");
    let lines = settled(&log, 3);
    assert_eq!(issue_writes(&lines), 0, "{lines:?}");
    assert_eq!(lines.len(), 3, "{lines:?}");
}

#[test]
fn a_page_of_pull_requests_over_a_mebibyte_is_read() {
    let body = "x".repeat(2 * 1024 * 1024);
    let page = format!(
        r#"[{{"html_url":"https://github.com/o/r/pull/1","body":"{body}","merged_at":"2026-10-13T14:48:34Z","updated_at":"2026-10-13T14:48:34Z","author_association":"OWNER","base":{{"ref":"main","repo":{{"default_branch":"main"}}}}}}]"#
    );
    let (base, _) = mock(vec![(200, page)]);
    let pulls = GithubMerged::new(&base, "s3cret").expect("adapter");
    let got = pulls.recent_merged("o/r").expect("read");
    assert_eq!(got.prs.len(), 1);
}
