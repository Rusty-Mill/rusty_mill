//! `HEAD`'s tree as plain data, for a caller that must not trust the
//! repository it reads (an agent's worktree).
//!
//! Nothing here runs git or anything the repository names. `HEAD` and the ref
//! it points to are read as small capped files, the commit and trees through
//! [`objects::read_object_in`], and every read goes through the caller's
//! [`Budget`]: its file system (a confining one for an untrusted repository),
//! one total of bytes, files and time for the whole walk, and the walk is also
//! cut off at [`Limits`]. Past a limit the answer is [`HeadError::TooMany`],
//! never a partial tree.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use crate::objects::{self, ObjectError, ObjectKind};
use crate::pack::Budget;
use crate::sha1::{hex, SHA1_DIGEST_LEN};

/// Largest `HEAD` file read.
const HEAD_MAX: u64 = 4096;
/// Largest loose ref file read (a hex id and a newline).
const REF_MAX: u64 = 256;
/// Largest `packed-refs` read.
const PACKED_MAX: u64 = 4 * 1024 * 1024;
/// Deepest directory nesting followed.
const MAX_DEPTH: u32 = 64;

/// One non-directory entry of `HEAD`'s tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeFile {
    /// A symbolic link: its blob is the link's target text.
    pub link: bool,
    /// The blob's object id.
    pub hash: [u8; SHA1_DIGEST_LEN],
}

/// What a walk of `HEAD`'s tree may cost.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Most entries (files, links and directories) read in all.
    pub max_entries: usize,
    /// Most bytes one commit or tree object may inflate to.
    pub max_object: usize,
}

/// Why `HEAD`'s tree could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadError {
    /// `HEAD`, its ref or `packed-refs` is missing, not text, or not a form
    /// this reader follows (a ref name that leaves `refs/`, a chain of refs).
    Unreadable,
    /// The walk went past [`Limits`] or [`MAX_DEPTH`].
    TooMany,
    /// An object could not be read.
    Object(ObjectError),
}

impl fmt::Display for HeadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HeadError::Unreadable => f.write_str("HEAD cannot be read"),
            HeadError::TooMany => f.write_str("HEAD's tree is over the read limits"),
            HeadError::Object(e) => write!(f, "HEAD's tree: {e}"),
        }
    }
}

impl std::error::Error for HeadError {}

impl From<ObjectError> for HeadError {
    fn from(e: ObjectError) -> Self {
        HeadError::Object(e)
    }
}

/// The text of the file at `path`, if it is at most `cap` bytes. `None` when
/// it is absent; longer is [`HeadError::Unreadable`], read no further.
fn read_small(path: &Path, cap: u64, budget: &mut Budget<'_>) -> Result<Option<String>, HeadError> {
    let buf = match crate::pack::read_capped(path, cap, budget) {
        Ok(Some(buf)) => buf,
        Ok(None) => return Ok(None),
        Err(crate::pack::Fail::Limit) => return Err(HeadError::TooMany),
        Err(_) => return Err(HeadError::Unreadable),
    };
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| HeadError::Unreadable)
}

fn is_hex_id(s: &str) -> bool {
    s.len() == 2 * SHA1_DIGEST_LEN && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A ref name that stays under `refs/`: plain components, none empty, `.` or `..`.
fn is_plain_ref(name: &str) -> bool {
    name.starts_with("refs/")
        && !name.bytes().any(|b| b.is_ascii_control() || b == b'\\')
        && name
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..")
}

/// The commit `HEAD` names: `None` for a branch with no commit yet.
fn head_commit(git_dir: &Path, budget: &mut Budget<'_>) -> Result<Option<String>, HeadError> {
    let head = read_small(&git_dir.join("HEAD"), HEAD_MAX, budget)?.ok_or(HeadError::Unreadable)?;
    let head = head.trim();
    let Some(name) = head.strip_prefix("ref:").map(str::trim) else {
        return is_hex_id(head)
            .then(|| head.to_ascii_lowercase())
            .map(Some)
            .ok_or(HeadError::Unreadable);
    };
    if !is_plain_ref(name) {
        return Err(HeadError::Unreadable);
    }
    if let Some(id) = read_small(&git_dir.join(name), REF_MAX, budget)? {
        let id = id.trim();
        return is_hex_id(id)
            .then(|| id.to_ascii_lowercase())
            .map(Some)
            .ok_or(HeadError::Unreadable);
    }
    // Not a loose ref: a packed one, or a branch with no commit yet.
    let Some(packed) = read_small(&git_dir.join("packed-refs"), PACKED_MAX, budget)? else {
        return Ok(None);
    };
    Ok(packed
        .lines()
        .filter_map(|l| l.split_once(' '))
        .find(|(id, r)| *r == name && is_hex_id(id))
        .map(|(id, _)| id.to_ascii_lowercase()))
}

/// Every file and link of `HEAD`'s tree under `git_dir`, by path (`/`
/// separated, relative to the work tree). A branch with no commit has none.
/// Submodule entries are left out.
pub fn head_files(
    git_dir: &Path,
    limits: Limits,
    budget: &mut Budget<'_>,
) -> Result<BTreeMap<String, TreeFile>, HeadError> {
    let out = BTreeMap::new();
    let Some(commit) = head_commit(git_dir, budget)? else {
        return Ok(out);
    };
    let (kind, content) = objects::read_object_in(git_dir, &commit, limits.max_object, budget)?;
    if kind != ObjectKind::Commit {
        return Err(HeadError::Unreadable);
    }
    let commit = objects::decode_commit(&content)?;
    let mut w = Walk {
        git_dir,
        limits,
        budget,
        seen: 0,
        out,
    };
    w.walk(&commit.tree, "", 0)?;
    Ok(w.out)
}

/// One walk of `HEAD`'s tree: where it reads, what it may spend, what it found.
struct Walk<'a, 'b> {
    git_dir: &'a Path,
    limits: Limits,
    budget: &'a mut Budget<'b>,
    seen: usize,
    out: BTreeMap<String, TreeFile>,
}

impl Walk<'_, '_> {
    fn walk(&mut self, tree: &str, prefix: &str, depth: u32) -> Result<(), HeadError> {
        if depth > MAX_DEPTH {
            return Err(HeadError::TooMany);
        }
        let (kind, content) =
            objects::read_object_in(self.git_dir, tree, self.limits.max_object, self.budget)?;
        if kind != ObjectKind::Tree {
            return Err(HeadError::Unreadable);
        }
        for entry in objects::decode_tree(&content)? {
            self.seen += 1;
            if self.seen > self.limits.max_entries {
                return Err(HeadError::TooMany);
            }
            let path = if prefix.is_empty() {
                entry.name.clone()
            } else {
                format!("{prefix}/{}", entry.name)
            };
            match entry.mode.as_str() {
                "40000" => self.walk(&hex(&entry.hash), &path, depth + 1)?,
                // A submodule is another repository's commit.
                "160000" => {}
                mode => {
                    let link = mode == "120000";
                    self.out.insert(
                        path,
                        TreeFile {
                            link,
                            hash: entry.hash,
                        },
                    );
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::Repository;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rusty_git_head_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const LIMITS: Limits = Limits {
        max_entries: 100,
        max_object: 1 << 20,
    };

    fn committed(name: &str) -> (std::path::PathBuf, Repository) {
        let dir = scratch(name);
        let repo = Repository::init(&dir).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "b").unwrap();
        repo.add(&["a.txt".into(), "sub/b.txt".into()]).unwrap();
        repo.create_commit("c", "t <t@example.com>").unwrap();
        (dir, repo)
    }

    #[test]
    fn one_expired_budget_stops_the_whole_walk() {
        let (dir, _) = committed("expired");
        let past = std::time::Instant::now();
        let mut budget = Budget::shared(&crate::fs::Std, 1 << 20, 1 << 20, past);
        let r = head_files(&dir.join(".git"), LIMITS, &mut budget);
        assert!(matches!(r, Err(HeadError::TooMany)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn head_files_lists_the_tree_by_path() {
        let (dir, repo) = committed("list");
        let files = head_files(&repo.git_dir, LIMITS, &mut Budget::new(1 << 20)).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["a.txt", "sub/b.txt"]);
        let a = objects::hash(ObjectKind::Blob, b"a");
        assert_eq!(
            files["a.txt"],
            TreeFile {
                link: false,
                hash: a
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_branch_with_no_commit_has_no_files() {
        let dir = scratch("unborn");
        let repo = Repository::init(&dir).unwrap();
        assert!(head_files(&repo.git_dir, LIMITS, &mut Budget::new(1 << 20))
            .unwrap()
            .is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn past_the_entry_limit_is_a_refusal_not_a_partial_tree() {
        let (dir, repo) = committed("limit");
        let few = Limits {
            max_entries: 2,
            ..LIMITS
        };
        assert_eq!(
            head_files(&repo.git_dir, few, &mut Budget::new(1 << 20)),
            Err(HeadError::TooMany)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_packed_ref_and_a_detached_head_are_followed() {
        let (dir, repo) = committed("packed");
        let id = repo.head_commit().unwrap();
        let git = &repo.git_dir;
        std::fs::remove_file(git.join("refs/heads/main")).unwrap();
        std::fs::write(
            git.join("packed-refs"),
            format!("# pack-refs\n{id} refs/heads/main\n"),
        )
        .unwrap();
        assert_eq!(
            head_files(git, LIMITS, &mut Budget::new(1 << 20))
                .unwrap()
                .len(),
            2
        );
        std::fs::write(git.join("HEAD"), format!("{id}\n")).unwrap();
        assert_eq!(
            head_files(git, LIMITS, &mut Budget::new(1 << 20))
                .unwrap()
                .len(),
            2
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_ref_that_leaves_refs_is_not_followed() {
        let (dir, repo) = committed("badref");
        for bad in [
            "ref: ../HEAD",
            "ref: refs/../../x",
            "ref: /etc/passwd",
            "junk",
        ] {
            std::fs::write(repo.git_dir.join("HEAD"), format!("{bad}\n")).unwrap();
            assert_eq!(
                head_files(&repo.git_dir, LIMITS, &mut Budget::new(1 << 20)),
                Err(HeadError::Unreadable),
                "{bad}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
