//! `terminal.workspace-touched-by` (card #1573, D381): what differs in a
//! block's own workspace from its `HEAD`, read as data.
//!
//! Nothing here runs `git` or anything the tree names, so an agent's block is
//! answered where `terminal.workspace-touched` is refused (D372). Every
//! directory is opened from its parent's descriptor with `O_NOFOLLOW`
//! ([`Workspace::anchor`], D344, D345) and every file with `O_NOFOLLOW` too, so
//! a link swapped in after the walk started is never followed.
//!
//! A file `HEAD` has is hashed and compared with `HEAD`'s blob, whatever its
//! size or time says: those can be set to anything, so they are never a reason
//! to skip it. The work tree's own index is read for one thing, whether a file
//! `HEAD` lacks was staged (`A`); the rest is `HEAD`, which a commit moves, as
//! `git status` is moved. Untracked files are not shown. The tree is held to
//! [`Bounds`]; past one the answer is a refusal, never a partial list.

use crate::GitBases;
use crate::listing::{NOT_A_WORK_TREE, UNSUPPORTED, Workspace};

#[cfg(target_os = "linux")]
pub(crate) fn touched_by(root: &Workspace, bases: &GitBases) -> Result<String, String> {
    linux::touched_by(root, bases, linux::Bounds::DEFAULT)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn touched_by(_: &Workspace, _: &GitBases) -> Result<String, String> {
    let _ = NOT_A_WORK_TREE;
    Err(UNSUPPORTED.into())
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::Cell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::ffi::{OsStr, OsString};
    use std::fs::{self, File, OpenOptions};
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::path::{Component, Path, PathBuf};
    use std::time::{Duration, Instant};

    use rusty_git::fs::Fs;
    use rusty_git::head::{HeadError, Limits, TreeFile, head_files};
    use rusty_git::index::{Index, IndexError};
    use rusty_git::objects::ObjectError;
    use rusty_git::pack::Budget;
    use rusty_git::sha1::{SHA1_DIGEST_LEN, Sha1};
    use rusty_libc::fd::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};

    use super::{GitBases, NOT_A_WORK_TREE, UNSUPPORTED, Workspace};
    use crate::process::escape;

    const TOO_BIG: &str = "the workspace is too large to compare";
    const NO_HEAD: &str = "the workspace's HEAD cannot be read";
    const NOT_READ: &str = "the workspace cannot be read";
    const OUTSIDE: &str = "the repository reaches outside the workspace, which is not read";

    /// The repository's files as the Git reader sees them: only what lies
    /// under the held `.git` directory, every component opened from its
    /// parent's descriptor with `O_NOFOLLOW`, regular files only and never
    /// waited on. An external alternate, a `..`, a link or a name outside the
    /// directory is refused (and remembered, so the refusal can say so).
    struct Confined<'a> {
        base: &'a Path,
        /// The operator's `--git-base` directories, held open since start: an
        /// alternate is read only below one of them, through that descriptor.
        bases: &'a GitBases,
        outside: Cell<bool>,
    }

    impl Confined<'_> {
        /// Where `path` is read from and its plain names below that: under
        /// the held `.git`, or under a `--git-base` (by its descriptor).
        /// `None` (and `outside`) for any other path or a `..`.
        fn place(&self, path: &Path) -> Option<(PathBuf, Vec<OsString>)> {
            let plain = |rel: &Path| {
                rel.components()
                    .map(|c| match c {
                        Component::Normal(n) => Some(n.to_os_string()),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
            };
            let found = path
                .strip_prefix(self.base)
                .ok()
                .map(|rel| (self.base.to_path_buf(), plain(rel)))
                .or_else(|| {
                    self.bases.held().find_map(|(dir, held)| {
                        let rel = path.strip_prefix(dir).ok()?;
                        let at = PathBuf::from(format!("/proc/self/fd/{}", held.as_raw_fd()));
                        Some((at, plain(rel)))
                    })
                });
            let placed = found.and_then(|(at, names)| names.map(|n| (at, n)));
            if placed.is_none() {
                self.outside.set(true);
            }
            placed
        }

        /// Opens `names` below `from`, each directory from its parent's
        /// descriptor; `last` is how the final one is opened. The directories
        /// are returned so their descriptors outlive the open of the next.
        fn walk(
            &self,
            from: &Path,
            names: &[OsString],
            last: i32,
        ) -> std::io::Result<(File, Vec<File>)> {
            let denied = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
            let open = |at: &Path, flags: i32| {
                OpenOptions::new()
                    .read(true)
                    .custom_flags(flags | O_NOFOLLOW)
                    .open(at)
            };
            let mut held: Vec<File> = Vec::new();
            let mut at = from.to_path_buf();
            let Some((tail, dirs)) = names.split_last() else {
                return open(&at, last).map(|f| (f, held));
            };
            for name in dirs {
                let dir = open(&at.join(name), O_DIRECTORY)?;
                at = PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()));
                held.push(dir);
            }
            let file = open(&at.join(tail), last)?;
            if last == O_NONBLOCK && !file.metadata()?.is_file() {
                return Err(denied());
            }
            Ok((file, held))
        }
    }

    impl Fs for Confined<'_> {
        fn open(&self, path: &Path) -> std::io::Result<File> {
            let (from, names) = self
                .place(path)
                .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::PermissionDenied))?;
            self.walk(&from, &names, O_NONBLOCK).map(|(f, _)| f)
        }

        fn list(&self, dir: &Path, max: usize) -> std::io::Result<Vec<PathBuf>> {
            let (from, names) = self
                .place(dir)
                .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::PermissionDenied))?;
            let (d, _held) = self.walk(&from, &names, O_DIRECTORY)?;
            let at = format!("/proc/self/fd/{}", d.as_raw_fd());
            fs::read_dir(at)?
                .take(max.saturating_add(1))
                .map(|e| e.map(|e| dir.join(e.file_name())))
                .collect()
        }
    }

    /// What one call may spend. Past any of them the call is refused.
    #[derive(Clone, Copy)]
    pub(super) struct Bounds {
        /// Wall time for the whole call.
        pub deadline: Duration,
        /// Entries read from `HEAD`'s tree and from the work tree, each.
        pub entries: usize,
        /// Bytes of file content hashed in all.
        pub hashed: u64,
        /// Bytes of reply.
        pub reply: usize,
        /// Bytes one `HEAD` object may inflate to.
        pub object: usize,
    }

    impl Bounds {
        /// Under the listing deadline (5 s), so a slot is never held after the
        /// client gave up; the reply cap is `terminal.workspace-touched`'s.
        pub(super) const DEFAULT: Bounds = Bounds {
            deadline: Duration::from_secs(4),
            entries: 200_000,
            hashed: 128 * 1024 * 1024,
            reply: 256 * 1024,
            object: 16 * 1024 * 1024,
        };
    }

    /// One call's running totals.
    struct Spent {
        started: Instant,
        entries: usize,
        hashed: u64,
        bounds: Bounds,
    }

    impl Spent {
        fn check_time(&self) -> Result<(), String> {
            if self.started.elapsed() > self.bounds.deadline {
                return Err(TOO_BIG.into());
            }
            Ok(())
        }

        fn entry(&mut self) -> Result<(), String> {
            self.entries += 1;
            if self.entries > self.bounds.entries {
                return Err(TOO_BIG.into());
            }
            if self.entries.is_multiple_of(256) {
                self.check_time()?;
            }
            Ok(())
        }
    }

    pub(super) fn touched_by(
        root: &Workspace,
        bases: &GitBases,
        bounds: Bounds,
    ) -> Result<String, String> {
        let mut spent = Spent {
            started: Instant::now(),
            entries: 0,
            hashed: 0,
            bounds,
        };
        let unsupported = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::Unsupported => UNSUPPORTED.to_owned(),
            _ => NOT_A_WORK_TREE.to_owned(),
        };
        // `.git` opened from the workspace's descriptor without following a
        // link: a link there, or none, is not the work tree's own.
        let (git_dir, _git) = root.anchor(&[OsStr::new(".git")]).map_err(unsupported)?;
        let limits = Limits {
            max_entries: bounds.entries,
            max_object: bounds.object,
        };
        // One budget and one deadline for every read of the repository's own
        // files: HEAD, refs, objects, packs and the index.
        let confined = Confined {
            base: &git_dir,
            bases,
            outside: Cell::new(false),
        };
        let object = bounds.object as u64;
        let mut budget = Budget::shared(
            &confined,
            object.saturating_mul(4),
            object.saturating_mul(8),
            spent.started + bounds.deadline,
        );
        let refused = |limit: bool| {
            if confined.outside.get() {
                OUTSIDE.to_owned()
            } else if limit {
                TOO_BIG.to_owned()
            } else {
                NO_HEAD.to_owned()
            }
        };
        let head = head_files(&git_dir, limits, &mut budget).map_err(|e| {
            let limit = matches!(
                e,
                HeadError::TooMany | HeadError::Object(ObjectError::LimitExceeded(_))
            );
            refused(limit)
        })?;
        spent.check_time()?;
        let index = Index::read_in(&git_dir, &mut budget)
            .map_err(|e| refused(matches!(e, IndexError::TooLarge)))?;

        let mut changes: BTreeMap<String, char> = BTreeMap::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut unread = 0_usize;
        let mut pending: Vec<Vec<OsString>> = vec![Vec::new()];
        while let Some(names) = pending.pop() {
            let refs: Vec<&OsStr> = names.iter().map(OsString::as_os_str).collect();
            let (dir, _hold) = root.anchor(&refs).map_err(|_| NOT_READ.to_owned())?;
            let read = fs::read_dir(&dir).map_err(|_| NOT_READ.to_owned())?;
            for item in read {
                spent.entry()?;
                let Ok(item) = item else {
                    unread += 1;
                    continue;
                };
                let name = item.file_name();
                // The work tree's own `.git`, at the top only.
                if names.is_empty() && name == ".git" {
                    continue;
                }
                let Ok(kind) = item.file_type() else {
                    unread += 1;
                    continue;
                };
                if kind.is_dir() {
                    // A path `HEAD` holds as a file that is now a directory
                    // is changed, not gone; what is under it is still walked.
                    if let Some(rel) = rel_path(&names, &name).filter(|r| head.contains_key(r)) {
                        seen.insert(rel.clone());
                        changes.insert(rel, 'M');
                    }
                    let mut below = names.clone();
                    below.push(name);
                    pending.push(below);
                    continue;
                }
                let Some(rel) = rel_path(&names, &name) else {
                    unread += 1;
                    continue;
                };
                let theirs = head.get(&rel);
                let here = if kind.is_symlink() {
                    Here::Link(fs::read_link(item.path()).ok())
                } else if kind.is_file() {
                    Here::File
                } else {
                    Here::Other
                };
                match theirs {
                    None => {
                        // Not in `HEAD`: shown only if it was staged.
                        if index.get(&rel).is_some() {
                            changes.insert(rel, 'A');
                        }
                    }
                    Some(want) => {
                        seen.insert(rel.clone());
                        if differs(&item.path(), here, want, &mut spent)? {
                            changes.insert(rel, 'M');
                        }
                    }
                }
            }
        }
        for path in head.keys().filter(|p| !seen.contains(*p)) {
            changes.insert(path.clone(), 'D');
        }
        render(&changes, unread, bounds.reply)
    }

    /// What is at a path of `HEAD`, as the walk found it.
    enum Here {
        /// A regular file, to be hashed.
        File,
        /// A link and where it points (`None` if that could not be read).
        Link(Option<std::path::PathBuf>),
        /// A device, pipe or socket: never opened.
        Other,
    }

    /// `parent/name` as text; `None` for a name that is not UTF-8.
    fn rel_path(parent: &[OsString], name: &OsStr) -> Option<String> {
        let mut out = String::new();
        for part in parent.iter().map(OsString::as_os_str).chain([name]) {
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(part.to_str()?);
        }
        Some(out)
    }

    /// Whether the thing at `path` is not the blob `want` names.
    fn differs(
        path: &Path,
        here: Here,
        want: &TreeFile,
        spent: &mut Spent,
    ) -> Result<bool, String> {
        match (here, want.link) {
            (Here::Link(Some(target)), true) => {
                Ok(blob_hash(target.as_os_str().as_bytes()) != want.hash)
            }
            // A link that cannot be read, or a kind that changed: different.
            (Here::Link(None), _) | (Here::Link(_), false) | (Here::Other, _) => Ok(true),
            (Here::File, true) => Ok(true),
            (Here::File, false) => file_differs(path, want, spent),
        }
    }

    fn blob_hash(content: &[u8]) -> [u8; SHA1_DIGEST_LEN] {
        let mut sha = Sha1::new();
        sha.update(format!("blob {}\0", content.len()).as_bytes());
        sha.update(content);
        sha.finish()
    }

    /// Hashes the file as git hashes a blob and compares it with `want`. The
    /// open does not follow a link nor wait on a pipe, and what it opened must
    /// still be a regular file. A file that is not the size it was read as
    /// changed under the read, so it differs.
    fn file_differs(path: &Path, want: &TreeFile, spent: &mut Spent) -> Result<bool, String> {
        let Ok(mut file) = OpenOptions::new()
            .read(true)
            .custom_flags(O_NOFOLLOW | O_NONBLOCK)
            .open(path)
        else {
            return Ok(true);
        };
        let Ok(meta) = file.metadata() else {
            return Ok(true);
        };
        if !meta.is_file() {
            return Ok(true);
        }
        let len = meta.size();
        spent.hashed = spent.hashed.saturating_add(len);
        if spent.hashed > spent.bounds.hashed {
            return Err(TOO_BIG.into());
        }
        spent.check_time()?;
        let mut sha = Sha1::new();
        sha.update(format!("blob {len}\0").as_bytes());
        let (mut left, mut buf) = (len, [0u8; 64 * 1024]);
        while left > 0 {
            let want_now = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
            match File::read(&mut file, &mut buf[..want_now]) {
                Ok(0) | Err(_) => return Ok(true),
                Ok(n) => {
                    sha.update(&buf[..n]);
                    left -= n as u64;
                }
            }
        }
        // More than it said: it grew while read.
        if matches!(file.read(&mut buf[..1]), Ok(n) if n > 0) {
            return Ok(true);
        }
        Ok(sha.finish() != want.hash)
    }

    /// The reply: `.`, then `.Y<TAB>PATH` in path order.
    fn render(
        changes: &BTreeMap<String, char>,
        unread: usize,
        cap: usize,
    ) -> Result<String, String> {
        let mut out = String::from(".");
        for (path, y) in changes {
            out.push_str(&format!("\n.{y}\t{}", escape(path)));
            if out.len() > cap {
                return Err("too many changes to list".into());
            }
        }
        if unread > 0 {
            out.push_str(&format!("\n!\t{unread}"));
        }
        Ok(out)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use rusty_git::repository::Repository;

        fn scratch(name: &str) -> std::path::PathBuf {
            let dir =
                std::env::temp_dir().join(format!("rusty-mux-attr-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// A work tree with `a.txt` and `sub/b.txt` committed.
        fn committed(name: &str) -> (std::path::PathBuf, Repository) {
            let dir = scratch(name);
            let repo = Repository::init(&dir).unwrap();
            fs::create_dir_all(dir.join("sub")).unwrap();
            fs::write(dir.join("a.txt"), "aaaa").unwrap();
            fs::write(dir.join("sub/b.txt"), "bbbb").unwrap();
            repo.add(&["a.txt".into(), "sub/b.txt".into()]).unwrap();
            repo.create_commit("c", "t <t@example.com>").unwrap();
            (dir, repo)
        }

        fn run(dir: &Path) -> Result<String, String> {
            run_with(dir, &GitBases::default())
        }

        fn bases(dir: &Path) -> GitBases {
            GitBases::open(&[dir.to_path_buf()]).unwrap()
        }

        fn run_with(dir: &Path, bases: &GitBases) -> Result<String, String> {
            touched_by(&Workspace::open(dir), bases, Bounds::DEFAULT)
        }

        /// A work tree whose objects live in `<container>/objects`, reached
        /// by an alternates link naming `link(container)`. The container is a
        /// directory of its own, so a test may swap it.
        fn borrowing(name: &str, link: impl Fn(&Path) -> String) -> (PathBuf, PathBuf) {
            let (dir, _) = committed(name);
            let container = scratch(&format!("{name}-base")).canonicalize().unwrap();
            fs::rename(dir.join(".git/objects"), container.join("objects")).unwrap();
            fs::create_dir_all(dir.join(".git/objects/info")).unwrap();
            fs::write(
                dir.join(".git/objects/info/alternates"),
                format!("{}\n", link(&container)),
            )
            .unwrap();
            (dir, container)
        }

        fn absolute(container: &Path) -> String {
            container.join("objects").display().to_string()
        }

        #[test]
        fn a_clean_tree_lists_nothing() {
            let (dir, _) = committed("clean");
            assert_eq!(run(&dir).unwrap(), ".");
            let _ = fs::remove_dir_all(dir);
        }

        #[test]
        fn modified_deleted_and_staged_files_are_told_apart() {
            let (dir, repo) = committed("kinds");
            fs::write(dir.join("a.txt"), "changed").unwrap();
            fs::remove_file(dir.join("sub/b.txt")).unwrap();
            fs::write(dir.join("new.txt"), "n").unwrap();
            repo.add(&["new.txt".into()]).unwrap();
            fs::write(dir.join("untracked.txt"), "u").unwrap();
            assert_eq!(
                run(&dir).unwrap(),
                ".\n.M\ta.txt\n.A\tnew.txt\n.D\tsub/b.txt"
            );
            let _ = fs::remove_dir_all(dir);
        }

        #[test]
        fn an_edit_of_the_same_size_and_time_is_still_seen() {
            let (dir, _) = committed("sametime");
            let file = dir.join("a.txt");
            let mtime = fs::metadata(&file).unwrap().modified().unwrap();
            fs::write(&file, "zzzz").unwrap();
            File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
            assert_eq!(run(&dir).unwrap(), ".\n.M\ta.txt");
            let _ = fs::remove_dir_all(dir);
        }

        #[test]
        fn a_commit_hides_what_it_holds() {
            let (dir, repo) = committed("recommit");
            fs::write(dir.join("a.txt"), "changed").unwrap();
            repo.add(&["a.txt".into()]).unwrap();
            repo.create_commit("d", "t <t@example.com>").unwrap();
            assert_eq!(run(&dir).unwrap(), ".");
            let _ = fs::remove_dir_all(dir);
        }

        #[test]
        fn a_link_is_never_followed() {
            let (dir, _) = committed("links");
            // `sub` becomes a link to a directory holding the same file.
            let out = scratch("links-out");
            fs::write(out.join("b.txt"), "bbbb").unwrap();
            fs::remove_dir_all(dir.join("sub")).unwrap();
            std::os::unix::fs::symlink(&out, dir.join("sub")).unwrap();
            // And `a.txt` becomes a link to a file with its content.
            fs::remove_file(dir.join("a.txt")).unwrap();
            std::os::unix::fs::symlink(out.join("b.txt"), dir.join("a.txt")).unwrap();
            assert_eq!(run(&dir).unwrap(), ".\n.M\ta.txt\n.D\tsub/b.txt");
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_dir_all(out);
        }

        #[test]
        fn a_tree_without_its_own_git_dir_is_refused() {
            let dir = scratch("nogit");
            assert_eq!(run(&dir), Err(NOT_A_WORK_TREE.to_owned()));
            let (dir2, _) = committed("gitlink");
            let real = dir2.join("real-git");
            fs::rename(dir2.join(".git"), &real).unwrap();
            std::os::unix::fs::symlink(&real, dir2.join(".git")).unwrap();
            assert_eq!(run(&dir2), Err(NOT_A_WORK_TREE.to_owned()));
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_dir_all(dir2);
        }

        #[test]
        fn an_alternate_outside_the_workspace_is_refused() {
            let (dir, _) = committed("alt");
            let out = scratch("alt-out");
            fs::remove_dir_all(&out).unwrap();
            fs::rename(dir.join(".git/objects"), &out).unwrap();
            fs::create_dir_all(dir.join(".git/objects/info")).unwrap();
            fs::write(
                dir.join(".git/objects/info/alternates"),
                format!("{}\n", out.display()),
            )
            .unwrap();
            assert_eq!(run(&dir), Err(OUTSIDE.to_owned()));
            // A relative one that climbs out is no different.
            fs::write(
                dir.join(".git/objects/info/alternates"),
                format!(
                    "../../../{}/objects\n",
                    out.file_name().unwrap().to_str().unwrap()
                ),
            )
            .unwrap();
            assert_eq!(run(&dir), Err(OUTSIDE.to_owned()));
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_dir_all(out);
        }

        #[test]
        fn a_tracked_file_that_became_a_directory_is_modified_not_deleted() {
            let (dir, _) = committed("kindchange");
            fs::remove_file(dir.join("a.txt")).unwrap();
            fs::create_dir(dir.join("a.txt")).unwrap();
            fs::write(dir.join("a.txt/inner"), "x").unwrap();
            assert_eq!(run(&dir).unwrap(), ".\n.M\ta.txt");
            let _ = fs::remove_dir_all(dir);
        }

        #[test]
        fn an_alternate_under_a_named_base_is_read() {
            let (dir, base) = borrowing("base-ok", absolute);
            assert_eq!(run_with(&dir, &bases(&base)), Ok(".".to_owned()));
            // A change is still told, the objects only come from the base.
            fs::write(dir.join("a.txt"), "changed").unwrap();
            assert_eq!(run_with(&dir, &bases(&base)), Ok(".\n.M\ta.txt".to_owned()));
            // Another base, or none, does not reach it.
            let other = scratch("base-other").canonicalize().unwrap();
            assert_eq!(run_with(&dir, &bases(&other)), Err(OUTSIDE.to_owned()));
            assert_eq!(run(&dir), Err(OUTSIDE.to_owned()));
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_dir_all(base);
            let _ = fs::remove_dir_all(other);
        }

        #[test]
        fn a_base_is_read_through_the_directory_held_since_start() {
            let (dir, base) = borrowing("base-held", absolute);
            let held = bases(&base);
            // The base's name now points at an empty directory.
            let moved = base.with_file_name(format!(
                "{}-moved",
                base.file_name().unwrap().to_str().unwrap()
            ));
            fs::rename(&base, &moved).unwrap();
            fs::create_dir_all(&base).unwrap();
            assert_eq!(run_with(&dir, &held), Ok(".".to_owned()));
            // A base opened after the swap is the new, empty one.
            assert_eq!(run_with(&dir, &bases(&base)), Err(NO_HEAD.to_owned()));
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_dir_all(base);
            let _ = fs::remove_dir_all(moved);
        }

        #[test]
        fn a_relative_alternate_is_refused_even_under_a_base() {
            let (dir, base) = borrowing("base-rel", |b| {
                format!(
                    "../../../{}/objects",
                    b.file_name().unwrap().to_str().unwrap()
                )
            });
            assert_eq!(run_with(&dir, &bases(&base)), Err(OUTSIDE.to_owned()));
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_dir_all(base);
        }

        #[test]
        fn a_link_inside_a_base_is_not_followed() {
            let (dir, base) = borrowing("base-link", absolute);
            // The base's objects directory becomes a link to where they went.
            let moved = scratch("base-link-moved").canonicalize().unwrap();
            fs::remove_dir_all(&moved).unwrap();
            fs::rename(base.join("objects"), &moved).unwrap();
            std::os::unix::fs::symlink(&moved, base.join("objects")).unwrap();
            assert_eq!(run_with(&dir, &bases(&base)), Err(NO_HEAD.to_owned()));
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_dir_all(base);
            let _ = fs::remove_dir_all(moved);
        }

        #[test]
        fn a_linked_repository_file_is_not_followed() {
            let (dir, _) = committed("gitlinks");
            let out = scratch("gitlinks-out");
            fs::remove_dir_all(&out).unwrap();
            fs::rename(dir.join(".git/objects"), &out).unwrap();
            std::os::unix::fs::symlink(&out, dir.join(".git/objects")).unwrap();
            assert_eq!(run(&dir), Err(NO_HEAD.to_owned()));
            let _ = fs::remove_dir_all(dir);
            let _ = fs::remove_dir_all(out);
        }

        #[test]
        fn a_pipe_where_head_should_be_does_not_block() {
            let (dir, _) = committed("fifo");
            let head = dir.join(".git/HEAD");
            fs::remove_file(&head).unwrap();
            let made = std::process::Command::new("mkfifo").arg(&head).status();
            if !matches!(made, Ok(s) if s.success()) {
                return;
            }
            assert_eq!(run(&dir), Err(NO_HEAD.to_owned()));
            let _ = fs::remove_dir_all(dir);
        }

        /// Runs real `git` in `dir`; the builder layout is whatever it writes.
        fn git(dir: &Path, args: &[&str]) {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
                .args(args)
                .status()
                .expect("git must be installed for the builder-layout check");
            assert!(ok.success(), "git {args:?} failed in {}", dir.display());
        }

        fn git_out(dir: &Path, args: &[&str]) -> String {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .expect("git must be installed for the builder-layout check");
            assert!(out.status.success(), "git {args:?} failed");
            String::from_utf8_lossy(&out.stdout).into_owned()
        }

        /// A source repository as an operator keeps it: two commits by real
        /// `git`, then fully repacked, so `HEAD`'s commit, trees and blobs
        /// sit in a pack (with deltas) and the refs in `packed-refs`.
        fn packed_source(name: &str, bare: bool) -> PathBuf {
            let work = scratch(name).canonicalize().unwrap();
            git(&work, &["init", "--quiet", "--initial-branch=main"]);
            fs::create_dir_all(work.join("sub/deep")).unwrap();
            let long: String = (0..200).map(|i| format!("line {i} of a.txt\n")).collect();
            fs::write(work.join("a.txt"), &long).unwrap();
            fs::write(work.join("sub/b.txt"), "bbbb").unwrap();
            fs::write(work.join("sub/deep/c.txt"), "cccc").unwrap();
            git(&work, &["add", "-A"]);
            git(&work, &["commit", "--quiet", "-m", "one"]);
            // A shorter `a.txt` and a new tree under `sub`: git keeps the
            // larger, older version whole and stores this one as a delta.
            fs::write(work.join("a.txt"), &long[..long.len() / 2]).unwrap();
            fs::write(work.join("sub/deep/c.txt"), "cccc2").unwrap();
            git(&work, &["commit", "--quiet", "-am", "two"]);
            git(
                &work,
                &[
                    "repack",
                    "-a",
                    "-d",
                    "-f",
                    "--quiet",
                    "--depth=50",
                    "--window=250",
                ],
            );
            git(&work, &["pack-refs", "--all"]);
            git(&work, &["prune-packed"]);
            if !bare {
                return work;
            }
            let bare_dir = scratch(&format!("{name}-bare")).canonicalize().unwrap();
            fs::remove_dir_all(&bare_dir).unwrap();
            git(
                &work,
                &[
                    "clone",
                    "--quiet",
                    "--bare",
                    "--",
                    ".",
                    bare_dir.to_str().unwrap(),
                ],
            );
            git(
                &bare_dir,
                &[
                    "repack",
                    "-a",
                    "-d",
                    "-f",
                    "--quiet",
                    "--depth=50",
                    "--window=250",
                ],
            );
            let _ = fs::remove_dir_all(&work);
            bare_dir
        }

        /// The builder worktree exactly as `rusty_bbp_host`'s `prepare_cwd`
        /// makes a confined author's: `clone --shared --no-checkout`, a
        /// detached checkout of `HEAD`, no `origin`. Its objects are all in
        /// the source's store, reached through an absolute alternate.
        fn builder_worktree(name: &str, source: &Path) -> PathBuf {
            let root = scratch(name).canonicalize().unwrap();
            let target = root.join("workspace");
            let source = source.to_str().unwrap();
            let target_s = target.to_str().unwrap();
            git(
                &root,
                &[
                    "clone",
                    "--quiet",
                    "--shared",
                    "--no-checkout",
                    "--",
                    source,
                    target_s,
                ],
            );
            git(&target, &["checkout", "--quiet", "--detach", "HEAD"]);
            git(&target, &["remote", "remove", "origin"]);
            target
        }

        /// Q111's gate (owner's note on #1988, D389): a positive check on the
        /// supported builder layout before explorer badges are enabled.
        fn builder_layout_is_attributed(bare: bool) {
            let tag = if bare { "bl-bare" } else { "bl-work" };
            let source = packed_source(&format!("{tag}-src"), bare);
            let git_dir = if bare {
                source.clone()
            } else {
                source.join(".git")
            };
            // The fixture is what it claims: packed, with deltas, no loose
            // objects, and the worktree borrows every object.
            let verify = fs::read_dir(git_dir.join("objects/pack"))
                .unwrap()
                .filter_map(Result::ok)
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|x| x == "idx"))
                .expect("source is packed");
            let chains = git_out(&git_dir, &["verify-pack", "-v", verify.to_str().unwrap()]);
            assert!(chains.contains("chain length = 1"), "pack has deltas");
            let work = builder_worktree(&format!("{tag}-ws"), &source);
            let alternates = fs::read_to_string(work.join(".git/objects/info/alternates")).unwrap();
            assert_eq!(alternates.trim(), git_dir.join("objects").to_str().unwrap());
            let loose = fs::read_dir(work.join(".git/objects"))
                .unwrap()
                .filter_map(Result::ok)
                .filter(|e| e.file_name().len() == 2)
                .count();
            assert_eq!(loose, 0, "the worktree has no objects of its own");
            let base = bases(&source);

            // Without a base it is refused (D388); with one, clean is clean.
            assert_eq!(run(&work), Err(OUTSIDE.to_owned()));
            assert_eq!(run_with(&work, &base), Ok(".".to_owned()));

            // An agent's edits, as `git status` would class them.
            fs::write(work.join("a.txt"), "rewritten").unwrap();
            fs::remove_file(work.join("sub/b.txt")).unwrap();
            fs::write(work.join("sub/deep/c.txt"), "cccc3").unwrap();
            fs::write(work.join("new.txt"), "n").unwrap();
            git(&work, &["add", "new.txt"]);
            fs::write(work.join("untracked.txt"), "u").unwrap();
            let want = ".\n.M\ta.txt\n.A\tnew.txt\n.D\tsub/b.txt\n.M\tsub/deep/c.txt";
            assert_eq!(run_with(&work, &base), Ok(want.to_owned()));
            let status = git_out(&work, &["status", "--porcelain=v1", "--untracked-files=no"]);
            let mut theirs: Vec<String> = status
                .lines()
                .map(|l| format!("{}\t{}", l[..2].trim(), &l[3..]))
                .collect();
            theirs.sort_by(|a, b| a.split('\t').nth(1).cmp(&b.split('\t').nth(1)));
            assert_eq!(
                theirs,
                [
                    "M\ta.txt",
                    "A\tnew.txt",
                    "D\tsub/b.txt",
                    "M\tsub/deep/c.txt"
                ]
            );

            // A commit in the worktree: new loose objects of its own on top
            // of the borrowed pack, and `HEAD` moves, so the change is hidden.
            git(&work, &["add", "-A", "a.txt", "sub", "new.txt"]);
            git(&work, &["commit", "--quiet", "-m", "agent"]);
            assert_eq!(run_with(&work, &base), Ok(".".to_owned()));
            fs::write(work.join("sub/deep/c.txt"), "cccc4").unwrap();
            assert_eq!(
                run_with(&work, &base),
                Ok(".\n.M\tsub/deep/c.txt".to_owned())
            );

            let _ = fs::remove_dir_all(work.parent().unwrap());
            let _ = fs::remove_dir_all(source);
        }

        #[test]
        fn a_builder_worktree_of_a_packed_repository_is_attributed() {
            builder_layout_is_attributed(false);
        }

        #[test]
        /// The planned LEL layout (726-sandbox-design.md §7): a bare base.
        fn a_builder_worktree_of_a_bare_repository_is_attributed() {
            builder_layout_is_attributed(true);
        }

        #[test]
        fn past_a_bound_the_answer_is_a_refusal_not_a_partial_list() {
            let (dir, _) = committed("bounds");
            fs::write(dir.join("a.txt"), "changed").unwrap();
            fs::write(dir.join("sub/b.txt"), "changed").unwrap();
            let tight = |f: fn(&mut Bounds)| {
                let mut b = Bounds::DEFAULT;
                f(&mut b);
                touched_by(&Workspace::open(&dir), &GitBases::default(), b)
            };
            assert_eq!(tight(|b| b.entries = 1), Err(TOO_BIG.to_owned()));
            assert_eq!(tight(|b| b.hashed = 3), Err(TOO_BIG.to_owned()));
            assert_eq!(
                tight(|b| b.deadline = Duration::ZERO),
                Err(TOO_BIG.to_owned())
            );
            assert_eq!(
                tight(|b| b.reply = 5),
                Err("too many changes to list".to_owned())
            );
            let _ = fs::remove_dir_all(dir);
        }
    }
}
