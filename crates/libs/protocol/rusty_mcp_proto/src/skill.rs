//! The Skills extension (`io.modelcontextprotocol/skills`, SEP-2640) on
//! 2026-07-28: a server publishes Agent Skills, each a directory of files
//! served as resources, and describes them with `skills/list` and
//! `skills/get`.

use crate::codec::{
    decode_all, encode_all, field, object, opt_string, opt_value, string, Obj, Wire,
};
use crate::page::{
    decode_cache_scope, decode_list, decode_ttl_ms, encode_list, CacheScope, Paging, ResultType,
};
use crate::{Error, Result};
use rusty_json::Value;

/// The extension's identifier, under `capabilities.extensions`.
pub const EXTENSION_ID: &str = "io.modelcontextprotocol/skills";

/// The URI scheme the extension recommends.
pub const SCHEME: &str = "skill://";

/// The file every skill has at its root.
pub const SKILL_FILE: &str = "SKILL.md";

/// Most files a host must accept in one skill (`SKILL.md` included).
pub const MAX_FILES: usize = 512;

/// Most bytes a host must accept across one skill's files (16 MiB).
pub const MAX_TOTAL_SIZE: u64 = 16 * 1024 * 1024;

/// Method names of the extension.
pub mod method {
    /// List the skills a server serves.
    pub const LIST: &str = "skills/list";
    /// The entry for one skill, by the URI of its `SKILL.md`.
    pub const GET: &str = "skills/get";
}

/// One file of a skill, with the digest and size of its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillResource {
    /// The file's resource URI.
    pub uri: String,
    /// `sha256:` and 64 lowercase hex digits of the file's raw bytes.
    pub digest: String,
    /// The file's length in bytes.
    pub size: u64,
}

impl Wire for SkillResource {
    fn to_value(&self) -> Value {
        Obj::new()
            .set("uri", self.uri.as_str())
            .set("digest", self.digest.as_str())
            .set("size", self.size)
            .done()
    }

    fn from_value(v: &Value) -> Result<Self> {
        const W: &str = "SkillResource";
        object(v, W)?;
        let size = field(v, W, "size")?
            .as_u64()
            .ok_or_else(|| Error::decode(W, "\"size\" is not an unsigned integer"))?;
        Ok(Self {
            uri: string(v, W, "uri")?,
            digest: string(v, W, "digest")?,
            size,
        })
    }
}

/// A skill's files: every one with its digest, or `"dynamic"` when the
/// content is generated and has no stable digests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillFiles {
    /// The complete list, `SKILL.md` included.
    Listed(Vec<SkillResource>),
    /// Generated content; no integrity is offered.
    Dynamic,
}

const DYNAMIC: &str = "dynamic";

impl Wire for SkillFiles {
    fn to_value(&self) -> Value {
        match self {
            SkillFiles::Listed(files) => encode_all(files),
            SkillFiles::Dynamic => Value::from(DYNAMIC),
        }
    }

    fn from_value(v: &Value) -> Result<Self> {
        if v.as_str() == Some(DYNAMIC) {
            return Ok(SkillFiles::Dynamic);
        }
        let files = v.as_array().ok_or_else(|| {
            Error::decode("Skill", "\"resources\" is not an array or \"dynamic\"")
        })?;
        Ok(SkillFiles::Listed(decode_all(files)?))
    }
}

/// The entry for one skill, as `skills/list` and `skills/get` return it.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    /// The resource URI of the skill's `SKILL.md`.
    pub uri: String,
    /// The `SKILL.md` frontmatter as a JSON object, verbatim. Holds at least
    /// `name` and `description`.
    pub frontmatter: Value,
    /// Its files.
    pub resources: SkillFiles,
    /// `_meta`, raw JSON.
    pub meta: Option<Value>,
}

impl Skill {
    /// `frontmatter.name`.
    pub fn name(&self) -> Option<&str> {
        self.frontmatter.get("name").and_then(Value::as_str)
    }

    /// `frontmatter.description`.
    pub fn description(&self) -> Option<&str> {
        self.frontmatter.get("description").and_then(Value::as_str)
    }
}

impl Wire for Skill {
    fn to_value(&self) -> Value {
        Obj::new()
            .set("uri", self.uri.as_str())
            .set("frontmatter", self.frontmatter.clone())
            .set("resources", self.resources.to_value())
            .opt_value("_meta", &self.meta)
            .done()
    }

    fn from_value(v: &Value) -> Result<Self> {
        const W: &str = "Skill";
        object(v, W)?;
        let frontmatter = object(field(v, W, "frontmatter")?, "Skill frontmatter")?.clone();
        for key in ["name", "description"] {
            if frontmatter.get(key).and_then(Value::as_str).is_none() {
                return Err(Error::decode(
                    W,
                    format!("frontmatter has no string {key:?}"),
                ));
            }
        }
        Ok(Self {
            uri: string(v, W, "uri")?,
            frontmatter,
            resources: SkillFiles::from_value(field(v, W, "resources")?)?,
            meta: opt_value(v, "_meta"),
        })
    }
}

/// The result of `skills/list`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListSkillsResult {
    /// One page of skills.
    pub skills: Vec<Skill>,
    /// Cursor, cache hints, `resultType`.
    pub paging: Paging,
}

impl Wire for ListSkillsResult {
    fn to_value(&self) -> Value {
        encode_list("skills", &self.skills, &self.paging)
    }

    fn from_value(v: &Value) -> Result<Self> {
        let (skills, paging) = decode_list(v, "ListSkillsResult", "skills")?;
        Ok(Self { skills, paging })
    }
}

/// The parameters of `skills/get`.
#[derive(Clone, Debug, PartialEq)]
pub struct GetSkillParams {
    /// The URI of the skill's `SKILL.md`.
    pub uri: String,
    /// Request `_meta`, raw JSON.
    pub meta: Option<Value>,
}

impl GetSkillParams {
    /// Ask for the skill at `uri`.
    pub fn new(uri: impl Into<String>) -> Self {
        Self {
            uri: uri.into(),
            meta: None,
        }
    }
}

impl Wire for GetSkillParams {
    fn to_value(&self) -> Value {
        Obj::new()
            .set("uri", self.uri.as_str())
            .opt_value("_meta", &self.meta)
            .done()
    }

    fn from_value(v: &Value) -> Result<Self> {
        const W: &str = "GetSkillParams";
        object(v, W)?;
        Ok(Self {
            uri: string(v, W, "uri")?,
            meta: opt_value(v, "_meta"),
        })
    }
}

/// The result of `skills/get`.
#[derive(Clone, Debug, PartialEq)]
pub struct GetSkillResult {
    /// `resultType`.
    pub result_type: Option<ResultType>,
    /// How long the entry stays current, in milliseconds.
    pub ttl_ms: Option<u64>,
    /// Who may cache it.
    pub cache_scope: Option<CacheScope>,
    /// The entry.
    pub skill: Skill,
    /// Result `_meta`, raw JSON.
    pub meta: Option<Value>,
}

impl Wire for GetSkillResult {
    fn to_value(&self) -> Value {
        Obj::new()
            .opt("resultType", self.result_type.as_ref().map(|t| t.0.clone()))
            .opt("ttlMs", self.ttl_ms)
            .opt("cacheScope", CacheScope::encode(self.cache_scope))
            .set("skill", self.skill.to_value())
            .opt_value("_meta", &self.meta)
            .done()
    }

    fn from_value(v: &Value) -> Result<Self> {
        const W: &str = "GetSkillResult";
        object(v, W)?;
        Ok(Self {
            result_type: opt_string(v, W, "resultType")?.map(ResultType),
            ttl_ms: decode_ttl_ms(v, W)?,
            cache_scope: decode_cache_scope(v)?,
            skill: Skill::from_value(field(v, W, "skill")?)?,
            meta: opt_value(v, "_meta"),
        })
    }
}

/// Split a skill URI `<scheme>://<skill-path>/SKILL.md` into its skill path,
/// whose last segment is the skill's name. `None` when `uri` does not name a
/// `SKILL.md` below a scheme.
pub fn skill_path(uri: &str) -> Option<&str> {
    let (_, rest) = uri.split_once("://")?;
    let path = rest.strip_suffix(SKILL_FILE)?.strip_suffix('/')?;
    (!path.is_empty()).then_some(path)
}

/// Whether `name` is a valid Agent Skills name: 1 to 64 lowercase ASCII
/// letters, digits and hyphens, not starting or ending with a hyphen and
/// without two in a row.
pub fn is_valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}
