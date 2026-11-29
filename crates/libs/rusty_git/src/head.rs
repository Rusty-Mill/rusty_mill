//! `HEAD`'s tree as plain data, for a caller that must not trust the
//! repository it reads (an agent's worktree).
//!
//! Nothing here runs git or anything the repository names. `HEAD` and the ref
//! it points to are read as small capped files, the commit and trees through
//! [`objects::read_object_limited`] (so packs and alternates are read within
//! their own lookup budgets), and the walk is cut off at [`Limits`]. Past a
//! limit the answer is [`HeadError::TooMany`], never a partial tree.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::objects::{self, ObjectError, ObjectKind};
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
fn read_small(path: &Path, cap: u64) -> Result<Option<String>, HeadError> {
    let Ok(file) = File::open(path) else {
        return Ok(None);
    };
    let mut buf = Vec::new();
    file.take(cap + 1)
        .read_to_end(&mut buf)
        .map_err(|_| HeadError::Unreadable)?;
    if buf.len() as u64 > cap {
        return Err(HeadError::Unreadable);
    }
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
fn head_commit(git_dir: &Path) -> Result<Option<String>, HeadError> {
    let head = read_small(&git_dir.join("HEAD"), HEAD_MAX)?.ok_or(HeadError::Unreadable)?;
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
    if let Some(id) = read_small(&git_dir.join(name), REF_MAX)? {
        let id = id.trim();
        return is_hex_id(id)
            .then(|| id.to_ascii_lowercase())
            .map(Some)
            .ok_or(HeadError::Unreadable);
    }
    // Not a loose ref: a packed one, or a branch with no commit yet.
    let Some(packed) = read_small(&git_dir.join("packed-refs"), PACKED_MAX)? else {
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
pub fn head_files(git_dir: &Path, limits: Limits) -> Result<BTreeMap<String, TreeFile>, HeadError> {
    let mut out = BTreeMap::new();
    let Some(commit) = head_commit(git_dir)? else {
        return Ok(out);
    };
    let (kind, content) = objects::read_object_limited(git_dir, &commit, limits.max_object)?;
    if kind != ObjectKind::Commit {
        return Err(HeadError::Unreadable);
    }
    let commit = objects::decode_commit(&content)?;
    let mut seen = 0_usize;
    walk(git_dir, &commit.tree, "", 0, limits, &mut seen, &mut out)?;
    Ok(out)
}

fn walk(
    git_dir: &Path,
    tree: &str,
    prefix: &str,
    depth: u32,
    limits: Limits,
    seen: &mut usize,
    out: &mut BTreeMap<String, TreeFile>,
) -> Result<(), HeadError> {
    if depth > MAX_DEPTH {
        return Err(HeadError::TooMany);
    }
    let (kind, content) = objects::read_object_limited(git_dir, tree, limits.max_object)?;
    if kind != ObjectKind::Tree {
        return Err(HeadError::Unreadable);
    }
    for entry in objects::decode_tree(&content)? {
        *seen += 1;
        if *seen > limits.max_entries {
            return Err(HeadError::TooMany);
        }
        let path = if prefix.is_empty() {
            entry.name.clone()
        } else {
            format!("{prefix}/{}", entry.name)
        };
        match entry.mode.as_str() {
            "40000" => walk(
                git_dir,
                &hex(&entry.hash),
                &path,
                depth + 1,
                limits,
                seen,
                out,
            )?,
            // A submodule is another repository's commit.
            "160000" => {}
            mode => {
                let link = mode == "120000";
                out.insert(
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
    fn head_files_lists_the_tree_by_path() {
        let (dir, repo) = committed("list");
        let files = head_files(&repo.git_dir, LIMITS).unwrap();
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
        assert!(head_files(&repo.git_dir, LIMITS).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn past_the_entry_limit_is_a_refusal_not_a_partial_tree() {
        let (dir, repo) = committed("limit");
        let few = Limits {
            max_entries: 2,
            ..LIMITS
        };
        assert_eq!(head_files(&repo.git_dir, few), Err(HeadError::TooMany));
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
        assert_eq!(head_files(git, LIMITS).unwrap().len(), 2);
        std::fs::write(git.join("HEAD"), format!("{id}\n")).unwrap();
        assert_eq!(head_files(git, LIMITS).unwrap().len(), 2);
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
                head_files(&repo.git_dir, LIMITS),
                Err(HeadError::Unreadable),
                "{bad}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
