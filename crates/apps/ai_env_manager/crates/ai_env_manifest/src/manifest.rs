//! Parsing: rule 1 of the spec's `check` (shape, version, unknown keys,
//! duplicate lens ids, size).

use crate::MAX_BYTES;
use rusty_json::{Map, Value};
use std::collections::BTreeSet;

/// Byte limits for composing, as `orch_lens::compose::Limits`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Everything composed beyond the lens prompt.
    pub prompt_bytes: usize,
    /// Per file.
    pub file_bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            prompt_bytes: 32 * 1024,
            file_bytes: 8 * 1024,
        }
    }
}

/// One lens and the domain tokens it may load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LensEntry {
    pub id: String,
    pub domains: BTreeSet<String>,
}

/// A parsed manifest. Shape is valid; names are not yet checked against Factory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub budget: Budget,
    pub lenses: Vec<LensEntry>,
}

impl Manifest {
    /// Parse `text`. Any unknown key, wrong type, duplicate lens id or
    /// over-size text is an error.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_BYTES {
            return Err(format!("over the {MAX_BYTES}-byte cap"));
        }
        let v = Value::parse(text).map_err(|e| format!("not JSON: {e}"))?;
        let top = v.as_object().ok_or("object required")?;
        only(top, &["version", "budget", "lenses"], "manifest")?;
        match top.get("version").and_then(Value::as_u64) {
            Some(1) => {}
            Some(n) => return Err(format!("version {n} is not supported (1)")),
            None => return Err("version: integer 1 required".to_owned()),
        }
        let budget = top.get("budget").map_or(Ok(Budget::default()), budget)?;
        let list = top
            .get("lenses")
            .and_then(Value::as_array)
            .filter(|l| !l.is_empty())
            .ok_or("lenses: array of 1 or more required")?;
        let mut lenses: Vec<LensEntry> = Vec::new();
        for (i, l) in list.iter().enumerate() {
            let e = entry(l).map_err(|e| format!("lenses[{i}].{e}"))?;
            if lenses.iter().any(|x| x.id == e.id) {
                return Err(format!("lenses[{i}]: duplicate lens id {:?}", e.id));
            }
            lenses.push(e);
        }
        Ok(Self { budget, lenses })
    }

    /// The domains `lens` may load. A lens not listed may load none.
    pub fn domains_for(&self, lens: &str) -> BTreeSet<&str> {
        self.lenses
            .iter()
            .filter(|l| l.id == lens)
            .flat_map(|l| l.domains.iter().map(String::as_str))
            .collect()
    }
}

fn only(m: &Map, keys: &[&str], what: &str) -> Result<(), String> {
    match m.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("{what}: unknown key {k:?}")),
        None => Ok(()),
    }
}

fn budget(v: &Value) -> Result<Budget, String> {
    let m = v.as_object().ok_or("budget: object required")?;
    only(m, &["prompt_bytes", "file_bytes"], "budget")?;
    let d = Budget::default();
    let size = |k: &str, default: usize| match m.get(k) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("budget.{k}: non-negative integer required")),
    };
    Ok(Budget {
        prompt_bytes: size("prompt_bytes", d.prompt_bytes)?,
        file_bytes: size("file_bytes", d.file_bytes)?,
    })
}

fn entry(v: &Value) -> Result<LensEntry, String> {
    let m = v.as_object().ok_or("object required")?;
    only(m, &["id", "domains"], "lens")?;
    let id = nonempty(m.get("id")).ok_or("id: non-empty string required")?;
    let list = m
        .get("domains")
        .and_then(Value::as_array)
        .filter(|l| (1..=8).contains(&l.len()))
        .ok_or("domains: array of 1 to 8 tokens required")?;
    let mut domains = BTreeSet::new();
    for d in list {
        let d = nonempty(Some(d)).ok_or("domains: non-empty strings required")?;
        if !domains.insert(d.clone()) {
            return Err(format!("domains: duplicate token {d:?}"));
        }
    }
    Ok(LensEntry { id, domains })
}

fn nonempty(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}
