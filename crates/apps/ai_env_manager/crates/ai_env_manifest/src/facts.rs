//! What the caller read from Factory, as plain data.

use rusty_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

/// A catalog file named by `domains.json`, with its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFact {
    pub path: String,
    pub bytes: usize,
}

/// The files one domain token maps, in `domains.json` order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pack {
    pub knowledge: Vec<FileFact>,
    pub standards: Vec<FileFact>,
}

/// Lens ids from `lens.json` and the domain map from `domains.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub lenses: BTreeSet<String>,
    pub domains: BTreeMap<String, Pack>,
    /// Bytes of the target repo's `DOMAIN.md`, `None` when it has none.
    /// [`Facts::parse`] leaves it `None`; the caller sets it.
    pub pack_bytes: Option<usize>,
}

impl Facts {
    /// Build facts from the two files' text. `size_of` gives the byte size of
    /// a catalog file by its relative path, or `None` when it is missing.
    pub fn parse(
        lens_json: &str,
        domains_json: &str,
        size_of: impl Fn(&str) -> Option<usize>,
    ) -> Result<Self, String> {
        Ok(Self {
            lenses: lens_ids(lens_json).map_err(|e| format!("lens.json: {e}"))?,
            domains: map(domains_json, &size_of).map_err(|e| format!("domains.json: {e}"))?,
            pack_bytes: None,
        })
    }
}

/// `lenses[].id`, plus the `id` of the optional `alien`, `survey` and
/// `intent` lenses, which are lenses too.
fn lens_ids(text: &str) -> Result<BTreeSet<String>, String> {
    let v = Value::parse(text).map_err(|e| format!("not JSON: {e}"))?;
    let top = v.as_object().ok_or("object required")?;
    let list = top
        .get("lenses")
        .and_then(Value::as_array)
        .ok_or("lenses: array required")?;
    let extra = ["alien", "survey", "intent"]
        .iter()
        .filter_map(|k| top.get(*k));
    list.iter()
        .chain(extra)
        .map(|l| {
            l.get("id")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| "a lens has no id".to_owned())
        })
        .collect()
}

fn map(
    text: &str,
    size_of: &impl Fn(&str) -> Option<usize>,
) -> Result<BTreeMap<String, Pack>, String> {
    let v = Value::parse(text).map_err(|e| format!("not JSON: {e}"))?;
    let top = v.as_object().ok_or("object required")?;
    top.iter()
        .map(|(token, p)| {
            let pack = pack(p, size_of).map_err(|e| format!("{token}.{e}"))?;
            Ok((token.clone(), pack))
        })
        .collect()
}

fn pack(v: &Value, size_of: &impl Fn(&str) -> Option<usize>) -> Result<Pack, String> {
    let m: &Map = v.as_object().ok_or("object required")?;
    if let Some(k) = m
        .keys()
        .find(|k| !["knowledge", "standards"].contains(&k.as_str()))
    {
        return Err(format!("unknown field {k:?}"));
    }
    Ok(Pack {
        knowledge: files(m.get("knowledge"), "knowledge", size_of)?,
        standards: files(m.get("standards"), "standards", size_of)?,
    })
}

fn files(
    v: Option<&Value>,
    what: &str,
    size_of: &impl Fn(&str) -> Option<usize>,
) -> Result<Vec<FileFact>, String> {
    let Some(v) = v else { return Ok(vec![]) };
    let items = v
        .as_array()
        .ok_or_else(|| format!("{what}: array required"))?;
    items
        .iter()
        .map(|p| {
            let path = p
                .as_str()
                .ok_or_else(|| format!("{what}: strings required"))?;
            if !inside(path) {
                return Err(format!(
                    "{what}: {path:?} must be a relative path inside the catalog"
                ));
            }
            let bytes = size_of(path)
                .ok_or_else(|| format!("{what}: {path:?} is missing or not a plain file"))?;
            Ok(FileFact {
                path: path.to_owned(),
                bytes,
            })
        })
        .collect()
}

/// Relative, non-empty, and no `..`, root or prefix component.
fn inside(p: &str) -> bool {
    !p.is_empty()
        && Path::new(p)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}
