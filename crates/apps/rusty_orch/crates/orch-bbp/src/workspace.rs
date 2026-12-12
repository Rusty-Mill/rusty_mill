//! #1380 S1: the typed layout of a project's layered workspace under
//! `/srv/lel/<project>/` (design `1380-layered-workspace-design.md` §1, D257).
//!
//! Pure: it builds paths and refuses names that could escape them. It does no
//! I/O; the git and filesystem calls stay in the adapter (`rusty_orch`'s
//! `builder::workspace`).
//!
//! ```text
//! <root>/<project>/
//!   base/objects.git  base/toolchain  base/target
//!   layers/<name>@<digest>/   views/<commit>/
//!   sessions/<claim>/<n>/{wt,cache/target,seal.git,run,state}
//!   lock
//! ```

pub mod gc;

use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Names already under the workspace root that no project may take.
const RESERVED: [&str; 4] = ["bbp", "work", "orch-state", "slots"];

/// Why a name was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    /// The part is empty, `.`, `..`, starts with `-`, or holds a path
    /// separator, NUL or whitespace.
    BadPart { what: &'static str, part: String },
    /// The project name is one the root already uses.
    Reserved(String),
    /// A commit that is not 40 or 64 lowercase hex digits.
    BadCommit(String),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadPart { what, part } => {
                write!(f, "workspace {what} {part:?} is not a safe name")
            }
            Self::Reserved(p) => write!(f, "workspace project {p:?} is reserved"),
            Self::BadCommit(c) => write!(f, "workspace commit {c:?} is not a full hex object id"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// `part` when it is one safe path component.
fn safe<'a>(what: &'static str, part: &'a str) -> Result<&'a str, LayoutError> {
    let bad = part.is_empty()
        || part == "."
        || part == ".."
        || part.starts_with('-')
        || part
            .chars()
            .any(|c| c == '/' || c == '\\' || c == '\0' || c.is_whitespace());
    if bad {
        return Err(LayoutError::BadPart {
            what,
            part: part.to_owned(),
        });
    }
    Ok(part)
}

/// A full object id: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits.
fn commit(c: &str) -> Result<&str, LayoutError> {
    let hex = c
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if hex && (c.len() == 40 || c.len() == 64) {
        Ok(c)
    } else {
        Err(LayoutError::BadCommit(c.to_owned()))
    }
}

/// What a jail may read and write, and where it starts (§4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    pub cwd: PathBuf,
}

/// One project's workspace directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    dir: PathBuf,
}

/// One builder session's paths (§1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionPaths {
    pub dir: PathBuf,
    /// The builder's clone: write root and cwd.
    pub wt: PathBuf,
    /// Per-session build cache dir: write root.
    pub cache: PathBuf,
    /// orch's git dir for the candidate diff: outside every root.
    pub seal: PathBuf,
    pub run: PathBuf,
    /// A critic's small writable cwd (D260).
    pub scratch: PathBuf,
    /// The session's reservation, written only under the workspace lock.
    pub state: PathBuf,
}

impl Workspace {
    /// The workspace of `project` under `root`.
    ///
    /// # Errors
    ///
    /// When `project` is not a safe name, is reserved, or ends in `.json`.
    pub fn new(root: &Path, project: &str) -> Result<Self, LayoutError> {
        safe("project", project)?;
        if RESERVED.contains(&project) || project.ends_with(".json") {
            return Err(LayoutError::Reserved(project.to_owned()));
        }
        Ok(Self {
            dir: root.join(project),
        })
    }

    /// The workspace at `dir`, an absolute path with no `..` part: what
    /// `--workspace` names (`<root>/<project>`).
    ///
    /// # Errors
    ///
    /// When `dir` is relative or has a `..` part.
    pub fn at(dir: &Path) -> Result<Self, LayoutError> {
        let up = dir.components().any(|c| matches!(c, Component::ParentDir));
        if !dir.is_absolute() || up {
            return Err(LayoutError::BadPart {
                what: "workspace dir",
                part: dir.display().to_string(),
            });
        }
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    /// `<root>/<project>`.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The bare mirror of `--repo`: orch writes, agents read.
    pub fn base_objects(&self) -> PathBuf {
        self.dir.join("base/objects.git")
    }

    /// `CARGO_HOME` and rustup, read-only to agents.
    pub fn toolchain(&self) -> PathBuf {
        self.dir.join("base/toolchain")
    }

    /// orch's build of `main`: the shared build cache (§5).
    pub fn base_target(&self) -> PathBuf {
        self.dir.join("base/target")
    }

    /// The flock for base refresh, reservations and GC.
    pub fn lock(&self) -> PathBuf {
        self.dir.join("lock")
    }

    /// A tool layer `layers/<name>@<digest>`.
    ///
    /// # Errors
    ///
    /// When `name` or `digest` is not a safe name, or `name` holds `@`.
    pub fn layer(&self, name: &str, digest: &str) -> Result<PathBuf, LayoutError> {
        safe("layer name", name)?;
        if name.contains('@') {
            return Err(LayoutError::BadPart {
                what: "layer name",
                part: name.to_owned(),
            });
        }
        safe("layer digest", digest)?;
        Ok(self.dir.join("layers").join(format!("{name}@{digest}")))
    }

    /// The read-only checkout critics share, `views/<commit>`.
    ///
    /// # Errors
    ///
    /// When `c` is not a full hex object id.
    pub fn view(&self, c: &str) -> Result<PathBuf, LayoutError> {
        Ok(self.dir.join("views").join(commit(c)?))
    }

    /// The paths of session `n` of `claim`.
    ///
    /// # Errors
    ///
    /// When `claim` is not a safe name.
    pub fn session(&self, claim: &str, n: u32) -> Result<SessionPaths, LayoutError> {
        let dir = self
            .dir
            .join("sessions")
            .join(safe("claim", claim)?)
            .join(n.to_string());
        Ok(SessionPaths {
            wt: dir.join("wt"),
            cache: dir.join("cache"),
            seal: dir.join("seal.git"),
            run: dir.join("run"),
            scratch: dir.join("scratch"),
            state: dir.join("state"),
            dir,
        })
    }

    /// A critic's roots for session `sp` on `commit` (§4): the shared view and
    /// the toolchain to read, its scratch dir to write and start in (`jail.json`
    /// needs a cwd inside a write root; the view path goes in its prompt). No
    /// root names `sessions/`, `seal.git`, `run/` or another session.
    ///
    /// # Errors
    ///
    /// When `commit` is not a full hex object id.
    pub fn critic_roots(&self, sp: &SessionPaths, commit: &str) -> Result<Roots, LayoutError> {
        Ok(Roots {
            read: vec![self.view(commit)?, self.toolchain()],
            write: vec![sp.scratch.clone()],
            cwd: sp.scratch.clone(),
        })
    }

    /// Whether `commit` is a full hex object id, for callers that hold one
    /// before they hold a workspace.
    ///
    /// # Errors
    ///
    /// When it is not.
    pub fn check_commit(c: &str) -> Result<&str, LayoutError> {
        commit(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: &str = "0123456789abcdef0123456789abcdef01234567";

    fn ws() -> Workspace {
        Workspace::new(Path::new("/srv/lel"), "p").unwrap()
    }

    #[test]
    fn paths_follow_the_layout() {
        let w = ws();
        assert_eq!(w.base_objects(), Path::new("/srv/lel/p/base/objects.git"));
        assert_eq!(w.lock(), Path::new("/srv/lel/p/lock"));
        assert_eq!(w.view(C).unwrap(), Path::new("/srv/lel/p/views").join(C));
        assert_eq!(
            w.layer("rust", "abc").unwrap(),
            Path::new("/srv/lel/p/layers/rust@abc")
        );
        let s = w.session("7", 2).unwrap();
        assert_eq!(s.wt, Path::new("/srv/lel/p/sessions/7/2/wt"));
        assert_eq!(s.seal, Path::new("/srv/lel/p/sessions/7/2/seal.git"));
        assert_eq!(s.state, Path::new("/srv/lel/p/sessions/7/2/state"));
    }

    #[test]
    fn dotdot_and_absolute_parts_are_refused() {
        let root = Path::new("/srv/lel");
        for bad in ["", ".", "..", "../x", "/etc", "a/b", "-x", "a b", "a\0"] {
            assert!(Workspace::new(root, bad).is_err(), "project {bad:?}");
            assert!(ws().session(bad, 1).is_err(), "claim {bad:?}");
            assert!(ws().layer(bad, "d").is_err(), "layer {bad:?}");
            assert!(ws().layer("n", bad).is_err(), "digest {bad:?}");
        }
        assert!(ws().layer("a@b", "d").is_err());
    }

    #[test]
    fn a_critic_reads_the_view_and_writes_only_its_scratch() {
        let w = ws();
        let sp = w.session("7", 1).unwrap();
        let r = w.critic_roots(&sp, C).unwrap();
        assert_eq!(r.write, std::slice::from_ref(&sp.scratch));
        assert_eq!(r.cwd, sp.scratch);
        assert!(r.read.contains(&w.view(C).unwrap()));
        let all: Vec<&PathBuf> = r.read.iter().chain(&r.write).collect();
        for p in all {
            assert!(!sp.seal.starts_with(p) && !sp.run.starts_with(p), "{p:?}");
            assert!(!p.starts_with(w.base_objects()), "{p:?}");
            assert_ne!(p, &w.dir().join("sessions"), "{p:?}");
        }
        assert!(w.critic_roots(&sp, "main").is_err());
    }

    #[test]
    fn at_takes_only_an_absolute_path_without_dotdot() {
        // Absolute on every platform: `/srv/..` has no drive on Windows.
        let abs = std::env::temp_dir().join("lel").join("p");
        assert!(Workspace::at(&abs).is_ok());
        let dotdot = abs.join("..").join("etc");
        assert!(Workspace::at(&dotdot).is_err());
        for bad in ["srv/lel/p", ""] {
            assert!(Workspace::at(Path::new(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn reserved_and_json_projects_are_refused() {
        let root = Path::new("/srv/lel");
        for bad in ["bbp", "work", "orch-state", "slots", "x.json"] {
            assert_eq!(
                Workspace::new(root, bad),
                Err(LayoutError::Reserved(bad.to_owned()))
            );
        }
    }

    #[test]
    fn a_view_needs_a_full_lowercase_hex_id() {
        for bad in ["", "main", "abc", "../..", &C.to_uppercase(), &C[1..]] {
            assert!(ws().view(bad).is_err(), "{bad:?}");
        }
        assert!(ws().view(&"a".repeat(64)).is_ok());
    }
}
