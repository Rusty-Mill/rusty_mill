//! `deploy/deploy.sh` against a throwaway git repo and stub `cargo`, `systemctl` and `curl`:
//! --dry-run changes nothing, a good deploy keeps `.prev`, a failed health check restores it,
//! and a bad ref or a dirty tree stops before the build. Linux only; needs bash and git.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use uuid::Uuid;

struct Rig {
    root: PathBuf,
}

fn sh(dir: &Path, args: &[&str]) {
    let ok = Command::new(args[0])
        .args(&args[1..])
        .current_dir(dir)
        .status()
        .expect("spawn");
    assert!(ok.success(), "{args:?}");
}

fn exe(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).expect("stub");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("mill_deploy_{}", Uuid::new_v4()));
        let (origin, repo, stubs, bin) = (
            root.join("origin.git"),
            root.join("repo"),
            root.join("stubs"),
            root.join("bin"),
        );
        for d in [&origin, &repo, &stubs, &bin] {
            fs::create_dir_all(d).expect("dir");
        }
        sh(&origin, &["git", "init", "--bare", "-q", "-b", "main"]);
        sh(&repo, &["git", "init", "-q", "-b", "main"]);
        fs::write(repo.join("f"), "x").expect("file");
        sh(&repo, &["git", "add", "f"]);
        sh(
            &repo,
            &[
                "git",
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "c",
            ],
        );
        sh(
            &repo,
            &[
                "git",
                "remote",
                "add",
                "origin",
                origin.to_str().expect("utf8"),
            ],
        );
        sh(&repo, &["git", "push", "-q", "origin", "main"]);
        // cargo "builds" the new binary; systemctl logs and is active unless told otherwise; curl follows HEALTH.
        exe(
            &stubs.join("cargo"),
            "mkdir -p \"$CARGO_TARGET_DIR/release\"; echo new > \"$CARGO_TARGET_DIR/release/rusty_mill_board\"",
        );
        exe(&stubs.join("systemctl"), "echo \"$@\" >> \"$LOG\"");
        exe(&stubs.join("curl"), "[ \"$HEALTH\" = up ]");
        fs::write(bin.join("rusty_mill_board"), "old").expect("old");
        Self { root }
    }

    fn run(&self, args: &[&str], health: &str) -> Output {
        let path = format!("{}:/usr/bin:/bin", self.root.join("stubs").display());
        Command::new("bash")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("deploy/deploy.sh"))
            .args(args)
            .current_dir(self.root.join("repo"))
            .env_clear()
            .env("PATH", path)
            .env("HOME", &self.root)
            .env("MILL_BOARD_SUDO", "")
            .env("MILL_BOARD_INSTALL_DIR", self.root.join("bin"))
            .env("MILL_BOARD_HEALTH_TRIES", "1")
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env("LOG", self.root.join("log"))
            .env("HEALTH", health)
            .output()
            .expect("bash")
    }

    fn live(&self) -> String {
        fs::read_to_string(self.root.join("bin/rusty_mill_board"))
            .expect("live")
            .trim()
            .into()
    }

    fn log(&self) -> String {
        fs::read_to_string(self.root.join("log")).unwrap_or_default()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn dry_run_prints_every_step_and_changes_nothing() {
    let rig = Rig::new();
    let out = rig.run(&["--dry-run", "main"], "up");
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    for s in [
        "cargo build --release",
        "systemctl start mill-board-backup.service",
        "rusty_mill_board.prev",
        "systemctl restart mill-board",
        "curl -fsS",
    ] {
        assert!(t.contains(s), "missing {s}: {t}");
    }
    assert_eq!(rig.live(), "old");
    assert!(
        !rig.root.join("repo/.git/FETCH_HEAD").exists(),
        "dry run must not fetch"
    );
    assert!(rig.log().is_empty() && !rig.root.join("bin/rusty_mill_board.prev").exists());
}

#[test]
fn good_deploy_backs_up_first_and_keeps_prev() {
    let rig = Rig::new();
    let out = rig.run(&["main"], "up");
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(rig.live(), "new");
    assert_eq!(
        fs::read_to_string(rig.root.join("bin/rusty_mill_board.prev")).expect("prev"),
        "old"
    );
    let log = rig.log();
    assert!(
        log.find("start mill-board-backup").expect("backup")
            < log.find("restart mill-board").expect("restart"),
        "{log}"
    );
}

#[test]
fn failed_health_check_restores_prev_and_exits_nonzero() {
    let rig = Rig::new();
    let out = rig.run(&["main"], "down");
    assert!(!out.status.success());
    assert!(text(&out).contains("rolling back"));
    assert_eq!(rig.live(), "old");
    assert_eq!(
        rig.log().matches("restart mill-board").count(),
        2,
        "restart, then restart after restore"
    );
}

#[test]
fn failed_restart_restores_prev() {
    let rig = Rig::new();
    // The first restart (the new binary) fails; the restart after the restore succeeds.
    exe(
        &rig.root.join("stubs/systemctl"),
        "echo \"$@\" >> \"$LOG\"; [ \"$1\" != restart ] || [ \"$(grep -c restart \"$LOG\")\" -gt 1 ]",
    );
    let out = rig.run(&["main"], "up");
    assert!(!out.status.success());
    assert!(text(&out).contains("rolling back"), "{}", text(&out));
    assert_eq!(rig.live(), "old");
    assert_eq!(rig.log().matches("restart mill-board").count(), 2);
}

#[test]
fn unknown_ref_stops_before_the_build() {
    let rig = Rig::new();
    let out = rig.run(&["no-such-ref"], "up");
    assert!(!out.status.success());
    assert!(text(&out).contains("cannot resolve"));
    assert!(!rig.root.join("target").exists());
}

#[test]
fn dirty_tree_stops_before_the_build() {
    let rig = Rig::new();
    fs::write(rig.root.join("repo/f"), "changed").expect("dirty");
    let out = rig.run(&["main"], "up");
    assert!(!out.status.success());
    assert!(text(&out).contains("uncommitted"));
    assert!(!rig.root.join("target").exists());
}
