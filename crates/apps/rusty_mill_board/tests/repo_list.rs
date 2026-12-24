//! The repository list read from GitHub (card #1716): the token is kept private, a refresh
//! lines the registry up with GitHub, and a failed read keeps the last list, marked stale.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use rusty_mill_board::agents::Registry;
use rusty_mill_board::api::{Identity, Shared};
use rusty_mill_board::board::{Board, Roles};
use rusty_mill_board::domain::Capability;
use rusty_mill_board::identities::Credentials;
use rusty_mill_board::projects::Projects;
use rusty_mill_board::repos::RepoState;
use rusty_mill_board::settings::{Files, Settings, load_repos};
use rusty_mill_board::store::{MemStore, Store};
use rusty_mill_board::syncer::Syncer;
use serde_json::{Value, json};

/// What the mock saw.
#[derive(Debug, Clone)]
struct Seen {
    line: String,
    headers: String,
}

/// Serve `(status, body)` pairs in order, one connection each; returns the
/// base URL and the shared request log.
fn mock(replies: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<Seen>>>) {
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
            });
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

struct Rig {
    settings: Settings,
    board: Arc<Shared>,
    dir: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const REGISTRY: &str = r#"{"version":2,
  "repos":{"live":{"github":"rusty-mill/live"},"old":{"github":"rusty-mill/old-name"},
           "shelved":{"github":"rusty-mill/shelved"},"gone":{"github":"rusty-mill/gone"}},
  "projects":{}}"#;

fn rig(name: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("mill_repolist_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let roles = Roles(BTreeMap::from([(
        "boss".to_owned(),
        [Capability::Admin].into_iter().collect(),
    )]));
    let projects = Projects::parse(REGISTRY).expect("registry");
    let board: Arc<Shared> = Arc::new(
        Board::new(Box::new(MemStore::default()) as Box<dyn Store>, roles)
            .with_projects(projects)
            .with_agents(Registry::default()),
    );
    let creds = Credentials::parse(
        r#"[{"token":"nano-token-0123456789","actor":"nano","role":"boss"}]"#,
        &board.roles(),
        &board.projects(),
    )
    .expect("credentials");
    let settings = Settings::new(
        board.clone(),
        Files::in_dir(&dir),
        Some(Arc::new(RwLock::new(creds))),
        Syncer::new(board.clone()),
        None,
    );
    Rig {
        settings,
        board,
        dir,
    }
}

fn person() -> Identity {
    Identity {
        actor: "nano".into(),
        role: "boss".into(),
        projects: None,
        connector: false,
        provider: None,
        view: Default::default(),
    }
}

impl Rig {
    fn call(&self, op: &str, args: Value) -> Result<Value, String> {
        self.settings
            .call(op, Some(&person()), args)
            .expect("an operation")
            .map_err(|e| format!("{e:?}"))
    }

    fn wait_for_first_read(&self) {
        let until = Instant::now() + Duration::from_secs(10);
        while self.board.repo_list().fetched_ms == 0 {
            assert!(Instant::now() < until, "the refresher never read the list");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn listing() -> String {
    json!([
        {"id": 1, "full_name": "rusty-mill/live", "default_branch": "main", "archived": false, "private": false},
        {"id": 2, "full_name": "rusty-mill/new-name", "default_branch": "main", "archived": false, "private": true},
        {"id": 3, "full_name": "rusty-mill/shelved", "default_branch": "main", "archived": true, "private": false},
        {"id": 4, "full_name": "rusty-mill/fresh", "default_branch": "trunk", "archived": false, "private": false},
        {"id": 5, "full_name": "other/ignored", "default_branch": "main", "archived": false, "private": false},
    ])
    .to_string()
}

#[test]
fn a_refresh_lines_the_registry_up_with_github_and_flags_what_changed() {
    // Reads: the refresher's first (whichever connection comes first), then ours.
    let (api, log) = mock(vec![(200, listing()), (200, listing())]);
    let r = rig("lines_up");
    let out = r
        .call(
            "settings_repos_set",
            json!({"owners": [{"kind": "org", "name": "rusty-mill"}], "api": api, "token": "read-only-secret"}),
        )
        .expect("set");
    assert!(!out.to_string().contains("read-only-secret"), "{out}");
    r.wait_for_first_read();
    let after = r
        .call("settings_repos_refresh", json!({}))
        .expect("refresh");
    assert_eq!(after["count"], 4, "other owners are not listed: {after}");
    assert!(!after.to_string().contains("read-only-secret"));

    let states = r.board.repo_states();
    assert!(states.contains(&RepoState::Linked {
        repo: "live".into(),
        slug: "rusty-mill/live".into()
    }));
    assert!(states.contains(&RepoState::Archived {
        repo: "shelved".into(),
        slug: "rusty-mill/shelved".into()
    }));
    assert!(states.contains(&RepoState::Missing {
        repo: "gone".into(),
        slug: "rusty-mill/gone".into()
    }));
    assert!(states.contains(&RepoState::Missing {
        repo: "old".into(),
        slug: "rusty-mill/old-name".into()
    }));
    assert!(states.contains(&RepoState::Unassigned {
        slug: "rusty-mill/fresh".into()
    }));

    // Read-only on the wire: only GETs of the owner's repositories, each with the token.
    for seen in log.lock().expect("log").iter() {
        assert!(
            seen.line.starts_with("GET /orgs/rusty-mill/repos?"),
            "{}",
            seen.line
        );
        assert!(
            seen.headers
                .contains("authorization: bearer read-only-secret")
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(r.dir.join("repos.json"))
            .expect("file")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "the token file is owner-only");
    }
}

#[test]
fn a_slug_is_chosen_from_githubs_list_never_typed_in() {
    let (api, _) = mock(vec![(200, listing()), (200, listing())]);
    let r = rig("slug");
    r.call(
        "settings_repos_set",
        json!({"owners": [{"kind": "org", "name": "rusty-mill"}], "api": api, "token": "t0ken"}),
    )
    .expect("set");
    r.wait_for_first_read();
    let bad = r.call(
        "settings_repo_set",
        json!({"repo": "live", "github": "rusty-mill/typo"}),
    );
    assert!(bad.is_err(), "a slug GitHub does not list is refused");
}

/// The test registry with `edit` applied, as `settings_projects_set` takes it.
fn registry_with(edit: impl FnOnce(&mut Value)) -> Value {
    let mut registry: Value = serde_json::from_str(REGISTRY).expect("registry");
    edit(&mut registry);
    json!({ "registry": registry })
}

#[test]
fn a_slug_in_a_whole_registry_is_checked_against_githubs_list_too() {
    let (api, _) = mock(vec![(200, listing()), (200, listing())]);
    let r = rig("projects_set");
    // Before any list is read, a slug is taken as typed.
    r.call(
        "settings_projects_set",
        registry_with(|g| g["repos"]["extra"] = json!({"github": "rusty-mill/anything"})),
    )
    .expect("no list yet: accepted");
    r.call(
        "settings_repos_set",
        json!({"owners": [{"kind": "org", "name": "rusty-mill"}], "api": api, "token": "t0ken"}),
    )
    .expect("set");
    r.wait_for_first_read();

    let typo = r.call(
        "settings_projects_set",
        registry_with(|g| g["repos"]["live"]["github"] = json!("rusty-mill/typo")),
    );
    assert!(
        typo.is_err(),
        "a slug GitHub does not list is refused here too"
    );
    let added = r.call(
        "settings_projects_set",
        registry_with(|g| g["repos"]["extra"] = json!({"github": "evil/elsewhere"})),
    );
    assert!(added.is_err(), "and so is one on a new repository");
    assert_eq!(
        r.board.projects().github_of("live"),
        Some("rusty-mill/live"),
        "nothing was saved"
    );

    // A slug GitHub lists is fine; one already held (here `gone`, which GitHub lost) blocks nothing.
    r.call(
        "settings_projects_set",
        registry_with(|g| g["repos"]["extra"] = json!({"github": "Rusty-Mill/fresh"})),
    )
    .expect("a listed slug is accepted");
    assert_eq!(
        r.board.projects().github_of("gone"),
        Some("rusty-mill/gone")
    );
}

#[test]
fn turning_the_list_off_leaves_no_list_behind() {
    let (api, _) = mock(vec![(200, listing()), (200, listing())]);
    let r = rig("off");
    r.call(
        "settings_repos_set",
        json!({"owners": [{"kind": "org", "name": "rusty-mill"}], "api": api, "token": "t0ken"}),
    )
    .expect("set");
    r.wait_for_first_read();
    // The list is in memory before its copy is on disk: wait for the copy too.
    let until = Instant::now() + Duration::from_secs(10);
    while !r.dir.join("repos-observed.json").exists() {
        assert!(Instant::now() < until, "the list was never saved");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!r.board.repo_states().is_empty());

    r.call("settings_repos_clear", json!({})).expect("turn off");
    assert!(r.board.repo_list().repos.is_empty(), "the list is cleared");
    assert!(r.board.repo_states().is_empty(), "nothing is flagged");
    assert!(!r.dir.join("repos.json").exists());
    assert!(
        !r.dir.join("repos-observed.json").exists(),
        "no saved list to load at the next start"
    );
    let got = r.call("settings_get", json!({})).expect("get");
    assert_eq!(got["repo_list"]["count"], 0, "{}", got["repo_list"]);
    assert!(got["repo_list"]["configured"].is_null());
    r.call(
        "settings_repo_set",
        json!({"repo": "live", "github": "rusty-mill/typo"}),
    )
    .expect("with the list off, a slug is taken as typed again");
    // Turning it off twice is not an error.
    r.call("settings_repos_clear", json!({})).expect("again");
}

#[test]
fn a_failed_read_keeps_the_last_list_and_marks_it_stale() {
    let (api, _) = mock(vec![
        (200, listing()),
        (200, listing()),
        (500, "boom".into()),
    ]);
    let r = rig("stale");
    r.call(
        "settings_repos_set",
        json!({"owners": [{"kind": "org", "name": "rusty-mill"}], "api": api, "token": "t0ken"}),
    )
    .expect("set");
    r.wait_for_first_read();
    r.call("settings_repos_refresh", json!({}))
        .expect("good read");
    let err = r.call("settings_repos_refresh", json!({}));
    assert!(err.is_err(), "the failure is reported");
    let kept = r.board.repo_list();
    assert!(kept.stale);
    assert_eq!(kept.repos.len(), 4, "the last good list is kept");
    assert!(!r.board.repo_states().is_empty());
}

#[test]
fn nothing_is_configured_until_an_owner_and_token_are_set() {
    let r = rig("unset");
    assert!(r.call("settings_repos_refresh", json!({})).is_err());
    let no_owner = r.call(
        "settings_repos_set",
        json!({"owners": [], "token": "t0ken"}),
    );
    assert!(no_owner.is_err());
}

#[test]
fn projects_of_an_archived_or_vanished_repository_are_flagged_and_cards_stay() {
    let (api, _) = mock(vec![(200, listing()), (200, listing())]);
    let r = rig("flags");
    r.call(
        "settings_repos_set",
        json!({"owners": [{"kind": "org", "name": "rusty-mill"}], "api": api, "token": "t0ken"}),
    )
    .expect("set");
    r.wait_for_first_read();
    let ops = rusty_mill_board::api::ops();
    let op = ops
        .iter()
        .find(|o| o.name == "board_projects")
        .expect("board_projects");
    let out = op.call(&r.board, Some(&person()), json!({})).expect("call");
    let flags = &out["repo_flags"];
    assert_eq!(flags["shelved"][0]["state"], "archived", "{out}");
    assert_eq!(flags["gone"][0]["state"], "missing", "{out}");
    assert!(
        flags.get("live").is_none(),
        "a linked repository raises no flag"
    );
    assert!(
        out["projects"].get("gone").is_some(),
        "the project is never dropped"
    );
}

#[test]
fn spellings_of_one_project_name_are_found_without_changing_anything() {
    let r = rig("spellings");
    let before = r.board.projects();
    let groups = r.board.project_spellings().expect("report");
    assert!(groups.is_empty(), "no duplicates in this registry");
    assert_eq!(r.board.projects(), before, "a dry run changes nothing");
}

#[test]
fn the_stored_token_is_never_sent_to_a_new_host() {
    let (api, _) = mock(vec![(200, listing()), (200, listing()), (200, listing())]);
    let r = rig("new_host");
    let owners = json!([{"kind": "org", "name": "rusty-mill"}]);
    let stored = || {
        load_repos(&r.dir.join("repos.json"))
            .expect("file")
            .expect("some")
    };
    r.call(
        "settings_repos_set",
        json!({"owners": owners, "api": api, "token": "example_first"}),
    )
    .expect("set");

    // The same base, however spelt, keeps the token.
    r.call(
        "settings_repos_set",
        json!({"owners": owners, "api": format!("{api}/"), "token": ""}),
    )
    .expect("same host");
    assert_eq!(stored().token, "example_first");

    // Another host without a token is refused, says why, and changes nothing.
    let elsewhere = "http://127.0.0.1:9";
    let err = r
        .call(
            "settings_repos_set",
            json!({"owners": owners, "api": elsewhere}),
        )
        .expect_err("a new host needs the token again");
    assert!(err.contains("give the token again"), "{err}");
    assert!(!err.contains("example_first"), "{err}");
    assert_eq!(
        (stored().api, stored().token),
        (format!("{api}/"), "example_first".to_owned())
    );

    // With a new token it is saved.
    let out = r
        .call(
            "settings_repos_set",
            json!({"owners": owners, "api": elsewhere, "token": "example_second"}),
        )
        .expect("a new host with its token");
    assert!(!out.to_string().contains("example_second"), "{out}");
    assert_eq!(
        (stored().api, stored().token),
        (elsewhere.to_owned(), "example_second".to_owned())
    );
}

#[test]
fn a_spelling_named_like_a_repository_is_an_ordinary_project() {
    let dir = std::env::temp_dir().join(format!("mill_spell_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = r#"{"version":2,
      "repos":{"foo-bar":{}},
      "projects":{"foo_bar":{"repos":{"foo-bar":["src"]}}}}"#;
    let board: Arc<Shared> = Arc::new(
        Board::new(
            Box::new(MemStore::default()) as Box<dyn Store>,
            Roles::default(),
        )
        .with_projects(Projects::parse(registry).expect("registry")),
    );
    let groups = board.project_spellings().expect("report");
    assert_eq!(groups.len(), 1, "{groups:?}");
    let own = groups[0]
        .spellings
        .iter()
        .find(|s| s.name == "foo-bar")
        .expect("the repository's own project");
    assert!(
        !own.repo_project,
        "a repository has no project of its own now"
    );
    let real = groups[0]
        .spellings
        .iter()
        .find(|s| s.name == "foo_bar")
        .expect("project");
    assert!(!real.repo_project);
}
