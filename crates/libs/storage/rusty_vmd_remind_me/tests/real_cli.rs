//! Against the real `rusty-remind-me` CLI and its database, which only a machine with
//! remind-me has. Run with:
//!
//! ```text
//! REMIND_ME_BIN=/path/to/rusty-remind-me REMIND_ME_PROJECT=<project with ADRs> \
//!     cargo test -p rusty_vmd_remind_me --test real_cli -- --ignored
//! ```
//!
//! `upstream_removal_reaches_the_reports` writes to remind-me, so it needs a
//! database of its own: point `REMIND_ME_DB_PATH` at a new file under the system
//! temp directory (it refuses any other path) and run it alone:
//!
//! ```text
//! REMIND_ME_BIN=/path/to/rusty-remind-me REMIND_ME_DB_PATH=$TMPDIR/vmd-throwaway/remind_me.db //!     cargo test -p rusty_vmd_remind_me --test real_cli upstream_removal -- --ignored
//! ```
use rusty_json::Value;
use rusty_vmd::{sync_adr, MemStore, Sync, Vmd};
use rusty_vmd_remind_me::cli_fetch;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} to run this test"))
}

#[test]
#[ignore = "needs the real rusty-remind-me CLI and a project with ADRs"]
fn the_real_export_syncs_and_a_second_sync_changes_nothing() {
    let (bin, project) = (env("REMIND_ME_BIN"), env("REMIND_ME_PROJECT"));
    let scratch = tempfile::tempdir().expect("scratch");
    let mut vmd = Vmd::new(MemStore::new(), MemStore::new());
    let first = sync_adr(&mut vmd, &project, cli_fetch(&bin, scratch.path()), 1).expect("sync");
    let Sync::Fresh { files, removed: 0 } = first else {
        panic!("not fresh: {first:?}");
    };
    assert!(files > 0, "the project has no ADR files");
    let prefix = format!("reports/adr/{project}/");
    let listed = vmd.list().expect("list");
    assert_eq!(listed.len(), files);
    assert!(listed
        .iter()
        .all(|e| e.path.starts_with(&prefix) && e.read_only));
    let second = sync_adr(&mut vmd, &project, cli_fetch(&bin, scratch.path()), 2).expect("sync");
    assert_eq!(second, Sync::Fresh { files, removed: 0 });
    for entry in listed {
        assert!(
            !vmd.open(&entry.path).expect("open").is_empty(),
            "{}",
            entry.path
        );
    }
}

/// Runs the CLI against the throwaway database and returns its output, which must have succeeded.
fn run_ok(bin: &str, args: &[&str]) -> Output {
    let out = Command::new(bin).args(args).output().expect("run CLI");
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// Stops the throwaway database's daemon, whatever the test did.
struct StopDaemon(String);

impl Drop for StopDaemon {
    fn drop(&mut self) {
        let _ = Command::new(&self.0).args(["daemon", "stop"]).output();
    }
}

const ADR: &str = "# ADR-000N: Title N\n\nStatus: Accepted\nDate: 2026-01-01\n\n## Context\nWhy N.\n\n## Decision\nDo N.\n\n## Consequences\nN follows.\n";

/// The id of the stored ADR whose `adr_ref` is `adr_ref`.
fn memory_id(bin: &str, adr_ref: &str) -> String {
    let listed = run_ok(bin, &["list", "--json", "--limit", "100"]);
    let json = Value::parse(&String::from_utf8_lossy(&listed.stdout)).expect("list json");
    let memories = json
        .get("memories")
        .and_then(Value::as_array)
        .expect("memories");
    let found = memories
        .iter()
        .find(|m| m.pointer("/metadata/adr_ref").and_then(Value::as_str) == Some(adr_ref));
    found
        .and_then(|m| m.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("no stored {adr_ref}"))
        .to_string()
}

/// Deletes a memory through the CLI's MCP server (the CLI has no delete command).
fn delete_memory(bin: &str, id: &str) {
    let mut server = Command::new(bin)
        .arg("server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start MCP server");
    let mut stdin = server.stdin.take().expect("stdin");
    let mut stdout = BufReader::new(server.stdout.take().expect("stdout"));
    let mut ask = |request: &str| -> Value {
        writeln!(stdin, "{request}").expect("write request");
        let mut line = String::new();
        stdout.read_line(&mut line).expect("read reply");
        Value::parse(&line).expect("reply json")
    };
    ask(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"vmd-test","version":"1"}}}"#,
    );
    let call = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"remind_me_delete","arguments":{{"memory_id":"{id}"}}}}}}"#
    );
    let reply = ask(&call);
    assert!(
        reply.pointer("/result/isError").is_none(),
        "delete refused: {}",
        reply.to_json_string()
    );
    drop(stdin);
    server.wait().expect("MCP server exit");
}

#[test]
#[ignore = "needs the real rusty-remind-me CLI and a throwaway REMIND_ME_DB_PATH"]
fn upstream_removal_reaches_the_reports() {
    let (bin, db) = (env("REMIND_ME_BIN"), env("REMIND_ME_DB_PATH"));
    let tmp = std::env::temp_dir().canonicalize().expect("temp dir");
    let db_dir = Path::new(&db).parent().expect("db dir");
    std::fs::create_dir_all(db_dir).expect("db dir created");
    assert!(
        db_dir.canonicalize().expect("db dir").starts_with(&tmp),
        "{db} is not under {}: refusing to touch a database that may be real",
        tmp.display()
    );
    assert!(
        !Path::new(&db).exists() || std::fs::metadata(&db).is_ok_and(|m| m.len() < 1 << 20),
        "{db} already holds data: use a new file"
    );
    let _stop = StopDaemon(bin.clone());
    // Any write starts the store's daemon, which `adr import` requires.
    run_ok(&bin, &["add", "throwaway store for the vmd removal test"]);

    let scratch = tempfile::tempdir().expect("scratch");
    let src = scratch.path().join("adr");
    std::fs::create_dir(&src).expect("adr dir");
    for n in ["1", "2"] {
        std::fs::write(
            src.join(format!("000{n}-title-{n}.md")),
            ADR.replace('N', n),
        )
        .expect("adr file");
    }
    let project = "vmd-removal-test";
    run_ok(
        &bin,
        &[
            "adr",
            "import",
            &src.to_string_lossy(),
            "--project",
            project,
            "--repo",
            "throwaway/repo",
            "--apply",
        ],
    );

    let mut vmd = Vmd::new(MemStore::new(), MemStore::new());
    let fetch = || cli_fetch(&bin, scratch.path());
    let first = sync_adr(&mut vmd, project, fetch(), 1).expect("first sync");
    assert_eq!(
        first,
        Sync::Fresh {
            files: 3,
            removed: 0
        },
        "two ADRs and the index"
    );
    let second_adr = format!("reports/adr/{project}/0002-title-2.md");
    assert!(vmd.open(&second_adr).is_ok(), "{second_adr} is reported");

    delete_memory(&bin, &memory_id(&bin, "ADR-0002"));

    let after = sync_adr(&mut vmd, project, fetch(), 2).expect("second sync");
    assert_eq!(
        after,
        Sync::Fresh {
            files: 2,
            removed: 1
        }
    );
    assert!(
        vmd.open(&second_adr).is_err(),
        "{second_adr} should be gone"
    );
    let kept = format!("reports/adr/{project}/0001-title-1.md");
    assert!(vmd.open(&kept).is_ok(), "{kept} should remain");
}
