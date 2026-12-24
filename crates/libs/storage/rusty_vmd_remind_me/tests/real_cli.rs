//! Against the real `rusty-remind-me` CLI and its database, which only a machine with
//! remind-me has. Run with:
//!
//! ```text
//! REMIND_ME_BIN=/path/to/rusty-remind-me REMIND_ME_PROJECT=<project with ADRs> \
//!     cargo test -p rusty_vmd_remind_me --test real_cli -- --ignored
//! ```
#![cfg(unix)]
use rusty_vmd::{sync_adr, MemStore, Sync, Vmd};
use rusty_vmd_remind_me::cli_fetch;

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
