#![cfg(unix)]
use rusty_vmd::{sync_adr, Error, MemStore, Sync, Vmd};
use rusty_vmd_remind_me::cli_fetch;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// One test at a time: another thread's fork can hold a script's write handle open, and exec then fails with ETXTBSY.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A stand-in CLI: `$1..$6` are `export --template adr --project P --out`, `$7` is DIR.
fn fake(dir: &Path, body: &str) -> std::path::PathBuf {
    let path = dir.join("fake-remind-me");
    std::fs::write(&path, format!("#!/bin/sh\nout=\"$7\"\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn vmd() -> Vmd<MemStore, MemStore> {
    Vmd::new(MemStore::new(), MemStore::new())
}

const OK: &str = "printf 'text A\\n' > \"$out/0001-one.md\"; printf 'index\\n' > \"$out/README.md\"; echo junk > \"$out/notes.txt\"";

#[test]
fn syncs_the_files_the_cli_wrote_and_cleans_up() {
    let _one = serial();
    let tmp = tempfile::tempdir().unwrap();
    let bin = fake(tmp.path(), OK);
    let scratch = tmp.path().join("scratch");
    std::fs::create_dir(&scratch).unwrap();
    let mut v = vmd();
    let out = sync_adr(&mut v, "p", cli_fetch(bin, &scratch), 3).unwrap();
    assert_eq!(
        out,
        Sync::Fresh {
            files: 2,
            removed: 0
        }
    );
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), "text A\n");
    assert_eq!(v.open("reports/adr/p/README.md").unwrap(), "index\n");
    assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 0);
}

#[test]
fn a_failing_cli_is_stale_when_a_snapshot_exists() {
    let _one = serial();
    let tmp = tempfile::tempdir().unwrap();
    let scratch = tmp.path().join("scratch");
    std::fs::create_dir(&scratch).unwrap();
    let mut v = vmd();
    sync_adr(&mut v, "p", cli_fetch(fake(tmp.path(), OK), &scratch), 3).unwrap();
    let bad = fake(tmp.path(), "echo 'database locked' >&2; exit 2");
    let out = sync_adr(&mut v, "p", cli_fetch(bad, &scratch), 8).unwrap();
    assert!(matches!(&out, Sync::Stale { observed_at: 3, why } if why.contains("database locked")));
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), "text A\n");
}

#[test]
fn a_failing_cli_with_no_snapshot_is_the_error() {
    let _one = serial();
    let tmp = tempfile::tempdir().unwrap();
    let bad = fake(tmp.path(), "exit 1");
    let err = sync_adr(&mut vmd(), "p", cli_fetch(bad, tmp.path()), 1).unwrap_err();
    assert!(matches!(err, Error::Source(_)));
}

#[test]
fn a_missing_binary_is_an_io_error() {
    let _one = serial();
    let tmp = tempfile::tempdir().unwrap();
    let err = sync_adr(
        &mut vmd(),
        "p",
        cli_fetch(tmp.path().join("nope"), tmp.path()),
        1,
    )
    .unwrap_err();
    assert!(matches!(err, Error::Io(_)));
}

#[test]
fn a_hung_cli_is_killed_at_the_time_limit() {
    use std::time::{Duration, Instant};
    let _one = serial();
    let tmp = tempfile::tempdir().unwrap();
    let hung = fake(tmp.path(), "exec sleep 30");
    let start = Instant::now();
    let fetch = rusty_vmd_remind_me::cli_fetch_within(hung, tmp.path(), Duration::from_millis(200));
    let err = sync_adr(&mut vmd(), "p", fetch, 1).unwrap_err();
    assert!(
        matches!(&err, Error::Source(m) if m.contains("timed out")),
        "{err:?}"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_chatty_cli_and_a_lingering_helper_neither_fail_nor_hang_the_export() {
    use std::time::{Duration, Instant};
    let _one = serial();
    let tmp = tempfile::tempdir().unwrap();
    // 200 KiB on stderr, then a background helper that keeps stderr open after the CLI exits.
    let body = format!("{OK}; head -c 204800 /dev/zero >&2; (sleep 5 >&2 &)");
    let ok = fake(tmp.path(), &body);
    let start = Instant::now();
    let fetch = rusty_vmd_remind_me::cli_fetch_within(ok, tmp.path(), Duration::from_secs(20));
    let out = sync_adr(&mut vmd(), "p", fetch, 1).unwrap();
    assert_eq!(
        out,
        Sync::Fresh {
            files: 2,
            removed: 0
        }
    );
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "waited for the helper"
    );
    let failing = fake(tmp.path(), "(sleep 5 >&2 &); echo nope >&2; exit 3");
    let fetch = rusty_vmd_remind_me::cli_fetch_within(failing, tmp.path(), Duration::from_secs(20));
    let err = sync_adr(&mut vmd(), "p", fetch, 1).unwrap_err();
    assert!(
        matches!(&err, Error::Source(m) if m.contains("nope")),
        "{err:?}"
    );
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "waited for the helper"
    );
}

#[test]
fn a_cli_flooding_stderr_is_killed_and_leaves_nothing_behind() {
    use std::time::{Duration, Instant};
    let _one = serial();
    let tmp = tempfile::tempdir().unwrap();
    let scratch = tmp.path().join("scratch");
    std::fs::create_dir(&scratch).unwrap();
    let flood = fake(tmp.path(), "exec yes >&2");
    let start = Instant::now();
    let fetch = rusty_vmd_remind_me::cli_fetch_within(flood, &scratch, Duration::from_secs(30));
    let err = sync_adr(&mut vmd(), "p", fetch, 1).unwrap_err();
    assert!(
        matches!(&err, Error::Source(m) if m.contains("stderr")),
        "{err:?}"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 0);
}
