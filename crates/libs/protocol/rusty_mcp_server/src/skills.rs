//! Skills (extension `io.modelcontextprotocol/skills`, SEP-2640): a
//! [`ServedSkill`] is an Agent Skill, a directory of files with a `SKILL.md`
//! at its root, given to [`ServerBuilder::skill`](crate::ServerBuilder::skill).
//! Each file becomes a resource at `skill://<skill-path>/<file-path>`, and
//! the server declares the extension and answers `skills/list` and
//! `skills/get` with the skill's entry: its frontmatter and every file's
//! SHA-256 digest and size, computed once here.
//!
//! The frontmatter is passed in as JSON, not parsed from `SKILL.md`: this
//! crate has no YAML parser. The extension requires it to equal the
//! `SKILL.md` frontmatter field for field, and hosts check that, so the
//! caller must pass the same fields the file carries.

use rusty_json::Value;
use rusty_mcp_proto::skill::{is_valid_name, MAX_FILES, MAX_TOTAL_SIZE, SCHEME, SKILL_FILE};
use rusty_mcp_proto::{Resource, Skill, SkillFiles, SkillResource};
use rusty_sha2::{Hash, Sha256};
use std::fmt;
use std::sync::Arc;

/// One file of a skill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillFile {
    /// The path within the skill directory, `/`-separated, e.g.
    /// `references/FORMS.md`.
    pub path: String,
    /// Media type. `None` means `text/markdown` for `.md` files and no type
    /// for the rest.
    pub mime_type: Option<String>,
    /// The raw bytes.
    pub content: Vec<u8>,
}

impl SkillFile {
    /// The file at `path` holding `content`.
    pub fn new(path: impl Into<String>, content: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            mime_type: None,
            content: content.into(),
        }
    }

    fn mime(&self) -> Option<String> {
        self.mime_type.clone().or_else(|| {
            self.path
                .ends_with(".md")
                .then(|| "text/markdown".to_owned())
        })
    }
}

/// Why [`ServedSkill::new`] refused a skill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillError {
    /// The skill path is empty, or has an empty, `.` or `..` segment.
    BadSkillPath(String),
    /// `frontmatter` is not an object with string `name` and `description`.
    BadFrontmatter,
    /// `name` breaks the Agent Skills naming rules.
    BadName(String),
    /// `name` is not the last segment of the skill path.
    NameMismatch {
        /// `frontmatter.name`.
        name: String,
        /// The skill path given.
        path: String,
    },
    /// No file is `SKILL.md`.
    NoSkillFile,
    /// A file path is empty, absolute, or has an empty, `.` or `..` segment.
    BadFilePath(String),
    /// Two files share a path.
    DuplicateFile(String),
    /// More files or bytes than every host must accept
    /// ([`MAX_FILES`], [`MAX_TOTAL_SIZE`]).
    TooLarge,
}

impl fmt::Display for SkillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SkillError::BadSkillPath(p) => write!(f, "invalid skill path {p:?}"),
            SkillError::BadFrontmatter => {
                f.write_str("frontmatter needs string `name` and `description`")
            }
            SkillError::BadName(n) => write!(f, "invalid skill name {n:?}"),
            SkillError::NameMismatch { name, path } => {
                write!(f, "skill name {name:?} is not the last segment of {path:?}")
            }
            SkillError::NoSkillFile => write!(f, "the skill has no {SKILL_FILE}"),
            SkillError::BadFilePath(p) => write!(f, "invalid file path {p:?}"),
            SkillError::DuplicateFile(p) => write!(f, "file {p:?} is given twice"),
            SkillError::TooLarge => write!(
                f,
                "more than {MAX_FILES} files or {MAX_TOTAL_SIZE} bytes in one skill"
            ),
        }
    }
}

impl std::error::Error for SkillError {}

/// A file ready to serve: its resource and its bytes.
pub(crate) struct ServedFile {
    pub(crate) resource: Resource,
    pub(crate) content: Arc<[u8]>,
}

/// A checked skill with its entry computed, ready for
/// [`ServerBuilder::skill`](crate::ServerBuilder::skill).
pub struct ServedSkill {
    pub(crate) entry: Skill,
    pub(crate) files: Vec<ServedFile>,
}

impl ServedSkill {
    /// Check a skill and compute its entry. `skill_path` locates it in the
    /// server's namespace (`git-workflow`, or `acme/billing/refunds`) and
    /// must end in `frontmatter.name`; `frontmatter` is the `SKILL.md`
    /// frontmatter as JSON, verbatim; `files` holds `SKILL.md` and every
    /// supporting file.
    ///
    /// # Errors
    /// The first rule the skill breaks; see [`SkillError`].
    pub fn new(
        skill_path: &str,
        frontmatter: Value,
        files: Vec<SkillFile>,
    ) -> Result<Self, SkillError> {
        if !is_clean_path(skill_path) {
            return Err(SkillError::BadSkillPath(skill_path.to_owned()));
        }
        let (name, description) = name_and_description(&frontmatter)?;
        if !is_valid_name(&name) {
            return Err(SkillError::BadName(name));
        }
        if skill_path.rsplit('/').next() != Some(name.as_str()) {
            return Err(SkillError::NameMismatch {
                name,
                path: skill_path.to_owned(),
            });
        }
        check_files(&files)?;
        let uri_of = |path: &str| format!("{SCHEME}{skill_path}/{path}");
        let uri = uri_of(SKILL_FILE);
        let listed = files
            .iter()
            .map(|f| SkillResource {
                uri: uri_of(&f.path),
                digest: digest(&f.content),
                size: f.content.len() as u64,
            })
            .collect();
        let served = files
            .into_iter()
            .map(|f| {
                let mut resource = Resource::new(uri_of(&f.path), file_name(&f.path));
                resource.mime_type = f.mime();
                resource.size = Some(f.content.len() as u64);
                if f.path == SKILL_FILE {
                    resource.name.clone_from(&name);
                    resource.description = Some(description.clone());
                }
                ServedFile {
                    resource,
                    content: f.content.into(),
                }
            })
            .collect();
        Ok(Self {
            entry: Skill {
                uri,
                frontmatter,
                resources: SkillFiles::Listed(listed),
                meta: None,
            },
            files: served,
        })
    }

    /// The skill's entry, as `skills/list` and `skills/get` return it.
    pub fn entry(&self) -> &Skill {
        &self.entry
    }
}

fn name_and_description(frontmatter: &Value) -> Result<(String, String), SkillError> {
    let text = |key: &str| frontmatter.get(key).and_then(Value::as_str);
    match (text("name"), text("description")) {
        (Some(n), Some(d)) => Ok((n.to_owned(), d.to_owned())),
        _ => Err(SkillError::BadFrontmatter),
    }
}

fn check_files(files: &[SkillFile]) -> Result<(), SkillError> {
    let total: u64 = files.iter().map(|f| f.content.len() as u64).sum();
    if files.len() > MAX_FILES || total > MAX_TOTAL_SIZE {
        return Err(SkillError::TooLarge);
    }
    for (i, f) in files.iter().enumerate() {
        if !is_clean_path(&f.path) {
            return Err(SkillError::BadFilePath(f.path.clone()));
        }
        if files[..i].iter().any(|g| g.path == f.path) {
            return Err(SkillError::DuplicateFile(f.path.clone()));
        }
    }
    if files.iter().any(|f| f.path == SKILL_FILE) {
        Ok(())
    } else {
        Err(SkillError::NoSkillFile)
    }
}

/// A relative `/`-separated path with no empty, `.` or `..` segment.
fn is_clean_path(path: &str) -> bool {
    !path.is_empty()
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `sha256:` and the lowercase hex digest of `bytes`.
fn digest(bytes: &[u8]) -> String {
    use fmt::Write as _;
    let hash = Sha256::digest(bytes);
    let mut out = String::with_capacity(7 + 64);
    out.push_str("sha256:");
    for b in hash.as_ref() {
        let _ = write!(out, "{b:02x}");
    }
    out
}
