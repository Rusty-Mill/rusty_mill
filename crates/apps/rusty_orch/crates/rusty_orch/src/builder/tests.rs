//! #1318 S5: `builder run`'s command line, prompt, row and store helpers;
//! the Linux adapter's pure parts are in `live`'s tests.

use orch_lens::builder::{End, Phase, Session};
use orch_lens::card::Card;
use orch_lens::DataClass;
use rusty_bbp::{ArtId, ClaimStatus, MsgId, Stakes};
use rusty_json::Value;

use std::collections::BTreeMap;

use super::*;

fn argv(extra: &[&str]) -> Vec<String> {
    let base = [
        "run",
        "cfg.json",
        "--bbp",
        "bbp",
        "--dir",
        "/d",
        "--task",
        "t",
        "--claim",
        "7",
        "--state",
        "/s",
        "--repo",
        "/r",
        "--base",
        "main",
        "--cgroup-parent",
        "/sys/fs/cgroup/x",
        "--slots",
        "/slots",
        "--mux-ctl",
        "rusty-mux-ctl",
        "--token-key",
        "/k/orch.pem",
        "--token-kid",
        "orch-1",
        "--lens-policy",
        "/p/builder-rust.toml",
        "--gateway",
        "127.0.0.1:18412",
    ];
    base.iter().chain(extra).map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_command_line_parses_with_defaults() {
    let o = options(argv(&["--read", "/opt/node", "--read", "/home/n/.cargo"])).expect("parse");
    assert_eq!(o.claim, MsgId(7));
    assert_eq!(o.jail, PathBuf::from("lel-jail"));
    assert_eq!(o.mux_socket, None);
    assert_eq!(
        o.read,
        [PathBuf::from("/opt/node"), PathBuf::from("/home/n/.cargo")]
    );
    assert_eq!(o.cgroup_parent, PathBuf::from("/sys/fs/cgroup/x"));
    assert_eq!(
        o.token,
        TokenFlags {
            key: PathBuf::from("/k/orch.pem"),
            kid: "orch-1".to_owned(),
            policy: PathBuf::from("/p/builder-rust.toml"),
        }
    );
    assert_eq!(o.gateway, "127.0.0.1:18412".parse().expect("addr"));
}

/// `argv` without `flag` and its value.
fn argv_without(flag: &str) -> Vec<String> {
    let mut a = argv(&[]);
    let at = a.iter().position(|f| f == flag).expect("flag in argv");
    a.drain(at..=at + 1);
    a
}

#[test]
fn the_gateway_and_token_flags_are_each_required() {
    for flag in ["--token-key", "--token-kid", "--lens-policy", "--gateway"] {
        let err = options(argv_without(flag)).expect_err(flag);
        assert!(
            matches!(&err, ArgsError::Usage(m) if m == &format!("{flag} is required")),
            "{flag}: {err:?}"
        );
    }
}

#[test]
fn the_gateway_is_a_literal_address_with_a_port() {
    for bad in [
        "localhost:18412",
        "127.0.0.1",
        "127.0.0.1:0",
        "http://127.0.0.1:18412",
    ] {
        let mut a = argv_without("--gateway");
        a.extend(["--gateway".to_owned(), bad.to_owned()]);
        let err = options(a).expect_err(bad);
        assert!(
            matches!(&err, ArgsError::Usage(m) if m.contains("not a literal ip:port")),
            "{bad}: {err:?}"
        );
    }
    let mut a = argv_without("--gateway");
    a.extend(["--gateway".to_owned(), "[::1]:9".to_owned()]);
    assert_eq!(
        options(a).expect("v6").gateway,
        "[::1]:9".parse().expect("addr")
    );
}

#[test]
fn rerun_parses_like_run_and_only_run_is_not_a_rerun() {
    assert!(!options(argv(&[])).expect("run").rerun);
    let mut a = argv(&[]);
    a[0] = "rerun".into();
    assert!(options(a).expect("rerun").rerun);
}

#[cfg(target_os = "linux")]
#[test]
fn a_rerun_needs_an_earlier_ended_session_on_the_claim() {
    let ok = [ended(1, End::Aborted)];
    assert!(check_rerun(&ok, MsgId(7)).is_ok());
    let err = check_rerun(&ok, MsgId(8)).expect_err("other claim");
    assert!(err.contains("no earlier session"), "{err}");
    assert!(check_rerun(&[], MsgId(7)).is_err());
    for live in [Phase::Admitted, Phase::Running] {
        let both = [ended(1, End::Aborted), session(2, live)];
        let err = check_rerun(&both, MsgId(7)).expect_err("live");
        assert!(err.contains("still has a live session"), "{err}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_rerun_refusal_before_any_effect_creates_nothing() {
    let r = Reader::new("rerun-empty");
    let board = "b";
    let rows = read_sessions(&r.o.state, board).expect("empty state");
    assert!(check_rerun(&rows, MsgId(7)).is_err());
    assert!(r.snapshot().is_empty(), "no lock or table was made");
}

#[test]
fn a_bad_command_line_is_a_usage_error() {
    let usage = |a: Vec<String>| matches!(options(a), Err(ArgsError::Usage(_)));
    assert!(usage(argv(&["--claim", "8"])), "duplicate flag");
    let mut a = argv(&[]);
    a[9] = "seven".into();
    assert!(usage(a), "claim not a number");
    let a: Vec<String> = argv(&[]).into_iter().take(20).collect();
    assert!(usage(a), "--mux-ctl missing");
    assert!(usage(argv(&["--wat"])));
    assert!(matches!(
        options(["--help".to_owned()]),
        Err(ArgsError::Help)
    ));
}

#[test]
fn the_prompt_names_the_claim_and_the_submit_marker() {
    let card = Card {
        id: MsgId(7),
        author: rusty_bbp::PrincipalId("architect".to_owned()),
        text: "Hash by size first".to_owned(),
        domains: vec!["dedup".to_owned()],
        status: ClaimStatus::Open,
        score: 0,
        accept_at: 8,
        epoch: 0,
        stakes: Stakes::Medium,
        reversible: true,
        answers: None,
        deps: vec![],
        spent: 0,
        budget: 16,
        evidence: vec![],
        candidates: vec![],
        current: None,
        built: false,
        exhausted: false,
        class: DataClass::Internal,
    };
    let p = prompt(&card, Path::new("/wt/7/1"));
    assert_eq!(p, builder_prompt(&card, &[], false, Path::new("/wt/7/1")));
    assert!(p.contains(&card.text));
    assert!(p.contains("/wt/7/1"));
    assert!(p.contains(SUBMIT));
    assert!(!p.contains(INTENT), "no INTENT.md, no mention");
    assert!(!p.contains("depends on"));

    // D352 item 1: INTENT.md when the worktree has it, and the dependencies' texts.
    let deps = [(MsgId(3), "sweep never follows a symlink".to_owned())];
    let p = builder_prompt(&card, &deps, true, Path::new("/wt/7/1"));
    assert!(p.contains(&format!("Read `{INTENT}`")), "{p}");
    assert!(p.contains("- msg:3: sweep never follows a symlink"), "{p}");
    assert!(p.contains(SUBMIT));

    // Dependency texts: those on the board, never above the claim's class.
    let dep = |id: u64, class: DataClass| Card {
        id: MsgId(id),
        text: format!("dep {id}"),
        class,
        ..card.clone()
    };
    let claim = Card {
        deps: vec![MsgId(3), MsgId(4), MsgId(5), MsgId(6)],
        ..card.clone()
    };
    let board = [
        dep(3, DataClass::Public),
        dep(4, DataClass::Internal),
        dep(5, DataClass::Sensitive),
    ];
    assert_eq!(
        dep_texts(&claim, &board),
        [
            (MsgId(3), "dep 3".to_owned()),
            (MsgId(4), "dep 4".to_owned())
        ],
        "msg:5 is above the claim's class and msg:6 is not on the board"
    );
}

fn session(n: u32, phase: Phase) -> Session {
    Session {
        claim: MsgId(7),
        n,
        started: 10,
        phase,
        tokens_in: 5,
        tokens_out: 2,
        run: None,
    }
}

#[test]
fn the_row_is_one_json_object() {
    let s = session(
        2,
        Phase::Ended {
            end: End::Stored(ArtId(40)),
            at: 99,
        },
    );
    let v = row(&s, &["kill: busy".into()]);
    assert_eq!(v["state"], Value::from("stored"));
    assert_eq!(v["candidate"], Value::from(40u64));
    assert_eq!(v["ended"], Value::from(99u64));
    assert_eq!(v["notes"][0], Value::from("kill: busy"));
    let v = row(&session(1, Phase::Running), &[]);
    assert_eq!(v["state"], Value::from("running"));
    assert_eq!(v["candidate"], Value::Null);
}

#[test]
fn a_row_is_replaced_in_place_or_added() {
    let rows = vec![session(1, Phase::Admitted), session(2, Phase::Admitted)];
    let rows = replace(rows, &session(2, Phase::Running));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].phase, Phase::Running);
    let rows = replace(rows, &session(3, Phase::Admitted));
    assert_eq!(rows.len(), 3);
}

#[test]
fn rows_save_through_the_store_lock() {
    let dir = std::env::temp_dir().join(format!("orch-builder-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saved = with_store(&dir, |store| {
        store
            .save_builder_sessions("b", &[session(1, Phase::Admitted)])
            .map_err(|e| e.to_string())
    });
    assert_eq!(saved, Ok(()));
    // Held by another opener: the wait gives up with an error, not a hang.
    let held = crate::test_lock::retry_locked(|| Store::open(&dir).map_err(|e| e.to_string()))
        .expect("hold");
    let start = std::time::Instant::now();
    let wait = Duration::from_millis(300);
    assert!(with_store_waiting(&dir, wait, |_| Ok(())).is_err());
    assert!(start.elapsed() >= wait);
    drop(held);
    let rows = with_store(&dir, |s| {
        s.load_builder_sessions("b").map_err(|e| e.to_string())
    });
    assert_eq!(rows.map(|r| r.len()), Ok(1));
    let _ = std::fs::remove_dir_all(&dir);
}

fn sessions_argv(extra: &[&str]) -> Vec<String> {
    let base = [
        "sessions", "cfg.json", "--dir", "/d", "--task", "t", "--state", "/s",
    ];
    base.iter().chain(extra).map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_sessions_command_line_parses() {
    let o = sessions_options(sessions_argv(&[])).expect("parse");
    assert_eq!(o.claim, None);
    assert_eq!(o.state, PathBuf::from("/s"));
    let o = sessions_options(sessions_argv(&["--claim", "7"])).expect("parse");
    assert_eq!(o.claim, Some(MsgId(7)));
}

#[test]
fn a_bad_sessions_command_line_is_a_usage_error() {
    let usage = |a: Vec<String>| matches!(sessions_options(a), Err(ArgsError::Usage(_)));
    assert!(
        usage(sessions_argv(&["--claim", "x"])),
        "claim not a number"
    );
    assert!(usage(sessions_argv(&["--task", "u"])), "duplicate flag");
    assert!(usage(sessions_argv(&["--bbp", "bbp"])), "a run-only flag");
    let a: Vec<String> = sessions_argv(&[]).into_iter().take(6).collect();
    assert!(usage(a), "--state missing");
    assert!(usage(vec!["run".into()]), "not sessions");
}

#[test]
fn session_lines_drop_notes_keep_the_claim_and_sort() {
    let mut other = session(1, Phase::Running);
    other.claim = MsgId(3);
    let failed = Phase::Ended {
        end: End::Failed,
        at: 50,
    };
    let rows = vec![session(2, failed), other, session(1, Phase::Running)];
    let all = session_lines(rows.clone(), None);
    let ns: Vec<(u64, u64)> = all
        .lines()
        .map(|l| {
            let v = Value::parse(l).expect("json");
            assert!(v.get("notes").is_none(), "no notes: {l}");
            (
                v["claim"].as_u64().expect("claim"),
                v["n"].as_u64().expect("n"),
            )
        })
        .collect();
    assert_eq!(ns, [(3, 1), (7, 1), (7, 2)]);
    let seven = session_lines(rows, Some(MsgId(7)));
    assert_eq!(seven.lines().count(), 2);
    assert!(seven.contains(r#""state":"failed""#), "{seven}");
    assert_eq!(session_lines(vec![], None), "");
}

/// A temp root with a BBP dir, an orch state dir and a parsable config.
struct Reader {
    root: PathBuf,
    o: SessionsOptions,
}

impl Reader {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("orch-sessions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (bbp, state, cfg) = (root.join("bbp"), root.join("state"), root.join("lens.json"));
        std::fs::create_dir_all(&bbp).expect("bbp dir");
        std::fs::create_dir_all(&state).expect("state dir");
        std::fs::write(
            &cfg,
            include_str!("../../../orch-lens/tests/fixtures/lens/lens.json"),
        )
        .expect("config");
        let o = SessionsOptions {
            config: cfg,
            dir: bbp,
            task: "t".into(),
            state,
            claim: Some(MsgId(7)),
        };
        Self { root, o }
    }

    /// Save `rows` through the writer path, as `builder run` does.
    fn save(&self, rows: &[Session]) {
        let board = crate::lens::run::board(&self.o.dir, &self.o.task).expect("board");
        let saved = with_store(&self.o.state, |s| {
            s.save_builder_sessions(&board, rows)
                .map_err(|e| e.to_string())
        });
        assert_eq!(saved, Ok(()));
    }

    /// Every entry of the state dir with its bytes.
    /// Every state file with its bytes, except the segment stores'
    /// recovery hints, which closing a table may write (housekeeping, not a
    /// record: #1354 plan §3.3).
    fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(&self.o.state)
            .expect("list")
            .filter(|e| {
                let name = e.as_ref().expect("entry").file_name();
                !name.to_string_lossy().contains(".hint-")
            })
            .map(|e| {
                let e = e.expect("entry");
                let name = e.file_name().to_string_lossy().into_owned();
                (name, std::fs::read(e.path()).expect("read"))
            })
            .collect()
    }

    fn state_file(&self, name: &str) -> PathBuf {
        self.o.state.join(name)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn ended(n: u32, end: End) -> Session {
    session(n, Phase::Ended { end, at: 99 })
}

#[test]
fn an_empty_state_dir_reads_as_no_sessions_and_stays_empty() {
    let r = Reader::new("empty");
    assert_eq!(sessions(&r.o), Ok(String::new()));
    assert!(r.snapshot().is_empty(), "no lock or table was made");
}

#[test]
fn a_state_dir_with_only_tokens_reads_as_no_sessions_and_stays_unchanged() {
    // The gateway's revoked list is there before any store (D362 item 9).
    let r = Reader::new("tokens-only");
    std::fs::create_dir(r.o.state.join(super::TOKENS_DIR)).expect("tokens dir");
    std::fs::write(r.o.state.join(super::TOKENS_DIR).join("revoked.jsonl"), "").expect("list");
    assert_eq!(sessions(&r.o), Ok(String::new()));
    let names: Vec<_> = std::fs::read_dir(&r.o.state)
        .expect("list")
        .map(|e| e.expect("entry").file_name())
        .collect();
    assert_eq!(names, [super::TOKENS_DIR], "no lock or table was made");
}

#[test]
fn a_partial_store_beside_tokens_is_still_refused() {
    let r = Reader::new("tokens-and-partial");
    std::fs::create_dir(r.o.state.join(super::TOKENS_DIR)).expect("tokens dir");
    std::fs::write(r.o.state.join("stray"), "").expect("stray");
    assert!(sessions(&r.o).is_err());
}

#[test]
fn a_tokens_file_is_not_the_tokens_dir() {
    // A regular file by that name: refused as a store entry, not skipped.
    let r = Reader::new("tokens-file");
    std::fs::write(r.o.state.join(super::TOKENS_DIR), "").expect("file");
    assert!(sessions(&r.o).is_err(), "a file named tokens");
}

#[cfg(unix)]
#[test]
fn a_tokens_symlink_is_not_the_tokens_dir() {
    // A symlink to a directory: not followed, so not the tokens dir.
    let r = Reader::new("tokens-link");
    let elsewhere = r.root.join("elsewhere");
    std::fs::create_dir(&elsewhere).expect("dir");
    std::os::unix::fs::symlink(&elsewhere, r.o.state.join(super::TOKENS_DIR)).expect("link");
    assert!(sessions(&r.o).is_err(), "a symlink named tokens");
}

#[test]
fn a_missing_state_dir_is_refused_not_created() {
    let r = Reader::new("missing");
    let o = SessionsOptions {
        state: r.root.join("nope"),
        ..r.o.clone()
    };
    assert!(sessions(&o).is_err());
    assert!(!o.state.exists());
}

#[test]
fn reading_a_store_changes_no_file() {
    let r = Reader::new("unchanged");
    r.save(&[ended(1, End::Stored(ArtId(42))), ended(2, End::Failed)]);
    let before = r.snapshot();
    let out = sessions(&r.o).expect("read");
    assert_eq!(
        sessions(&r.o).as_deref(),
        Ok(out.as_str()),
        "same answer twice"
    );
    assert_eq!(r.snapshot(), before, "entries and bytes unchanged");
    // The rows the #1894 verdict fixture reads as `rusty_orch builder sessions` output.
    assert_eq!(
        out,
        include_str!("../../tests/fixtures/builder-sessions.jsonl")
    );
}

#[test]
fn a_store_with_no_board_record_reads_as_no_sessions() {
    let r = Reader::new("other-board");
    let _ = with_store(&r.o.state, |_| Ok(())); // initialised, nothing saved
    let before = r.snapshot();
    assert_eq!(sessions(&r.o), Ok(String::new()));
    assert_eq!(r.snapshot(), before);
}

#[test]
fn a_partial_or_corrupt_store_fails_closed() {
    let blob = |r: &Reader| {
        let names: Vec<String> = r.snapshot().into_keys().collect();
        let blob = names
            .into_iter()
            .find(|n| n.starts_with("builder-sessions.mmap.seg-"))
            .expect("segment file");
        r.state_file(&blob)
    };
    type Break = fn(&Reader, PathBuf);
    let cases: [(&str, Break); 5] = [
        ("corrupt table header", |r, _| {
            std::fs::write(r.state_file("builder-sessions.mmap"), b"GARBAGE!\0\0\0\0")
                .expect("write");
        }),
        ("no lock", |r, _| {
            std::fs::remove_file(r.state_file("lock")).expect("rm")
        }),
        ("no builder table", |r, _| {
            std::fs::remove_file(r.state_file("builder-sessions.mmap")).expect("rm");
        }),
        ("no segment file", |_, blob| {
            std::fs::remove_file(blob).expect("rm")
        }),
        ("corrupt segment file", |_, blob| {
            std::fs::write(blob, b"not a segment").expect("write")
        }),
    ];
    for (name, break_it) in cases {
        let r = Reader::new(&name.replace(' ', "-"));
        r.save(&[ended(1, End::Failed)]);
        let b = blob(&r);
        break_it(&r, b);
        let before = r.snapshot();
        assert!(sessions(&r.o).is_err(), "{name}: must fail");
        assert_eq!(r.snapshot(), before, "{name}: nothing repaired or made");
    }
}

#[test]
fn call_log_is_optional_and_absolute() {
    assert_eq!(options(argv(&[])).expect("parse").call_log, None);
    // Absolute on every platform: `/srv/..` is not absolute on Windows.
    let abs = std::env::temp_dir().join("call-log");
    let o = options(argv(&["--call-log", &abs.to_string_lossy()])).expect("parse");
    assert_eq!(o.call_log, Some(abs));
    for bad in ["call-log", "./x", ""] {
        let e = options(argv(&["--call-log", bad])).expect_err(bad);
        assert!(
            matches!(&e, ArgsError::Usage(m) if m.contains("--call-log")),
            "{bad}: {e:?}"
        );
    }
}

#[test]
fn reconcile_takes_the_board_the_store_and_the_mux() {
    let o = reconcile_options(
        [
            "reconcile",
            "lens.json",
            "--dir",
            "/d",
            "--task",
            "t",
            "--state",
            "/s",
            "--mux-ctl",
            "ctl",
        ]
        .map(String::from),
    )
    .expect("parse");
    assert_eq!((o.task.as_str(), o.mux_socket), ("t", None));
    let missing = reconcile_options(["reconcile", "lens.json", "--dir", "/d"].map(String::from));
    assert!(matches!(missing, Err(ArgsError::Usage(_))), "{missing:?}");
    let other = reconcile_options(["run"].map(String::from));
    assert!(matches!(other, Err(ArgsError::Usage(_))), "{other:?}");
}

#[test]
fn the_free_floor_defaults_to_40_gib_and_takes_a_number() {
    assert_eq!(
        options(argv(&[])).expect("parse").free_floor_bytes,
        40 << 30
    );
    let o = options(argv(&["--free-floor-bytes", "1024"])).expect("parse");
    assert_eq!(o.free_floor_bytes, 1024);
    assert!(options(argv(&["--free-floor-bytes", "lots"])).is_err());
}

#[test]
fn workspace_gc_needs_every_flag_and_an_absolute_workspace() {
    let full = |ws: &str| -> Vec<String> {
        [
            "gc",
            "cfg.json",
            "--workspace",
            ws,
            "--dir",
            "/d",
            "--task",
            "t",
            "--state",
            "/s",
            "--cgroup-parent",
            "/c",
        ]
        .map(String::from)
        .to_vec()
    };
    // Absolute on every platform: `/srv/..` has no drive on Windows.
    let abs = std::env::temp_dir().join("lel").join("p");
    let abs = abs.to_str().expect("utf-8 temp dir");
    let o = gc_options(full(abs)).expect("parse");
    assert_eq!(o.workspace, std::path::Path::new(abs));
    assert!(gc_options(full("rel/p")).is_err());
    let mut short = full(abs);
    short.truncate(8);
    assert!(gc_options(short).is_err());
    assert!(gc_options(["run".to_owned()]).is_err());
}

#[test]
fn workspace_refresh_needs_its_flags_and_a_build_command_after_dashes() {
    let abs = std::env::temp_dir().join("lel").join("p");
    let abs = abs.to_str().expect("utf-8 temp dir");
    let full = |extra: &[&str]| -> Vec<String> {
        [
            "refresh",
            "--workspace",
            abs,
            "--repo",
            "/r",
            "--commit",
            "abc",
        ]
        .iter()
        .chain(extra)
        .map(|s| (*s).to_owned())
        .collect()
    };
    let o = refresh_options(full(&["--", "cargo", "build", "--release"])).expect("parse");
    assert_eq!(o.workspace, std::path::Path::new(abs));
    assert_eq!(o.commit, "abc");
    assert_eq!(
        o.build,
        ["cargo", "build", "--release"],
        "flags after -- stay the command's"
    );
    assert_eq!(
        refresh_options(full(&["--", "make", "--commit", "x"]))
            .expect("parse")
            .build,
        ["make", "--commit", "x"]
    );
    assert!(refresh_options(full(&[])).is_err(), "no build command");
    assert!(
        refresh_options(full(&["--"])).is_err(),
        "empty build command"
    );
    assert!(
        refresh_options(full(&["--repo", "/r2", "--", "x"])).is_err(),
        "duplicate"
    );
    assert!(refresh_options(["refresh", "--repo", "/r", "--", "x"].map(String::from)).is_err());
    let rel = [
        "refresh",
        "--workspace",
        "rel/p",
        "--repo",
        "/r",
        "--commit",
        "a",
        "--",
        "x",
    ];
    assert!(
        refresh_options(rel.map(String::from)).is_err(),
        "relative workspace"
    );
    assert!(matches!(
        refresh_options(["refresh", "-h"].map(String::from)),
        Err(ArgsError::Help)
    ));
}
