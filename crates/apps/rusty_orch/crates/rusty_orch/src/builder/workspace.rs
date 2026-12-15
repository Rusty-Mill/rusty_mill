//! #1380 S1: the base of a project's layered workspace (design §2): a bare
//! mirror of `--repo` that only orch writes, under the workspace `lock`.
//! The layout itself is `orch_bbp::workspace`.

use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use orch_bbp::workspace::{SessionPaths, Workspace};

use orch_bbp::bounded::output_within;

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

/// The read-only checkout of `commit` that critics share, `views/<commit>`
/// (§1, §3). Made once from the base under the lock, then reused; its files
/// and directories lose their write bits (Landlock is the boundary, since
/// agents share orch's uid in v0). Returns its path.
///
/// # Errors
///
/// When `commit` is not a full object id, the base lacks it, or a git or
/// filesystem step fails.
pub fn ensure_view(ws: &Workspace, commit: &str) -> Result<PathBuf, String> {
    let view = ws.view(commit).map_err(|e| e.to_string())?;
    let _held = lock(ws)?;
    // Each use rewrites the marker, so its mtime is the view's last use (D259).
    let used = view_used_path(ws, commit);
    fs::create_dir_all(view.parent().ok_or("view has no parent")?)
        .and_then(|()| fs::write(&used, b""))
        .map_err(|e| format!("{}: {e}", used.display()))?;
    if view.exists() {
        return Ok(view);
    }
    let parent = view.parent().ok_or("view has no parent")?;
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    // Built beside `view` and renamed within `views/`: a directory with no
    // write bit cannot move to another parent, but it can be renamed in place.
    let tree = parent.join(format!(".{commit}.tmp"));
    let index = parent.join(format!(".{commit}.index"));
    discard(&tree)?;
    fs::create_dir(&tree).map_err(|e| format!("{}: {e}", tree.display()))?;
    let at = |args: &[&str]| {
        let mut cmd = StdCommand::new("git");
        cmd.arg("--git-dir")
            .arg(ws.base_objects())
            .arg("--work-tree")
            .arg(&tree);
        cmd.env("GIT_INDEX_FILE", &index).args(args);
        git_out(cmd, args)
    };
    at(&["read-tree", commit])?;
    at(&["checkout-index", "-a"])?;
    fs::remove_file(&index).map_err(|e| format!("{}: {e}", index.display()))?;
    seal_read_only(&tree)?;
    fs::rename(&tree, &view).map_err(|e| format!("{}: {e}", view.display()))?;
    Ok(view)
}

/// The marker whose mtime is `commit`'s view's last use.
pub fn view_used_path(ws: &Workspace, commit: &str) -> PathBuf {
    ws.dir().join("views").join(format!("{commit}.used"))
}

/// Remove a leftover tree, restoring the owner write bit first: an
/// interrupted sealed build leaves read-only directories a non-root orch
/// cannot delete.
fn discard(tree: &Path) -> Result<(), String> {
    if fs::symlink_metadata(tree).is_err() {
        return Ok(());
    }
    make_writable(tree)?;
    fs::remove_dir_all(tree).map_err(|e| format!("{}: {e}", tree.display()))
}

/// Add the owner write bit to `dir` and every directory under it.
pub(super) fn make_writable(dir: &Path) -> Result<(), String> {
    let mut perm = fs::symlink_metadata(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .permissions();
    perm.set_mode(perm.mode() | 0o200);
    fs::set_permissions(dir, perm).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            make_writable(&e.path())?;
        }
    }
    Ok(())
}

/// Drop every write bit under `dir`, children before parents; symlinks are
/// left alone.
fn seal_read_only(dir: &Path) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            seal_read_only(&entry.path())?;
        } else if kind.is_file() {
            drop_write(&entry.path())?;
        }
    }
    drop_write(dir)
}

fn drop_write(path: &Path) -> Result<(), String> {
    let mut perm = fs::metadata(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .permissions();
    perm.set_mode(perm.mode() & !0o222);
    fs::set_permissions(path, perm).map_err(|e| format!("{}: {e}", path.display()))
}

/// How a session's cache came to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seed {
    /// `target/` is a reflink copy of the base's.
    Reflinked,
    /// `target/` is empty, and why: no base build yet, or no reflink here.
    Cold(String),
}

/// Give session `sp` its `cache/target`: a reflink copy of `base/target`
/// (§5, D256), taken under the lock so a refresh never swaps it mid-copy.
/// Without a base build or a reflink filesystem it is an empty dir, never
/// a full copy.
///
/// # Errors
///
/// When the cache dir cannot be made or the lock fails.
pub fn seed_cache(ws: &Workspace, sp: &SessionPaths) -> Result<Seed, String> {
    let target = sp.cache.join("target");
    fs::create_dir_all(&sp.cache).map_err(|e| format!("{}: {e}", sp.cache.display()))?;
    let cold = |why: String| -> Result<Seed, String> {
        fs::create_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        Ok(Seed::Cold(why))
    };
    let base = ws.base_target();
    let _held = lock(ws)?;
    recover(ws)?;
    if !base.exists() {
        return cold("no base build yet".into());
    }
    let out = StdCommand::new("cp")
        .args(["-a", "--reflink=always", "--"])
        .arg(&base)
        .arg(&target)
        .output()
        .map_err(|e| format!("cp: {e}"))?;
    if out.status.success() {
        return Ok(Seed::Reflinked);
    }
    // `cp` may have made part of it before refusing.
    let _ = fs::remove_dir_all(&target);
    cold(format!(
        "reflink copy refused: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// orch's trusted build of `commit` into `base/target` (§5): run `argv` in the
/// read-only view with `CARGO_TARGET_DIR` set to a fresh dir, and swap it in
/// only when the build succeeds, so a failed build keeps the old cache. The
/// build itself runs outside the lock; only the swap takes it. Run it outside
/// any jail.
///
/// # Errors
///
/// When the view, the command or the swap fails.
pub fn refresh_target(ws: &Workspace, commit: &str, argv: &[String]) -> Result<(), String> {
    let (program, args) = argv.split_first().ok_or("no build command")?;
    let view = ensure_view(ws, commit)?;
    // Its own staging dir per call: concurrent refreshes never share output.
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let next = ws
        .dir()
        .join(format!("base/target.next.{}.{stamp}", std::process::id()));
    let built = build_into(&next, &view, program, args);
    if built.is_err() {
        let _ = fs::remove_dir_all(&next);
    }
    built?;
    let _held = lock(ws)?;
    publish(ws, &next, |a, b| fs::rename(a, b))
}

/// `base/target.old`: the previous generation while a publish is in flight.
fn backup(ws: &Workspace) -> PathBuf {
    ws.dir().join("base/target.old")
}

/// Under the lock: a backup with no live cache is the last good generation
/// of an interrupted publish. Put it back before anything reads or replaces it.
fn recover(ws: &Workspace) -> Result<(), String> {
    let (live, old) = (ws.base_target(), backup(ws));
    if live.exists() || !old.exists() {
        return Ok(());
    }
    fs::rename(&old, &live).map_err(|e| format!("{}: {e}", live.display()))
}

/// Under the lock: swap `next` in. The previous generation is deleted only
/// once the new one is live; if the second rename fails it is moved back.
fn publish(
    ws: &Workspace,
    next: &Path,
    rename: impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    recover(ws)?;
    let (live, old) = (ws.base_target(), backup(ws));
    let _ = fs::remove_dir_all(&old); // a stale backup: live exists here
    let had = live.exists();
    if had {
        rename(&live, &old).map_err(|e| format!("{}: {e}", live.display()))?;
    }
    if let Err(e) = rename(next, &live) {
        let _ = fs::remove_dir_all(next);
        if had {
            fs::rename(&old, &live)
                .map_err(|r| format!("{}: {e}; restore: {r}", live.display()))?;
        }
        return Err(format!("{}: {e}", live.display()));
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

/// Run the trusted build in `view` with `CARGO_TARGET_DIR=next`.
fn build_into(next: &Path, view: &Path, program: &str, args: &[String]) -> Result<(), String> {
    fs::create_dir_all(next).map_err(|e| format!("{}: {e}", next.display()))?;
    let mut cmd = StdCommand::new(program);
    cmd.args(args)
        .current_dir(view)
        .env("CARGO_TARGET_DIR", next);
    let out = output_within(cmd, BUILD_WAIT).map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "{program}: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// How long a trusted base build may take.
const BUILD_WAIT: Duration = Duration::from_secs(3600);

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

    fn all_read_only(dir: &Path) -> bool {
        let mode = |p: &Path| fs::symlink_metadata(p).unwrap().permissions().mode();
        fs::read_dir(dir).unwrap().all(|e| {
            let p = e.unwrap().path();
            let ok = mode(&p) & 0o222 == 0 || fs::symlink_metadata(&p).unwrap().is_symlink();
            ok && (!p.is_dir() || all_read_only(&p))
        }) && mode(dir) & 0o222 == 0
    }

    #[test]
    fn a_view_is_the_commit_s_files_with_no_write_bit_and_is_reused() {
        let root = tmp("view");
        let (r, _) = repo(&root);
        sh(
            &r,
            "mkdir d && echo x > d/x && git add d && git commit -qm two",
        );
        let head = sh(&r, "git rev-parse HEAD");
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        let view = ensure_view(&ws, &head).unwrap();
        assert_eq!(fs::read_to_string(view.join("d/x")).unwrap(), "x\n");
        assert_eq!(fs::read_to_string(view.join("f")).unwrap(), "a\n");
        assert!(all_read_only(&view));
        // The index file and the temp dir are gone, and the base index is untouched.
        assert!(!view.join(".git").exists());
        let views = ws.dir().join("views");
        assert!(!views.join(format!(".{head}.tmp")).exists());
        assert!(!views.join(format!(".{head}.index")).exists());
        assert!(!ws.base_objects().join("index").exists());
        let again = ensure_view(&ws, &head).unwrap();
        assert_eq!(again, view);
        fs::remove_dir_all(&root).unwrap_or_else(|_| {
            // Read-only dirs: restore write so the temp tree can go.
            let _ = StdCommand::new("chmod")
                .args(["-R", "u+w"])
                .arg(&root)
                .status();
            fs::remove_dir_all(&root).unwrap();
        });
    }

    #[test]
    fn an_interrupted_sealed_view_build_is_retried() {
        let root = tmp("interrupted");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        // What a crash after sealing leaves: a read-only temp tree.
        let tree = ws.dir().join("views").join(format!(".{head}.tmp"));
        fs::create_dir_all(tree.join("d")).unwrap();
        fs::write(tree.join("d/x"), "stale").unwrap();
        seal_read_only(&tree).unwrap();
        let view = ensure_view(&ws, &head).unwrap();
        assert!(view.join("f").exists());
        assert!(!view.join("d").exists());
        make_writable(&root).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_view_of_a_commit_the_base_lacks_is_refused() {
        let root = tmp("noview");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        assert!(ensure_view(&ws, &"1".repeat(40)).is_err());
        assert!(!ws.view(&"1".repeat(40)).unwrap().exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_cold_cache_is_an_empty_target_and_a_seeded_one_matches_the_base() {
        let root = tmp("seed");
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        let sp = ws.session("7", 1).unwrap();
        assert!(matches!(seed_cache(&ws, &sp), Ok(Seed::Cold(_))));
        assert_eq!(fs::read_dir(sp.cache.join("target")).unwrap().count(), 0);
        fs::create_dir_all(ws.base_target().join("debug")).unwrap();
        fs::write(ws.base_target().join("debug/dep"), "built").unwrap();
        let sp2 = ws.session("8", 1).unwrap();
        let seed = seed_cache(&ws, &sp2).unwrap();
        let copy = sp2.cache.join("target/debug/dep");
        match seed {
            // A filesystem without reflink gives a cold start, never a full copy.
            Seed::Cold(why) => {
                assert!(why.contains("reflink"), "{why}");
                assert!(!copy.exists());
            }
            Seed::Reflinked => assert_eq!(fs::read_to_string(&copy).unwrap(), "built"),
        }
        // Whatever the session writes stays in its cache.
        fs::write(sp2.cache.join("target/new"), "x").unwrap();
        assert!(!ws.base_target().join("new").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    fn sh_argv(script: &str) -> Vec<String> {
        ["sh", "-c", script].map(String::from).to_vec()
    }

    fn staging(ws: &Workspace) -> usize {
        fs::read_dir(ws.dir().join("base"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("target.next"))
            .count()
    }

    #[test]
    fn a_build_that_cannot_run_leaves_no_staging_dir() {
        let root = tmp("norun");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        let argv = vec!["/nonexistent/builder".to_owned()];
        assert!(refresh_target(&ws, &head, &argv).is_err());
        assert_eq!(staging(&ws), 0);
        fs::remove_dir_all(&root).unwrap_or_else(|_| {
            let _ = make_writable(&root);
            fs::remove_dir_all(&root).unwrap();
        });
    }

    #[test]
    fn concurrent_refreshes_each_publish_a_whole_cache() {
        let root = tmp("concurrent");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        let run = |n: u8| {
            let (ws, head) = (ws.clone(), head.clone());
            thread::spawn(move || {
                let script = format!("sleep 0.2; echo {n} > \"$CARGO_TARGET_DIR/v\"; echo {n} > \"$CARGO_TARGET_DIR/w\"");
                refresh_target(&ws, &head, &sh_argv(&script)).unwrap();
            })
        };
        let (a, b) = (run(1), run(2));
        a.join().unwrap();
        b.join().unwrap();
        let read = |n: &str| fs::read_to_string(ws.base_target().join(n)).unwrap();
        assert_eq!(read("v"), read("w"));
        assert_eq!(staging(&ws), 0);
        assert!(!ws.dir().join("base/target.old").exists());
        let _ = make_writable(&root);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_refresh_command_fetches_builds_and_refuses_another_source() {
        use crate::builder::{refresh, RefreshOptions};
        let root = tmp("cmd");
        let (r, head) = repo(&root);
        let ws_dir = root.join("lel").join("p");
        let opts = |repo: &Path, commit: &str, script: &str| RefreshOptions {
            workspace: ws_dir.clone(),
            repo: repo.to_owned(),
            commit: commit.to_owned(),
            build: sh_argv(script),
        };
        let out = refresh(&opts(&r, &head, "echo one > \"$CARGO_TARGET_DIR/v\"")).unwrap();
        assert!(out.contains(&head), "{out}");
        let ws = Workspace::at(&ws_dir).unwrap();
        assert_eq!(
            fs::read_to_string(ws.base_target().join("v")).unwrap(),
            "one\n"
        );

        // Another source is refused before any build; the cache stays.
        let other = root.join("other");
        fs::create_dir_all(&other).unwrap();
        sh(
            &other,
            "git init -q . && echo z > z && git add z && git commit -qm z",
        );
        let head2 = sh(&other, "git rev-parse HEAD");
        let err = refresh(&opts(&other, &head2, "echo two > \"$CARGO_TARGET_DIR/v\"")).unwrap_err();
        assert!(err.contains("mirrors"), "{err}");
        assert_eq!(
            fs::read_to_string(ws.base_target().join("v")).unwrap(),
            "one\n"
        );

        // A short commit is refused, a failed build keeps the cache.
        assert!(refresh(&opts(&r, "abc", "true")).is_err());
        assert!(refresh(&opts(&r, &head, "exit 3")).is_err());
        assert_eq!(
            fs::read_to_string(ws.base_target().join("v")).unwrap(),
            "one\n"
        );
        let _ = make_writable(&root);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_good_build_replaces_the_base_target_and_a_failed_one_keeps_it() {
        let root = tmp("refresh");
        let (r, head) = repo(&root);
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        ensure_commit(&ws, &r, &head).unwrap();
        refresh_target(&ws, &head, &sh_argv("echo one > \"$CARGO_TARGET_DIR/v\"")).unwrap();
        let v = || fs::read_to_string(ws.base_target().join("v")).unwrap();
        assert_eq!(v(), "one\n");
        let bad = sh_argv("echo two > \"$CARGO_TARGET_DIR/v\"; echo boom >&2; exit 3");
        assert!(refresh_target(&ws, &head, &bad)
            .unwrap_err()
            .contains("boom"));
        assert_eq!(v(), "one\n");
        assert!(!ws.dir().join("base/target.next").exists());
        refresh_target(&ws, &head, &sh_argv("echo three > \"$CARGO_TARGET_DIR/v\"")).unwrap();
        assert_eq!(v(), "three\n");
        assert!(!ws.dir().join("base/target.old").exists());
        assert!(refresh_target(&ws, &head, &[]).is_err());
        let _ = StdCommand::new("chmod")
            .args(["-R", "u+w"])
            .arg(&root)
            .status();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_failed_second_rename_restores_the_last_good_cache() {
        let root = tmp("swapfail");
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        let (live, next) = (ws.base_target(), ws.dir().join("base/target.next.t"));
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("v"), "good").unwrap();
        fs::create_dir_all(&next).unwrap();
        fs::write(next.join("v"), "new").unwrap();
        let _held = lock(&ws).unwrap();
        let n = next.clone();
        let err = publish(&ws, &next, |a, b| {
            if a == n {
                return Err(std::io::Error::other("injected"));
            }
            fs::rename(a, b)
        })
        .unwrap_err();
        assert!(err.contains("injected"));
        assert_eq!(fs::read_to_string(live.join("v")).unwrap(), "good");
        assert!(!backup(&ws).exists() && !next.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_backup_only_state_is_recovered_read_and_then_replaced() {
        let root = tmp("backuponly");
        let ws = Workspace::new(&root.join("lel"), "p").unwrap();
        let (live, old) = (ws.base_target(), backup(&ws));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("v"), "good").unwrap();
        // A reader sees the last good generation.
        let sp = ws.session("c", 1).unwrap();
        seed_cache(&ws, &sp).unwrap();
        assert_eq!(fs::read_to_string(live.join("v")).unwrap(), "good");
        assert!(!old.exists());
        // Interrupted again, then a publish: the backup is the only copy until it succeeds.
        fs::rename(&live, &old).unwrap();
        let next = ws.dir().join("base/target.next.u");
        fs::create_dir_all(&next).unwrap();
        fs::write(next.join("v"), "new").unwrap();
        let _held = lock(&ws).unwrap();
        publish(&ws, &next, |a, b| fs::rename(a, b)).unwrap();
        assert_eq!(fs::read_to_string(live.join("v")).unwrap(), "new");
        assert!(!old.exists());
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
