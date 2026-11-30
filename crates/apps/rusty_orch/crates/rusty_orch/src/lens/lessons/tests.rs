#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use orch_lens::lesson::Trigger;
use rusty_bbp::history::{Change as BbpChange, History, Rule as BbpRule, Step as BbpStep};
use rusty_bbp::{
    ClaimBody, ClaimStatus, Direction, EvidenceKind, MarkOutcome, PrincipalId, Rev, Stakes,
};
use std::collections::BTreeMap;

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

const FULL: [&str; 15] = [
    "lessons",
    "--bbp",
    "b",
    "--dir",
    "/d",
    "--task",
    "t",
    "--state",
    "/s",
    "--config",
    "c.json",
    "--repo-path",
    "/r",
    "--remind-me",
    "http://127.0.0.1:9",
];

#[test]
fn lessons_options_parse() {
    assert_eq!(
        options(args(&FULL)),
        Ok(Options {
            bbp: PathBuf::from("b"),
            dir: PathBuf::from("/d"),
            task: "t".to_owned(),
            state: PathBuf::from("/s"),
            config: PathBuf::from("c.json"),
            repo: PathBuf::from("/r"),
            remind_me: Some("http://127.0.0.1:9".to_owned()),
        })
    );
    assert_eq!(options(args(&FULL[..13])).expect("parses").remind_me, None);
    assert_eq!(options(args(&["lessons", "-h"])), Err(ArgsError::Help));
    for bad in [
        &FULL[..11],
        &["lessons", "--bbp", "b", "--bbp", "c"][..],
        &["lessons", "--task"][..],
        &["lessons", "--task", "--dir"][..],
        &["lessons", "x"][..],
    ] {
        assert!(
            matches!(options(args(bad)), Err(ArgsError::Usage(_))),
            "{bad:?}"
        );
    }
}

fn bbp_step(rev: u64, epoch: u32, status: ClaimStatus, change: BbpChange) -> BbpStep {
    BbpStep {
        rev: Rev(rev),
        change,
        status,
        score: 0,
        confidence: 0,
        epoch,
    }
}

fn status(from: ClaimStatus, rule: BbpRule) -> BbpChange {
    BbpChange::Status {
        from,
        rule,
        woke: vec![],
        holdout: None,
    }
}

fn history(id: u64, answers: Option<u64>, steps: Vec<BbpStep>) -> String {
    let h = History {
        claim: MsgId(id),
        author: PrincipalId("a".into()),
        body: ClaimBody {
            text: format!("Claim {id}\nmore"),
            domains: vec!["storage".to_owned()],
            deps: vec![],
            answers: answers.map(MsgId),
            supersedes: None,
            stakes: Stakes::Low,
            reversible: true,
        },
        steps,
    };
    rusty_serde::json::to_string(&h).expect("json")
}

/// A candidate dropped by the line on executed counter evidence.
fn dropped_by_line(id: u64) -> String {
    history(
        id,
        Some(2),
        vec![
            bbp_step(5, 1, ClaimStatus::Open, BbpChange::Posted),
            bbp_step(
                6,
                1,
                ClaimStatus::Open,
                BbpChange::Evidence {
                    msg: MsgId(7),
                    author: PrincipalId("red".into()),
                    kind: EvidenceKind::Executed,
                    direction: Direction::Counter,
                    delta: -2,
                    scoring: true,
                    refs: vec![],
                },
            ),
            bbp_step(
                8,
                1,
                ClaimStatus::Dropped,
                status(
                    ClaimStatus::Open,
                    BbpRule::DropLine {
                        drop_at: -2,
                        counter_authors: 1,
                        min_authors: 1,
                    },
                ),
            ),
        ],
    )
}

/// A candidate dropped when a human chose another answer.
fn dropped_by_choose(id: u64) -> String {
    history(
        id,
        Some(2),
        vec![bbp_step(
            9,
            1,
            ClaimStatus::Dropped,
            status(ClaimStatus::Open, BbpRule::Choose { question: MsgId(2) }),
        )],
    )
}

/// An accepted claim acted on through `reference`, mark done.
fn merged(id: u64, reference: &str) -> String {
    history(
        id,
        None,
        vec![
            bbp_step(
                10,
                1,
                ClaimStatus::Accepted,
                status(ClaimStatus::Open, BbpRule::Human { accept: true }),
            ),
            bbp_step(
                11,
                1,
                ClaimStatus::Accepted,
                BbpChange::Acting {
                    mark: 3,
                    reference: reference.to_owned(),
                },
            ),
            bbp_step(
                12,
                1,
                ClaimStatus::Accepted,
                BbpChange::ActionResult {
                    mark: 3,
                    outcome: MarkOutcome::Done,
                },
            ),
        ],
    )
}

#[test]
fn bbp_why_json_reads_as_a_lesson_claim() {
    let c = claim(4, &dropped_by_line(4)).expect("claim");
    assert_eq!(c.text, "Claim 4\nmore");
    assert_eq!(
        (c.answers, c.domains.as_slice()),
        (Some(2), &["storage".to_owned()][..])
    );
    assert_eq!(
        c.steps[1].change,
        Change::Evidence {
            msg: 7,
            executed_counter: true,
            scoring: true
        }
    );
    assert!(c.steps[2].dropped);
    assert_eq!(lesson::drop_line(&c).map(|f| f.rev), Some(8));
    let c = claim(5, &dropped_by_choose(5)).expect("claim");
    assert_eq!(lesson::choose(&c).map(|f| f.rev), Some(9));
    let c = claim(6, &merged(6, "abc")).expect("claim");
    assert_eq!(
        lesson::merges(&c),
        [lesson::Merge {
            rev: 12,
            reference: "abc".to_owned()
        }]
    );
    assert!(claim(4, "{}").is_err());
    assert!(claim(
        4,
        r#"{"body":{"text":"x","domains":[]},"steps":[{"rev":1}]}"#
    )
    .is_err());
}

/// One remind-me in memory, shared by every task instance: ids by exact
/// key, and an error the next add fails with.
#[derive(Default)]
struct Fake {
    stored: BTreeMap<String, String>,
    added: Vec<Lesson>,
    fail_add: Option<SendError>,
}

impl Memories for Fake {
    fn add(&mut self, l: &Lesson) -> Result<String, SendError> {
        if let Some(e) = self.fail_add.take() {
            return Err(e);
        }
        let id = format!("mem_{}", self.added.len());
        self.stored.insert(l.key.clone(), id.clone());
        self.added.push(l.clone());
        Ok(id)
    }
    fn find(&mut self, key: &str) -> Result<Option<String>, String> {
        Ok(self.stored.get(key).cloned())
    }
}

fn temp(label: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orch-lessons-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("dir");
    d
}

fn a_lesson() -> Lesson {
    lesson_on("b")
}

/// The same lesson on the task instance `board`.
fn lesson_on(board: &str) -> Lesson {
    let c = claim(5, &dropped_by_choose(5)).expect("claim");
    let f = lesson::choose(&c).expect("fires");
    let instance = lesson::instance(board);
    lesson::lesson("t", &instance, &c, &f, orch_lens::DataClass::Internal)
}

fn sent(store: &Store, board: &str) -> Option<Sent> {
    store
        .lesson(board, 5, Trigger::Choose)
        .expect("read")
        .map(|w| w.sent)
}

#[test]
fn a_lesson_is_written_once_and_then_reported_already() {
    let d = temp("once");
    let mut store = Store::open(&d).expect("store");
    let mut m = Fake::default();
    let l = a_lesson();
    assert_eq!(
        write(&mut store, "b", &l, &mut m),
        Outcome::Written("mem_0".to_owned())
    );
    assert_eq!(
        write(&mut store, "b", &l, &mut m),
        Outcome::Already("mem_0".to_owned())
    );
    assert_eq!(m.added.len(), 1);
    assert_eq!(sent(&store, "b"), Some(Sent::Written("mem_0".to_owned())));
    let _ = std::fs::remove_dir_all(&d);
}

/// A send that may have landed: the row stays pending, and the next run
/// looks it up instead of sending again.
#[test]
fn a_possibly_sent_lesson_is_looked_up_never_resent() {
    let d = temp("pending");
    let mut store = Store::open(&d).expect("store");
    let l = a_lesson();
    let mut down = Fake {
        fail_add: Some(SendError::Unknown("connection reset".to_owned())),
        ..Fake::default()
    };
    assert_eq!(
        write(&mut store, "b", &l, &mut down),
        Outcome::Failed("may have been sent: connection reset".to_owned())
    );
    assert_eq!(sent(&store, "b"), Some(Sent::Pending));
    // Not in remind-me: unsure, still pending, nothing sent.
    let mut empty = Fake::default();
    let unsure = write(&mut store, "b", &l, &mut empty);
    assert_eq!(unsure, Outcome::Unsure);
    assert!(unsure.unresolved(), "automation sees it");
    assert!(empty.added.is_empty());
    assert_eq!(sent(&store, "b"), Some(Sent::Pending));
    // It had landed: found and recorded.
    let mut landed = Fake::default();
    landed.stored.insert(l.key.clone(), "mem_9".to_owned());
    assert_eq!(
        write(&mut store, "b", &l, &mut landed),
        Outcome::Found("mem_9".to_owned())
    );
    assert!(landed.added.is_empty());
    assert_eq!(
        write(&mut store, "b", &l, &mut landed),
        Outcome::Already("mem_9".to_owned())
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A request that provably never left is recorded unsent and sent on the
/// next run.
#[test]
fn a_definitely_unsent_lesson_is_sent_again() {
    let d = temp("unsent");
    let mut store = Store::open(&d).expect("store");
    let l = a_lesson();
    let mut m = Fake {
        fail_add: Some(SendError::Unsent("connection refused".to_owned())),
        ..Fake::default()
    };
    let unsent = write(&mut store, "b", &l, &mut m);
    assert_eq!(unsent, Outcome::Unsent("connection refused".to_owned()));
    assert!(unsent.unresolved(), "automation sees it");
    assert_eq!(sent(&store, "b"), Some(Sent::Unsent));
    assert!(m.added.is_empty());
    assert_eq!(
        write(&mut store, "b", &l, &mut m),
        Outcome::Written("mem_0".to_owned())
    );
    assert_eq!(sent(&store, "b"), Some(Sent::Written("mem_0".to_owned())));
    assert_eq!(m.added.len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

/// Two BBP directories with the same task name, claim and trigger, against
/// one remind-me: each writes its own lesson, and a pending row of one
/// never confirms the other's memory.
#[test]
fn two_task_instances_never_confirm_each_others_lesson() {
    let d = temp("instances");
    let mut store = Store::open(&d).expect("store");
    let (a, b) = (lesson_on("/srv/a\0t"), lesson_on("/srv/b\0t"));
    assert_ne!(a.key, b.key);
    let mut m = Fake::default();
    assert_eq!(
        write(&mut store, "/srv/a\0t", &a, &mut m),
        Outcome::Written("mem_0".to_owned())
    );
    m.fail_add = Some(SendError::Unknown("reset".to_owned()));
    assert!(matches!(
        write(&mut store, "/srv/b\0t", &b, &mut m),
        Outcome::Failed(_)
    ));
    // b's pending row looks up b's key only: a's memory doesn't confirm it.
    assert_eq!(write(&mut store, "/srv/b\0t", &b, &mut m), Outcome::Unsure);
    assert_eq!(sent(&store, "/srv/b\0t"), Some(Sent::Pending));
    assert_eq!(
        sent(&store, "/srv/a\0t"),
        Some(Sent::Written("mem_0".to_owned()))
    );
    assert_eq!(m.added.len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_reference_that_looks_like_an_option_never_reaches_git() {
    let fake = orch_cli::fake::FakeCommand::ok("deadbeef");
    assert_eq!(commit(&fake, Path::new("/r"), "--all"), Ok(None));
    assert_eq!(commit(&fake, Path::new("/r"), ""), Ok(None));
    assert!(fake.calls.lock().expect("calls").is_empty());
}

/// End to end with a script for `bbp`, a real git repository and remind-me
/// in memory: each trigger writes one lesson, a sensitive domain makes its
/// lesson sensitive, an unresolvable merge is skipped, and a second run
/// writes nothing new.
#[cfg(unix)]
#[test]
fn run_writes_each_trigger_once() {
    use crate::lens::record::tests::retry_locked;
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;
    let d = temp("run");
    let (dir, state, repo) = (d.join("bbp"), d.join("state"), d.join("repo"));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::create_dir_all(&repo).expect("repo");
    let git = |date: &str, a: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(a)
            .env("GIT_COMMITTER_DATE", date)
            .env("GIT_AUTHOR_DATE", date)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout)
            .expect("utf8")
            .trim()
            .to_owned()
    };
    git("1700000000 +0000", &["init", "-q"]);
    git(
        "1700000000 +0000",
        &["commit", "-q", "--allow-empty", "-m", "base"],
    );
    git(
        "1700000000 +0000",
        &["commit", "-q", "--allow-empty", "-m", "feature"],
    );
    let sha = git("1700000000 +0000", &["rev-parse", "HEAD"]);
    git("1700000000 +0000", &["tag", "merged-6"]);
    // A harmless mention first: not a revert, so it neither fires nor hides
    // the true revert after it.
    let mention = format!("docs: git writes \"This reverts commit {sha}.\" on a revert");
    git(
        "1700086400 +0000",
        &["commit", "-q", "--allow-empty", "-m", &mention],
    );
    let msg = format!("Revert \"feature\"\n\nThis reverts commit {sha}.");
    git(
        "1700259200 +0000",
        &["commit", "-q", "--allow-empty", "-m", &msg],
    );
    let revert = git("1700259200 +0000", &["rev-parse", "HEAD"]);
    for (id, json) in [
        (4, dropped_by_line(4)),
        (5, dropped_by_choose(5)),
        (6, merged(6, "merged-6")),
        (7, merged(7, "no-such-ref")),
    ] {
        std::fs::write(dir.join(format!("why-{id}.json")), json).expect("why");
    }
    let bbp = d.join("bbp.sh");
    let script = r#"#!/bin/sh
case "$1" in
  claims) echo '[{"id":4},{"id":"msg:5"},{"id":6},{"id":7}]' ;;
  why) cat "$3/why-$7.json" ;;
  *) exit 3 ;;
esac
"#;
    std::fs::write(&bbp, script).expect("script");
    std::fs::set_permissions(&bbp, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let config = d.join("lens.json");
    let text = r#"{
      "providers": {"codex": {"kind": "codex-cli", "context_tokens": 32768,
                              "price": {"input": 0, "output": 0, "cached_input": 0}}},
      "ceilings": {"experiment_usd": 0, "task_usd": 0, "task_calls": 10},
      "domain_classes": {"storage": "sensitive"},
      "lenses": [{"id": "adversary", "prompt": "p", "domains": ["*"],
                  "may_post": {"evidence": ["counter"]},
                  "models": {"routine": ["codex"], "contested": ["codex"]}}]
    }"#;
    std::fs::write(&config, text).expect("config");
    let o = Options {
        bbp,
        dir,
        task: "t".to_owned(),
        state,
        config,
        repo,
        remind_me: None,
    };
    let mut m = Fake::default();
    let out = retry_locked(|| run_with(&o, &StdCommand, &mut m)).expect("ran");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 4, "{out}");
    let board = crate::lens::run::board(&o.dir, "t").expect("board");
    let i = lesson::instance(&board);
    assert!(
        lines[0].contains(&format!(
            r#""key":"lesson:t:{i}:7:revert","outcome":"skipped""#
        )),
        "{out}"
    );
    let keys: Vec<&str> = m.added.iter().map(|l| l.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            format!("lesson:t:{i}:4:drop-line"),
            format!("lesson:t:{i}:5:choose"),
            format!("lesson:t:{i}:6:revert")
        ]
    );
    assert!(m.added.iter().all(|l| l.sensitive), "storage is sensitive");
    assert!(
        m.added[2].content.contains(&format!(
            "merged as {sha} and reverted by {revert} after 3 days"
        )),
        "{}",
        m.added[2].content
    );
    let again = retry_locked(|| run_with(&o, &StdCommand, &mut m)).expect("ran again");
    assert_eq!(
        again.matches(r#""outcome":"already""#).count(),
        3,
        "{again}"
    );
    assert_eq!(m.added.len(), 3, "nothing resent");
    let _ = std::fs::remove_dir_all(&d);
}
