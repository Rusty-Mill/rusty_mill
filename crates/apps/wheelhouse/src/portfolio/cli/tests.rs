use super::*;
use crate::portfolio::{Basis, FindingKind, View};
use std::cell::RefCell;
#[cfg(unix)]
use std::sync::atomic::Ordering;

const PROJECTS: &str = include_str!("../testdata/entities_project.json");
const REPOS: &str = include_str!("../testdata/entities_repository.json");
const DUPES: &str = include_str!("../testdata/duplicates.json");
const CONSOL: &str = include_str!("../testdata/consolidation.json");
const ACTIVITY: &str = include_str!("../testdata/activity.json");

fn ok(code: i32, stdout: &str) -> Result<Output, String> {
    Ok(Output {
        code: Some(code),
        stdout: stdout.as_bytes().to_vec(),
        stderr: vec![],
    })
}

fn failed(code: i32, stderr: &str) -> Result<Output, String> {
    Ok(Output {
        code: Some(code),
        stdout: vec![],
        stderr: stderr.as_bytes().to_vec(),
    })
}

/// Answers by the request's query type and records each call's argv and request body.
struct Fake {
    replies: Vec<(&'static str, Result<Output, String>)>,
    calls: RefCell<Vec<(Vec<String>, String)>>,
}

impl Fake {
    fn new(replies: Vec<(&'static str, Result<Output, String>)>) -> Self {
        Fake {
            replies,
            calls: RefCell::new(vec![]),
        }
    }
}

impl Runner for Fake {
    fn run(&self, _: &Path, args: &[OsString]) -> Result<Output, String> {
        let argv: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let body = std::fs::read_to_string(&argv[3]).map_err(|e| e.to_string())?;
        self.calls.borrow_mut().push((argv, body.clone()));
        let key = |k: &str| body.contains(&format!("\"type\":\"{k}\""));
        let kind = |k: &str| body.contains(&format!("\"kind\":\"{k}\""));
        let name = match () {
            () if key("entities") && kind("project") => "project",
            () if key("entities") => "repository",
            () if key("identify_duplicates") => "duplicates",
            () if key("recommend_consolidation") => "consolidation",
            () => "activity",
        };
        self.replies
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, r)| r.clone())
            .unwrap_or_else(|| Err("no reply".into()))
    }
}

fn config(activity: bool) -> Config {
    Config {
        cli: "portfolio-cli".into(),
        database: "db.sqlite".into(),
        registry_id: "reg".into(),
        policy: "policy.json".into(),
        activity: activity.then(|| ("sync.json".into(), "derived.json".into())),
        scope: Scope {
            knowledge: "K".into(),
            effective: "E".into(),
            stale_before: "S".into(),
        },
    }
}

fn full() -> Fake {
    Fake::new(vec![
        ("project", ok(0, PROJECTS)),
        ("repository", ok(0, REPOS)),
        ("duplicates", ok(0, DUPES)),
        ("consolidation", ok(2, CONSOL)),
        ("activity", ok(0, ACTIVITY)),
    ])
}

#[test]
fn entities_merge_both_kinds_and_flag_more_pages() {
    let src = CliSource::new(config(false), full());
    let page = src.entities().unwrap();
    assert_eq!(page.items.len(), 2);
    assert!(page.more && !page.partial);
}

#[test]
fn argv_is_fixed_and_the_request_carries_scope() {
    let src = CliSource::new(config(false), full());
    src.entities().unwrap();
    let calls = src.runner.calls.borrow();
    let (argv, body) = &calls[0];
    assert_eq!(argv[0], "registry-query");
    assert_eq!(&argv[1..3], ["db.sqlite", "reg"]);
    assert_eq!(argv[4], "policy.json");
    assert_eq!(argv.len(), 5);
    assert_eq!(
        body,
        r#"{"contract":"portfolio-registry-query-v1","cursor":null,"effective":"E","knowledge":"K","limit":100,"query":{"kind":"project","type":"entities"},"stale_before":"S"}"#
    );
}

#[test]
fn findings_without_activity_config_run_two_queries_and_exit_2_is_partial() {
    let src = CliSource::new(config(false), full());
    let page = src.findings().unwrap();
    assert_eq!(src.runner.calls.borrow().len(), 2);
    assert!(
        src.runner
            .calls
            .borrow()
            .iter()
            .all(|(a, _)| a.len() == 5 && a[0] == "agent-query")
    );
    assert_eq!(page.items.len(), 2);
    assert!(page.partial);
    assert!(
        page.items
            .iter()
            .all(|f| f.hedged && !f.evidence.is_empty())
    );
}

#[test]
fn activity_runs_only_with_both_files_and_passes_them_last() {
    let src = CliSource::new(config(true), full());
    let page = src.findings().unwrap();
    let calls = src.runner.calls.borrow();
    let (argv, body) = calls.last().unwrap();
    assert_eq!(&argv[5..], ["sync.json", "derived.json"]);
    assert!(body.contains(r#""query":{"project":null,"type":"get_activity_candidates"}"#));
    let kinds: Vec<_> = page.items.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            FindingKind::Duplicate,
            FindingKind::Consolidation,
            FindingKind::Activity,
            FindingKind::Link,
            FindingKind::Dormancy
        ]
    );
    let dormant = page.items.last().unwrap();
    assert_eq!(
        (dormant.since.as_deref(), dormant.window_days),
        (Some("2026-01-02T00:00:00Z"), Some(180))
    );
    assert_eq!(page.items[3].basis, Some(Basis::Inferred));
}

/// An `env_remove` entry: the child does not inherit the parent's value.
#[test]
fn the_cli_child_never_gets_the_board_token() {
    use rusty_term::child_env::BOARD_TOKEN;
    let cmd = command(Path::new("portfolio-cli"), &[]);
    let token = cmd.get_envs().find(|(k, _)| *k == BOARD_TOKEN);
    assert_eq!(token, Some((std::ffi::OsStr::new(BOARD_TOKEN), None)));
}

#[test]
fn request_files_are_removed_after_the_call() {
    let src = CliSource::new(config(false), full());
    src.entities().unwrap();
    for (argv, _) in src.runner.calls.borrow().iter() {
        assert!(!Path::new(&argv[3]).exists());
    }
}

#[test]
fn registry_query_exit_2_is_a_failure_not_partial() {
    let f = Fake::new(vec![
        ("project", ok(2, PROJECTS)),
        ("repository", ok(0, REPOS)),
    ]);
    let err = CliSource::new(config(false), f).entities().unwrap_err();
    assert!(matches!(err, SourceError::Failed(m) if m.contains("exited 2")));
}

#[test]
fn exit_1_shows_the_first_stderr_line() {
    let f = Fake::new(vec![(
        "duplicates",
        failed(1, "\nerror: grant revoked\nmore"),
    )]);
    let err = CliSource::new(config(false), f).findings().unwrap_err();
    assert_eq!(
        err,
        SourceError::Failed("portfolio-cli exited 1: error: grant revoked".into())
    );
}

#[test]
fn a_binding_mismatch_becomes_the_instruction() {
    let f = Fake::new(vec![
        ("duplicates", ok(0, DUPES)),
        ("consolidation", ok(0, CONSOL)),
        (
            "activity",
            failed(
                1,
                "error: derived document is for another scope or grant; run development and derive again",
            ),
        ),
    ]);
    assert_eq!(
        CliSource::new(config(true), f).findings().unwrap_err(),
        SourceError::Binding
    );
}

#[test]
fn runner_errors_and_signals_fail() {
    let f = Fake::new(vec![("duplicates", Err("portfolio-cli timed out".into()))]);
    assert_eq!(
        CliSource::new(config(false), f).findings().unwrap_err(),
        SourceError::Failed("portfolio-cli timed out".into())
    );
    let sig = Fake::new(vec![(
        "duplicates",
        Ok(Output {
            code: None,
            stdout: vec![],
            stderr: b"killed".to_vec(),
        }),
    )]);
    assert!(
        matches!(CliSource::new(config(false), sig).findings(), Err(SourceError::Failed(m)) if m.contains("stopped"))
    );
}

#[test]
fn replies_fail_closed() {
    let other_version = DUPES.replace("\"schema_version\":2", "\"schema_version\":3");
    let f = Fake::new(vec![("duplicates", ok(0, &other_version))]);
    assert_eq!(
        CliSource::new(config(false), f).findings().unwrap_err(),
        SourceError::Schema(3)
    );
    for bad in [
        "not json",
        r#"{"contract":"other","items":[]}"#,
        &DUPES.replace("\"schema_version\":2,", ""),
        &DUPES.replace(
            "\"label\":\"Auth\",\"capability_ids\"",
            "\"capability_ids\"",
        ),
    ] {
        let f = Fake::new(vec![("duplicates", ok(0, bad))]);
        assert!(
            matches!(
                CliSource::new(config(false), f).findings(),
                Err(SourceError::Failed(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn an_unhedged_candidate_is_marked_so_the_view_hides_it() {
    let unhedged = DUPES.replace(
        "\"verified_duplicate\":false",
        "\"verified_duplicate\":true",
    );
    let f = Fake::new(vec![
        ("duplicates", ok(0, &unhedged)),
        ("consolidation", ok(0, CONSOL)),
    ]);
    let src = CliSource::new(config(false), f);
    let snap = match View::Loading.refresh(&NoEntities(src), 1) {
        View::Ready(s) => s,
        other => panic!("{other:?}"),
    };
    assert_eq!((snap.findings.len(), snap.hidden), (1, 1));
}

/// Entities are not under test: a fixed one, findings from the CLI source.
struct NoEntities<R: Runner>(CliSource<R>);

impl<R: Runner> PortfolioSource for NoEntities<R> {
    fn entities(&self) -> Result<Page<Entity>, SourceError> {
        Ok(Page {
            items: vec![],
            partial: false,
            more: false,
        })
    }
    fn findings(&self) -> Result<Page<Finding>, SourceError> {
        self.0.findings()
    }
}

#[cfg(unix)]
mod process {
    use super::*;

    fn sh(script: &str, p: &Process) -> Result<Output, String> {
        p.run(Path::new("sh"), &["-c".into(), script.into()])
    }

    #[test]
    fn captures_stdout_stderr_and_code() {
        let out = sh("echo out; echo err >&2; exit 2", &Process::default()).unwrap();
        assert_eq!(
            (out.code, out.stdout, out.stderr),
            (Some(2), b"out\n".to_vec(), b"err\n".to_vec())
        );
    }

    #[test]
    fn a_slow_child_is_killed_at_the_timeout() {
        let p = Process {
            timeout: Duration::from_millis(100),
            max_output: 1024,
        };
        assert_eq!(sh("sleep 5", &p).unwrap_err(), "portfolio-cli timed out");
    }

    #[test]
    fn an_oversized_reply_fails_without_blocking_the_child() {
        let p = Process {
            timeout: Duration::from_secs(10),
            max_output: 1000,
        };
        assert_eq!(
            sh("head -c 200000 /dev/zero", &p).unwrap_err(),
            "portfolio-cli reply too large"
        );
    }

    #[test]
    fn a_missing_program_is_a_failure() {
        let err = Process::default()
            .run(Path::new("/nonexistent/portfolio-cli"), &[])
            .unwrap_err();
        assert!(err.starts_with("cannot run portfolio-cli"));
    }
}

#[test]
fn each_kind_needs_its_own_hedge() {
    let no_decision = CONSOL.replace("\"decision_required\":true", "\"decision_required\":false");
    let f = Fake::new(vec![
        ("duplicates", ok(0, DUPES)),
        ("consolidation", ok(0, &no_decision)),
    ]);
    let page = CliSource::new(config(false), f).findings().unwrap();
    assert_eq!(
        page.items.iter().map(|f| f.hedged).collect::<Vec<_>>(),
        [true, false]
    );
    // A duplicate hedged only by an unrelated flag is not hedged.
    let unrelated = DUPES.replace(
        "\"verified_duplicate\":false",
        "\"verified_duplicate\":true,\"decision_required\":true",
    );
    let f = Fake::new(vec![
        ("duplicates", ok(0, &unrelated)),
        ("consolidation", ok(0, CONSOL)),
    ]);
    let page = CliSource::new(config(false), f).findings().unwrap();
    assert!(!page.items[0].hedged && page.items[1].hedged);
}

#[cfg(unix)]
#[test]
fn a_descendant_holding_the_pipes_cannot_outlive_the_timeout() {
    // The shell exits at once; the background sleep keeps stdout open.
    let p = Process {
        timeout: Duration::from_millis(300),
        max_output: 1024,
    };
    let start = Instant::now();
    let err = p
        .run(Path::new("sh"), &["-c".into(), "sleep 5 &".into()])
        .unwrap_err();
    assert_eq!(err, "portfolio-cli timed out");
    assert!(start.elapsed() < Duration::from_secs(3));
}

/// Waits for `live` to reach zero, for up to two seconds.
#[cfg(unix)]
fn settled(live: &Live) -> usize {
    let end = Instant::now() + Duration::from_secs(2);
    while live.load(Ordering::SeqCst) > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    live.load(Ordering::SeqCst)
}

#[cfg(unix)]
fn run_sh(script: &str, timeout: Duration, live: &Live) -> Result<Output, String> {
    let p = Process {
        timeout,
        max_output: 1024,
    };
    p.run_counted(Path::new("sh"), &["-c".into(), script.into()], live)
}

#[cfg(unix)]
#[test]
fn a_timeout_leaves_no_reader_thread_behind() {
    // The shell exits at once; the background sleep keeps both pipes open.
    let live = Live::default();
    let err = run_sh("sleep 5 &", Duration::from_millis(300), &live).unwrap_err();
    assert_eq!(err, TIMED_OUT);
    // The readers stop at their own deadline, not when the descendant exits.
    assert_eq!(settled(&live), 0);
}

#[cfg(unix)]
#[test]
fn a_clean_run_also_leaves_none_and_the_count_is_per_call() {
    // Control: the count rises while readers run and falls when they end.
    let (a, b) = (Live::default(), Live::default());
    let hold = std::thread::spawn({
        let b = b.clone();
        move || run_sh("sleep 1", Duration::from_secs(5), &b)
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(b.load(Ordering::SeqCst), 2, "one reader per pipe");
    assert!(run_sh("echo hi", Duration::from_secs(5), &a).is_ok());
    assert_eq!(settled(&a), 0);
    assert!(hold.join().unwrap().is_ok());
    assert_eq!(settled(&b), 0);
}

#[test]
fn an_absent_or_late_reader_is_a_timeout_not_a_wait() {
    // Absent: the sender is gone without a result.
    let (tx, rx) = mpsc::channel::<Drained>();
    drop(tx);
    let soon = Instant::now() + Duration::from_millis(50);
    assert_eq!(await_read(&rx, soon).unwrap_err(), TIMED_OUT);
    // Late: the sender is alive but says nothing; the wait still ends.
    let (_tx, rx) = mpsc::channel::<Drained>();
    let start = Instant::now();
    let soon = start + Duration::from_millis(50);
    assert_eq!(await_read(&rx, soon).unwrap_err(), TIMED_OUT);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_read_error_is_a_failure_not_the_end_of_output() {
    /// Fails every read; its own open null device keeps the descriptor
    /// ready however the test binary was started.
    struct Broken(std::fs::File);
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }
    #[cfg(unix)]
    impl std::os::fd::AsRawFd for Broken {
        fn as_raw_fd(&self) -> std::os::fd::RawFd {
            std::os::fd::AsRawFd::as_raw_fd(&self.0)
        }
    }
    #[cfg(windows)]
    impl std::os::windows::io::AsRawHandle for Broken {
        fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
            std::os::windows::io::AsRawHandle::as_raw_handle(&self.0)
        }
    }
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let broken = Broken(std::fs::File::open(null).unwrap());
    let far = Instant::now() + Duration::from_secs(5);
    let err = drain(broken, 1024, far).unwrap_err();
    assert!(err.starts_with("cannot read portfolio-cli output"), "{err}");
}
