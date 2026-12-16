#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Deterministic contention at the actual repository administration boundary.
use super::*;
use std::process::Child;

struct Fixture(PathBuf);
impl Fixture {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("worktree_admin_{}_{tag}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q"]);
        std::fs::write(root.join("flag"), b"base\n").unwrap();
        git(&root, &["add", "."]);
        git(
            &root,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "commit",
                "-qm",
                "base",
            ],
        );
        Self(root)
    }
    fn repo(&self) -> Repo {
        Repo::open(&self.0).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// Child executes only existing public library entry points. Separate processes
// ensure an in-process mutex would not satisfy the regression.
#[test]
fn metadata_worker() {
    let Some(root) = std::env::var_os("WORKTREE_ADMIN_FIXTURE") else {
        return;
    };
    let root = PathBuf::from(root);
    let mode = std::env::var("WORKTREE_ADMIN_MODE").unwrap();
    // Resolve an alias independently, not by cloning the parent's Repo.
    let repo = Repo::open(&root.join(".")).unwrap();
    std::fs::write(root.join(format!("{mode}.ready")), b"").unwrap();
    let target = root.join("worker");
    match mode.as_str() {
        "remove" => repo.remove(&target).unwrap(),
        "detached" => {
            repo.add_detached(&target, "HEAD").unwrap();
        }
        "branch" => {
            repo.add_branch(&target, "worker", "HEAD").unwrap();
        }
        "inspect" => {
            repo.admin_dir(&target).unwrap();
        }
        "changed" => {
            repo.changed(&target).unwrap();
        }
        "discard" => repo.discard(&target).unwrap(),
        "commit" => {
            repo.commit(
                &target,
                "fixture",
                Author {
                    name: "t",
                    email: "t@example.invalid",
                },
            )
            .unwrap();
        }
        _ => panic!("unexpected fixture mode"),
    }
}
fn worker(root: &Path, mode: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "admin_tests::metadata_worker", "--nocapture"])
        .env("WORKTREE_ADMIN_FIXTURE", root)
        .env("WORKTREE_ADMIN_MODE", mode)
        .spawn()
        .unwrap()
}
fn ready(root: &Path, mode: &str, child: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !root.join(format!("{mode}.ready")).exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "worker exited before entry"
        );
        assert!(Instant::now() < deadline, "worker entry timeout");
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn joined(child: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "worker: {status}");
            return;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("worker completion timeout");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn removal_waits_for_sibling_admin_publication_and_other_repositories_proceed() {
    let f = Fixture::new("remove");
    let repo = f.repo();
    let target = repo.add_detached(&f.0.join("worker"), "HEAD").unwrap();
    let sibling = repo.add_detached(&f.0.join("sibling"), "HEAD").unwrap();
    let guard = AdminLock::acquire(&repo.git_dir()).unwrap();
    // Deliberately hold the exact incomplete sibling metadata seen in the
    // protected failure. Removal must not ask git to enumerate this prefix.
    let commondir = repo.git_dir().join("worktrees/sibling/commondir");
    let held = commondir.with_extension("held");
    std::fs::rename(&commondir, &held).unwrap();
    let mut child = worker(&f.0, "remove");
    ready(&f.0, "remove", &mut child);
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        child.try_wait().unwrap().is_none(),
        "remove bypassed held administration"
    );
    assert!(target.exists());
    // No process-global lock, nor lock held across task execution.
    let other = Fixture::new("independent");
    let mut unrelated = worker(&other.0, "detached");
    joined(&mut unrelated);
    std::fs::write(sibling.join("parallel-task"), b"execution remains parallel").unwrap();
    std::fs::rename(held, commondir).unwrap();
    drop(guard);
    joined(&mut child);
    assert!(!target.exists());
    assert!(sibling.exists());
    repo.remove(&sibling).unwrap();
}

#[test]
fn all_metadata_entry_points_wait_on_the_same_repository_guard() {
    for mode in [
        "detached", "branch", "inspect", "changed", "discard", "commit",
    ] {
        let f = Fixture::new(mode);
        let repo = f.repo();
        if !matches!(mode, "detached" | "branch") {
            repo.add_detached(&f.0.join("worker"), "HEAD").unwrap();
        }
        let guard = AdminLock::acquire(&repo.git_dir()).unwrap();
        let mut child = worker(&f.0, mode);
        ready(&f.0, mode, &mut child);
        std::thread::sleep(Duration::from_millis(100));
        assert!(child.try_wait().unwrap().is_none(), "{mode} bypassed guard");
        assert!(!repo.git_dir().join("worktrees/worker").exists() || f.0.join("worker").exists());
        drop(guard);
        joined(&mut child);
        repo.remove(&f.0.join("worker")).unwrap();
    }
}

#[test]
fn retained_lock_is_not_stolen_and_errors_release_only_our_guard() {
    let f = Fixture::new("errors");
    let repo = f.repo();
    let path = repo.git_dir().join("rusty-worktree-admin.lock");
    std::fs::create_dir(&path).unwrap();
    assert!(AdminLock::until(&repo.git_dir(), Instant::now()).is_err());
    assert!(path.is_dir(), "never remove an existing lock");
    std::fs::remove_dir(&path).unwrap();
    assert!(repo.remove(&f.0.join("missing")).is_err());
    assert!(!path.exists(), "git failure releases the guard");
    let target = repo.add_detached(&f.0.join("worker"), "HEAD").unwrap();
    repo.remove(&target).unwrap();
}
