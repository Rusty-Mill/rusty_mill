//! `deploy/backup.sh` against synthetic databases and a disposable local destination: copies
//! are verified pairs, retention counts only pairs, a failed checksum or shipment never costs
//! the last good copies, a wiped local directory never prunes the destination, and an absent
//! mount is refused. Linux only; needs bash, python3 and rsync (a missing tool fails the test).
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use uuid::Uuid;

struct Rig {
    root: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("mill_backup_{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("dest")).expect("rig dir"); // the target exists, as a mount does
        let db = root.join("board.db");
        let made = Command::new("python3")
            .args(["-I", "-c", "import sqlite3,sys;c=sqlite3.connect(sys.argv[1]);c.execute('pragma journal_mode=wal');c.execute('create table t(x)');c.execute('insert into t values(42)');c.commit()"])
            .arg(&db)
            .status()
            .expect("python3");
        assert!(made.success());
        Self { root }
    }

    fn local(&self) -> PathBuf {
        self.root.join("local")
    }

    fn dest(&self) -> PathBuf {
        self.root.join("dest")
    }

    /// `backup.sh <mode>` with `keep` copies, and `extra` env pairs; `bin` is put first on PATH.
    fn run(&self, mode: &str, keep: u32, bin: Option<&Path>, extra: &[(&str, &str)]) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("deploy/backup.sh");
        let path = match bin {
            Some(b) => format!("{}:/usr/bin:/bin", b.display()),
            None => "/usr/bin:/bin".into(),
        };
        Command::new("bash")
            .arg(script)
            .arg(mode)
            .env_clear()
            .env("PATH", path)
            .env("MILL_BOARD_DB", self.root.join("board.db"))
            .env("MILL_BOARD_BACKUP_DIR", self.local())
            .env("MILL_BOARD_BACKUP_KEEP", keep.to_string())
            .env("MILL_BOARD_BACKUP_DEST", self.dest())
            .env("MILL_BOARD_BACKUP_WAIT_SECS", "0") // no real waiting unless a test asks
            .envs(extra.iter().copied())
            .output()
            .expect("bash")
    }

    /// A directory with `name` as an executable shell script.
    fn fake(&self, name: &str, body: &str) -> PathBuf {
        let bin = self.root.join(format!("bin_{name}"));
        fs::create_dir_all(&bin).expect("bin");
        let file = bin.join(name);
        fs::write(&file, format!("#!/bin/sh\n{body}\n")).expect("fake");
        Command::new("chmod")
            .arg("755")
            .arg(&file)
            .status()
            .expect("chmod");
        bin
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).ok();
    }
}

fn ok(out: &Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn pairs(dir: &Path) -> Vec<String> {
    names(dir)
        .into_iter()
        .filter(|n| n.ends_with(".sqlite3.gz"))
        .collect()
}

fn host() -> String {
    let host = Command::new("hostname")
        .arg("-s")
        .output()
        .expect("hostname");
    String::from_utf8_lossy(&host.stdout).trim().to_owned()
}

fn dest_host(rig: &Rig) -> PathBuf {
    rig.dest().join(host())
}

fn snap(rig: &Rig, keep: u32) {
    ok(&rig.run("snapshot", keep, None, &[]));
    std::thread::sleep(std::time::Duration::from_millis(1100)); // names are per second
}

#[test]
fn snapshot_is_a_verified_pair_and_retention_keeps_the_newest() {
    let rig = Rig::new();
    for _ in 0..3 {
        snap(&rig, 2);
    }
    let kept = pairs(&rig.local());
    assert_eq!(kept.len(), 2, "{:?}", names(&rig.local()));
    assert_eq!(
        names(&rig.local()).len(),
        5,
        "gzip + checksum each, and the lock file"
    );
    let check = Command::new("sha256sum")
        .arg("-c")
        .arg(format!("{}.sha256", kept[1]))
        .current_dir(rig.local())
        .output()
        .expect("sha256sum");
    assert!(check.status.success());
    let restored = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "gunzip -c {} > r.db && python3 -I -c \"import sqlite3;print(sqlite3.connect('r.db').execute('select x from t').fetchone()[0])\"",
            kept[1]
        ))
        .current_dir(rig.local())
        .output()
        .expect("restore");
    assert_eq!(String::from_utf8_lossy(&restored.stdout).trim(), "42");
}

#[test]
fn a_missing_or_corrupt_database_leaves_the_good_copies() {
    let rig = Rig::new();
    snap(&rig, 3);
    let before = names(&rig.local());
    fs::write(
        rig.root.join("board.db"),
        b"not a database at all, just text",
    )
    .expect("corrupt");
    let out = rig.run("snapshot", 3, None, &[]);
    assert!(!out.status.success());
    assert_eq!(names(&rig.local()), before);
}

#[test]
fn a_failed_checksum_publishes_nothing_and_costs_no_copy() {
    let rig = Rig::new();
    snap(&rig, 1);
    let before = names(&rig.local());
    let bin = rig.fake("sha256sum", "exit 1");
    let out = rig.run("snapshot", 1, Some(&bin), &[]);
    assert!(!out.status.success());
    assert_eq!(
        names(&rig.local()),
        before,
        "the one good pair is still there, nothing else"
    );
}

#[test]
fn a_gzip_without_its_checksum_is_not_a_copy() {
    let rig = Rig::new();
    snap(&rig, 1);
    let stray = rig.local().join("mill-board-29990101T000000Z.sqlite3.gz");
    fs::write(&stray, b"half").expect("stray");
    // It sorts newest: retention must not count it, and the next snapshot removes it.
    ok(&rig.run("ship", 1, None, &[]));
    let sent = names(&dest_host(&rig));
    assert!(sent.iter().all(|n| !n.contains("29990101")), "{sent:?}");
    snap(&rig, 1);
    assert!(!stray.exists());
    assert_eq!(pairs(&rig.local()).len(), 1);
}

#[test]
fn ship_mirrors_the_newest_and_prunes_the_destination() {
    let rig = Rig::new();
    snap(&rig, 3);
    ok(&rig.run("ship", 3, None, &[]));
    assert_eq!(pairs(&dest_host(&rig)).len(), 1);
    snap(&rig, 3);
    snap(&rig, 3);
    ok(&rig.run("ship", 3, None, &[]));
    assert_eq!(pairs(&dest_host(&rig)).len(), 3);
    snap(&rig, 1);
    ok(&rig.run("ship", 1, None, &[]));
    assert_eq!(
        pairs(&dest_host(&rig)).len(),
        1,
        "keep=1 prunes the destination"
    );
}

#[test]
fn a_wiped_local_directory_never_prunes_the_destination() {
    let rig = Rig::new();
    for _ in 0..3 {
        snap(&rig, 3);
    }
    ok(&rig.run("ship", 3, None, &[]));
    fs::remove_dir_all(rig.local()).expect("wipe");
    snap(&rig, 3);
    let out = rig.run("ship", 3, None, &[]);
    ok(&out);
    assert_eq!(pairs(&dest_host(&rig)).len(), 4, "the old three stay");
    assert!(String::from_utf8_lossy(&out.stderr).contains("not pruning"));
}

#[test]
fn a_failed_shipment_prunes_nothing() {
    let rig = Rig::new();
    for _ in 0..2 {
        snap(&rig, 1);
        ok(&rig.run("ship", 1, None, &[]));
    }
    let sent = names(&dest_host(&rig));
    snap(&rig, 1);
    // Every rsync call fails: the first (adding) pass dies before any prune.
    let bin = rig.fake("rsync", "exit 23");
    let out = rig.run("ship", 1, Some(&bin), &[]);
    assert!(!out.status.success());
    assert_eq!(
        names(&dest_host(&rig)),
        sent,
        "last known-good copy stays, nothing else changes"
    );
    // Only the pruning pass (--delete) fails: the new pair has landed, nothing was deleted.
    let bin = rig.fake(
        "rsync",
        "for a in \"$@\"; do [ \"$a\" = --delete ] && exit 23; done; exec /usr/bin/rsync \"$@\"",
    );
    let _ = rig.run("ship", 1, Some(&bin), &[]);
    assert!(
        pairs(&dest_host(&rig)).len() >= 2,
        "nothing pruned before the new copy landed"
    );
}

#[test]
fn a_destination_that_is_not_visible_is_waited_for_then_refused() {
    let rig = Rig::new();
    snap(&rig, 1);
    let late = rig.root.join("late");
    let late_s = late.to_str().expect("utf-8");
    let wait = [
        ("MILL_BOARD_BACKUP_DEST", late_s),
        ("MILL_BOARD_BACKUP_WAIT_TRIES", "2"),
        ("MILL_BOARD_BACKUP_WAIT_SECS", "0"),
    ];
    let out = rig.run("ship", 1, None, &wait);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not visible"));
    assert!(!late.exists(), "nothing was created for it");

    // It shows up while the script waits: the shipment goes ahead.
    let maker = late.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        fs::create_dir_all(maker).expect("late dir");
    });
    let slow = [
        ("MILL_BOARD_BACKUP_DEST", late_s),
        ("MILL_BOARD_BACKUP_WAIT_TRIES", "4"),
        ("MILL_BOARD_BACKUP_WAIT_SECS", "1"),
    ];
    ok(&rig.run("ship", 1, None, &slow));
    t.join().expect("thread");
    assert!(
        !pairs(&late.join(host())).is_empty(),
        "shipped once visible"
    );
}

#[test]
fn the_destination_and_marker_appearing_together_are_waited_for() {
    let rig = Rig::new();
    snap(&rig, 1);
    let share = rig.root.join("share");
    let marker = share.join(".beast-share");
    let (share_s, marker_s) = (
        share.to_str().expect("utf-8"),
        marker.to_str().expect("utf-8"),
    );
    let env = [
        ("MILL_BOARD_BACKUP_DEST", share_s),
        ("MILL_BOARD_BACKUP_REQUIRE_FILE", marker_s),
        ("MILL_BOARD_BACKUP_WAIT_TRIES", "2"),
    ];
    // Never appears: refused on the marker, nothing created or shipped.
    let out = rig.run("ship", 1, None, &env);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not the expected share"));
    assert!(!share.exists());

    // The directory shows up first, the marker a moment later: the retry sees both.
    let (d, m) = (share.clone(), marker.clone());
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        fs::create_dir_all(&d).expect("share dir");
        std::thread::sleep(std::time::Duration::from_millis(500));
        fs::write(m, "").expect("marker");
    });
    let slow = [
        ("MILL_BOARD_BACKUP_DEST", share_s),
        ("MILL_BOARD_BACKUP_REQUIRE_FILE", marker_s),
        ("MILL_BOARD_BACKUP_WAIT_TRIES", "6"),
        ("MILL_BOARD_BACKUP_WAIT_SECS", "1"),
    ];
    ok(&rig.run("ship", 1, None, &slow));
    t.join().expect("thread");
    assert!(
        !pairs(&share.join(host())).is_empty(),
        "shipped once both were visible"
    );
}

#[test]
fn an_absent_mount_is_refused() {
    let rig = Rig::new();
    snap(&rig, 1);
    let missing = rig.root.join("not_mounted");
    let out = rig.run(
        "ship",
        1,
        None,
        &[(
            "MILL_BOARD_BACKUP_REQUIRE_MOUNT",
            missing.to_str().expect("utf-8"),
        )],
    );
    assert!(!out.status.success());
    assert!(!dest_host(&rig).exists(), "nothing shipped");
}

/// Overwrites four bytes in `file` without changing its size or modification time, so rsync's
/// quick check still thinks it is the same file.
fn corrupt_in_place(file: &Path) {
    let reference = file.with_extension("ref");
    fs::copy(file, &reference).expect("ref");
    Command::new("touch")
        .arg("-r")
        .arg(file)
        .arg(&reference)
        .status()
        .expect("touch");
    let shell = format!(
        "printf 'XXXX' | dd of='{}' bs=1 seek=12 conv=notrunc 2>/dev/null && touch -r '{}' '{}'",
        file.display(),
        reference.display(),
        file.display()
    );
    assert!(
        Command::new("sh")
            .arg("-c")
            .arg(shell)
            .status()
            .expect("dd")
            .success()
    );
    fs::remove_file(reference).ok();
}

#[test]
fn a_gzip_that_does_not_match_its_checksum_counts_for_nothing() {
    let rig = Rig::new();
    snap(&rig, 2);
    ok(&rig.run("ship", 2, None, &[]));
    let good = pairs(&dest_host(&rig));
    snap(&rig, 2);
    let bad = pairs(&rig.local()).pop().expect("newest");
    corrupt_in_place(&rig.local().join(&bad));
    // The damaged copy is not shipped, and it does not stand in for the good one at retention.
    let out = rig.run("ship", 2, None, &[]);
    ok(&out);
    assert!(String::from_utf8_lossy(&out.stderr).contains("does not match its checksum"));
    assert_eq!(
        pairs(&dest_host(&rig)),
        good,
        "the verified copy is still the only one off-host"
    );
}

#[test]
fn a_damaged_copy_at_the_receiver_stops_pruning() {
    let rig = Rig::new();
    for _ in 0..2 {
        snap(&rig, 3);
    }
    ok(&rig.run("ship", 3, None, &[]));
    let there = pairs(&dest_host(&rig));
    assert_eq!(there.len(), 2);
    corrupt_in_place(&dest_host(&rig).join(&there[1]));
    snap(&rig, 2); // local keeps the newest two: the oldest copy is no longer local
    let out = rig.run("ship", 2, None, &[]);
    assert!(
        !out.status.success(),
        "a receiver that differs is not trusted to prune"
    );
    assert!(
        pairs(&dest_host(&rig)).contains(&there[0]),
        "the oldest off-host copy survives"
    );
}

#[test]
fn a_second_run_is_refused_while_one_holds_the_lock() {
    let rig = Rig::new();
    snap(&rig, 2);
    let before = names(&rig.local());
    let mut holder = Command::new("flock")
        .arg(rig.local().join(".lock"))
        .args(["sleep", "30"])
        .spawn()
        .expect("flock");
    std::thread::sleep(std::time::Duration::from_millis(500));
    let snapshot = rig.run("snapshot", 2, None, &[]);
    let ship = rig.run("ship", 2, None, &[]);
    holder.kill().ok();
    holder.wait().ok();
    for out in [snapshot, ship] {
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("another mill-board-backup"));
    }
    let after: Vec<String> = names(&rig.local())
        .into_iter()
        .filter(|n| n != ".lock")
        .collect();
    assert_eq!(
        after,
        before
            .into_iter()
            .filter(|n| n != ".lock")
            .collect::<Vec<_>>()
    );
    assert!(!dest_host(&rig).exists(), "nothing shipped");
}

#[test]
fn an_emptied_staging_directory_never_prunes() {
    let rig = Rig::new();
    for _ in 0..2 {
        snap(&rig, 3);
    }
    ok(&rig.run("ship", 3, None, &[]));
    let there = names(&dest_host(&rig));
    // Stands in for another run that rebuilt the staging directory mid-flight: it is emptied
    // during the verification pass, which then sees nothing to differ.
    let body = format!(
        "case \"$*\" in *--itemize-changes*) rm -f '{}'/.ship/* ;; esac; exec /usr/bin/rsync \"$@\"",
        rig.local().display()
    );
    let bin = rig.fake("rsync", &body);
    let out = rig.run("ship", 3, Some(&bin), &[]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("staging changed"));
    assert_eq!(
        names(&dest_host(&rig)),
        there,
        "every off-host copy survives"
    );
}

#[test]
fn a_staging_directory_with_the_right_count_but_the_wrong_names_never_prunes() {
    let rig = Rig::new();
    for _ in 0..2 {
        snap(&rig, 3);
    }
    ok(&rig.run("ship", 3, None, &[]));
    let there = names(&dest_host(&rig));
    // Swaps one expected link for a stray one during verification: the entry count still matches.
    let body = format!(
        "case \"$*\" in *--itemize-changes*) cd '{}'/.ship && rm -f \"$(ls | head -n1)\" && ln -s /nonexistent stray ;; esac; exec /usr/bin/rsync \"$@\"",
        rig.local().display()
    );
    let bin = rig.fake("rsync", &body);
    let out = rig.run("ship", 3, Some(&bin), &[]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("staging changed"));
    assert_eq!(
        names(&dest_host(&rig)),
        there,
        "every off-host copy survives"
    );
}

#[test]
fn a_missing_marker_file_is_refused_and_a_present_one_ships() {
    let rig = Rig::new();
    snap(&rig, 1);
    let marker = rig.root.join(".beast-share");
    let env = [(
        "MILL_BOARD_BACKUP_REQUIRE_FILE",
        marker.to_str().expect("utf-8"),
    )];
    let out = rig.run("ship", 1, None, &env);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not the expected share"));
    assert!(!dest_host(&rig).exists(), "nothing shipped");
    fs::create_dir(&marker).expect("dir");
    let out = rig.run("ship", 1, None, &env);
    assert!(!out.status.success(), "a directory is not a marker");
    assert!(!dest_host(&rig).exists(), "nothing shipped");
    fs::remove_dir(&marker).expect("rm dir");
    fs::write(&marker, "").expect("marker");
    ok(&rig.run("ship", 1, None, &env));
    assert!(
        !pairs(&dest_host(&rig)).is_empty(),
        "shipped once the marker exists"
    );
}

#[test]
fn a_symlinked_marker_is_refused() {
    let rig = Rig::new();
    snap(&rig, 1);
    let target = rig.root.join("target");
    fs::write(&target, "").expect("target");
    let marker = rig.root.join(".beast-share");
    std::os::unix::fs::symlink(&target, &marker).expect("symlink");
    let env = [(
        "MILL_BOARD_BACKUP_REQUIRE_FILE",
        marker.to_str().expect("utf-8"),
    )];
    assert!(!rig.run("ship", 1, None, &env).status.success());
    assert!(!dest_host(&rig).exists(), "nothing shipped");
}
