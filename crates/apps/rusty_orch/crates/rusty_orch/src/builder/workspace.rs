//! #1380 S1: the base of a project's layered workspace (design §2): a bare
//! mirror of `--repo` that only orch writes, under the workspace `lock`.
//! The layout itself is `orch_bbp::workspace`.

use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::process::Command as StdCommand;

use orch_bbp::workspace::{SessionPaths, Workspace};

use super::live::{git, git_out};

/// The held workspace lock; released on drop.
#[derive(Debug)]
pub struct Lock(#[allow(dead_code)] File);

/// Take the workspace's `lock`, waiting for another holder. Only orch's quick
/// metadata steps hold it (§6.2); no agent process ever does.
///
/// # Errors
///
/// When the workspace directory or lock file cannot be made or locked.
pub fn lock(ws: &Workspace) -> Result<Lock, String> {
    fs::create_dir_all(ws.dir()).map_err(|e| format!("{}: {e}", ws.dir().display()))?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(ws.lock())
        .map_err(|e| format!("{}: {e}", ws.lock().display()))?;
    file.lock()
        .map_err(|e| format!("{}: {e}", ws.lock().display()))?;
    Ok(Lock(file))
}

/// Make sure the base holds `commit`, creating the mirror on first use and
/// fetching `commit` from `repo` when it is missing. Idempotent. Takes `lock`
/// itself.
///
/// # Errors
///
/// When `commit` is not a full object id, or a git step or the lock fails.
pub fn ensure_commit(ws: &Workspace, repo: &Path, commit: &str) -> Result<(), String> {
    Workspace::check_commit(commit).map_err(|e| e.to_string())?;
    // Absolute, so `git -C <base> fetch` resolves it as `clone` did.
    let repo = &repo
        .canonicalize()
        .map_err(|e| format!("{}: {e}", repo.display()))?;
    let _held = lock(ws)?;
    let base = ws.base_objects();
    if !base.join("HEAD").exists() {
        create(&base, repo)?;
    }
    // Before any repair, reuse or fetch.
    bound_to(&base, repo)?;
    // Every call, so a creation cut short after `HEAD` still ends with them.
    retain(&base)?;
    let has = format!("{commit}^{{commit}}");
    if git(&base, &["cat-file", "-e", &has]).is_ok() {
        return Ok(());
    }
    let mut cmd = StdCommand::new("git");
    cmd.arg("-C")
        .arg(&base)
        .arg("fetch")
        .arg("--no-tags")
        .arg(repo)
        .arg(commit);
    git_out(cmd, &["fetch", commit])?;
    git(&base, &["cat-file", "-e", &has])
        .map(drop)
        .map_err(|e| format!("fetched {commit} but the base still lacks it: {e}"))
}

/// Make session `sp`'s clone and its sealed git dir from the base (§3). Both
/// borrow base objects through alternates, so no object is copied. The agent
/// owns `wt/.git`; `seal.git` is orch's and outside every jail root.
///
/// # Errors
///
/// When a directory or a git step fails.
pub fn clone_session(ws: &Workspace, sp: &SessionPaths, commit: &str) -> Result<(), String> {
    Workspace::check_commit(commit).map_err(|e| e.to_string())?;
    let base = ws.base_objects();
    for (what, path) in [("session", &sp.wt), ("seal", &sp.seal)] {
        if path.exists() {
            return Err(format!("{what} path {} already exists", path.display()));
        }
    }
    fs::create_dir_all(&sp.dir).map_err(|e| format!("{}: {e}", sp.dir.display()))?;
    clone_shared(&base, &sp.wt, false)?;
    git(&sp.wt, &["checkout", "--detach", commit])?;
    clone_shared(&base, &sp.seal, true)?;
    // The seal's index starts at the base commit, so a tracked file that
    // `.gitignore` matches stays tracked when the diff stages the worktree.
    git(&sp.seal, &["read-tree", commit]).map(drop)
}

fn clone_shared(base: &Path, to: &Path, bare: bool) -> Result<(), String> {
    let mut cmd = StdCommand::new("git");
    cmd.args(["clone", "--shared", "--no-checkout"]);
    if bare {
        cmd.arg("--bare");
    }
    cmd.arg("--").arg(base).arg(to);
    git_out(cmd, &["clone", "--shared"]).map(drop)
}

/// `git clone --bare --no-local` (nothing hardlinks back into `repo`), then
/// [`retain`].
fn create(base: &Path, repo: &Path) -> Result<(), String> {
    let parent = base.parent().ok_or("base has no parent")?;
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let mut cmd = StdCommand::new("git");
    cmd.args(["clone", "--bare", "--no-local", "--"])
        .arg(repo)
        .arg(base);
    git_out(cmd, &["clone", "--bare", "--no-local"])?;
    retain(base)
}

/// The base is a mirror of one source: refuse a different `repo`, and a base
/// with no recorded source (an interrupted or foreign init), before touching
/// it. The binding is the `remote.origin.url` that `clone --bare` records;
/// equivalent paths to the same source compare equal. Recovery is the
/// operator's: remove the base to rebuild it.
fn bound_to(base: &Path, repo: &Path) -> Result<(), String> {
    bound_with(base, repo, &[])
}

/// [`bound_to`] with extra environment for the one `git config` child, so a
/// test can inject inherited configuration without touching the process.
fn bound_with(base: &Path, repo: &Path, env: &[(&str, &str)]) -> Result<(), String> {
    let args = ["config", "--local", "--get", "remote.origin.url"];
    let mut cmd = StdCommand::new("git");
    cmd.arg("-C").arg(base).args(args).envs(env.iter().copied());
    let url = git_out(cmd, &args).map_err(|_| {
        format!(
            "{} records no source repository; remove it to rebuild",
            base.display()
        )
    })?;
    let url = url.trim();
    let bound = Path::new(url).canonicalize().unwrap_or_else(|_| url.into());
    if bound == repo {
        return Ok(());
    }
    Err(format!(
        "{} mirrors {}, not {}",
        base.display(),
        bound.display(),
        repo.display()
    ))
}

/// The settings that keep every object a builder clone may borrow (§2).
fn retain(base: &Path) -> Result<(), String> {
    for (k, v) in [("gc.pruneExpire", "never"), ("gc.auto", "0")] {
        git(base, &["config", k, v])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    fn sh(dir: &Path, script: &str) -> String {
        let out = StdCommand::new("sh")
            .arg("-c")
            .arg(script)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("orch-ws-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A repo with one commit; returns (repo, head).
    fn repo(root: &Path) -> (std::path::PathBuf, String) {
        let r = root.join("repo");
        fs::create_dir_all(&r).unwrap();
        sh(
            &r,
            "git init -q -b main . && echo a > f && git add f && git commit -qm one",
        );
        let head = sh(&r, "git rev-parse HEAD");
        (r, head)
    }

    #[test]
    fn the_base_is_created_once_and_a_second_call_changes_nothing() {
        let root = tmp("idem");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        let base = ws.base_objects();
        assert_eq!(sh(&base, "git config gc.pruneExpire"), "never");
        assert_eq!(sh(&base, "git config gc.auto"), "0");
        let before = sh(&base, "git count-objects -v");
        ensure_commit(&ws, &r, &head).unwrap();
        assert_eq!(sh(&base, "git count-objects -v"), before);
        fs::remove_dir_all(&root).unwrap();
    }

    fn base_state(ws: &Workspace) -> String {
        sh(
            &ws.base_objects(),
            "git config --list; git count-objects -v; git for-each-ref",
        )
    }

    #[test]
    fn a_base_refuses_a_different_source_and_stays_unchanged() {
        let root = tmp("bound");
        let (a, head_a) = repo(&root);
        let b = root.join("other");
        fs::create_dir_all(&b).unwrap();
        sh(
            &b,
            "git init -q . && echo z > z && git add z && git commit -qm z",
        );
        let head_b = sh(&b, "git rev-parse HEAD");
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &a, &head_a).unwrap();
        let before = base_state(&ws);
        let err = ensure_commit(&ws, &b, &head_b).unwrap_err();
        assert!(err.contains("mirrors"), "{err}");
        assert_eq!(base_state(&ws), before);
        // The refused commit is not fetched either.
        assert!(git(&ws.base_objects(), &["cat-file", "-e", &head_b]).is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn equivalent_paths_to_the_same_source_are_accepted() {
        let root = tmp("equiv");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&r, &link).unwrap();
        ensure_commit(&ws, &link, &head).unwrap();
        let dotted = r.join("..").join(r.file_name().unwrap());
        ensure_commit(&ws, &dotted, &head).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_base_with_no_recorded_source_is_refused_unchanged() {
        let root = tmp("nosrc");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        // An init cut short or made by hand: a bare repo, no origin.
        fs::create_dir_all(ws.base_objects()).unwrap();
        sh(&ws.base_objects(), "git init -q --bare .");
        let before = base_state(&ws);
        let err = ensure_commit(&ws, &r, &head).unwrap_err();
        assert!(err.contains("no source"), "{err}");
        assert_eq!(base_state(&ws), before);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_inherited_origin_url_is_not_a_binding() {
        let root = tmp("inherit");
        let (r, _) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        fs::create_dir_all(ws.base_objects()).unwrap();
        sh(&ws.base_objects(), "git init -q --bare .");
        // A global or system `remote.origin.url` naming `r`, given to the one
        // child only: it must not count as the base's own binding.
        let r_str = r.to_str().unwrap();
        let inherited = [
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "remote.origin.url"),
            ("GIT_CONFIG_VALUE_0", r_str),
        ];
        let err = bound_with(&ws.base_objects(), &r.canonicalize().unwrap(), &inherited);
        assert!(err.unwrap_err().contains("no source"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_existing_base_missing_its_retention_settings_gets_them() {
        let root = tmp("retain");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        // Creation cut short after the source was recorded: no settings.
        ensure_commit(&ws, &r, &head).unwrap();
        sh(
            &ws.base_objects(),
            "git config --unset gc.pruneExpire; git config --unset gc.auto",
        );
        ensure_commit(&ws, &r, &head).unwrap();
        assert_eq!(sh(&ws.base_objects(), "git config gc.pruneExpire"), "never");
        assert_eq!(sh(&ws.base_objects(), "git config gc.auto"), "0");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_relative_source_repo_works_for_creation_and_for_a_later_fetch() {
        let root = tmp("rel");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        // The same path from the test's cwd, spelled relative.
        let cwd = std::env::current_dir().unwrap();
        let up: std::path::PathBuf = cwd.components().skip(1).map(|_| "..").collect();
        let rel = up.join(r.strip_prefix("/").unwrap());
        assert!(rel.is_relative());
        ensure_commit(&ws, &rel, &head).unwrap();
        sh(&r, "echo b > f && git commit -qam two");
        let next = sh(&r, "git rev-parse HEAD");
        ensure_commit(&ws, &rel, &next).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_commit_made_after_creation_is_fetched() {
        let root = tmp("fetch");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        sh(&r, "echo b > f && git commit -qam two");
        let next = sh(&r, "git rev-parse HEAD");
        assert!(git(&ws.base_objects(), &["cat-file", "-e", &next]).is_err());
        ensure_commit(&ws, &r, &next).unwrap();
        assert!(git(&ws.base_objects(), &["cat-file", "-e", &next]).is_ok());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_unknown_or_malformed_commit_is_refused() {
        let root = tmp("bad");
        let (r, _) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        assert!(ensure_commit(&ws, &r, "main").is_err());
        assert!(ensure_commit(&ws, &r, &"1".repeat(40)).is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_second_taker_waits_for_the_lock() {
        let root = tmp("lock");
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        let held = lock(&ws).unwrap();
        let (tx, rx) = mpsc::channel();
        let w2 = ws.clone();
        let t = thread::spawn(move || {
            let _l = lock(&w2).unwrap();
            tx.send(()).unwrap();
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "took a held lock"
        );
        drop(held);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        t.join().unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}
