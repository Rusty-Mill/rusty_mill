//! Text to [`Manifest`]. Strict: an unknown key, wrong type or duplicate is an error.

use std::collections::BTreeSet;
use std::fmt;

use rusty_json::Value;

/// The most bytes a manifest may hold (the `domains.json` cap).
pub const MAX_BYTES: usize = 64 * 1024;
const MAX_DOMAINS: usize = 8;

/// Orch's byte limits for a composed prompt. Absent in the file means these defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Everything composed beyond the lens prompt.
    pub prompt_bytes: usize,
    /// One file.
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

/// One lens and the domains it may load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LensEntry {
    pub id: String,
    /// 1 to 8 distinct tokens.
    pub domains: Vec<String>,
}

/// A parsed, shape-valid manifest. Whether its names exist is [`crate::check`]'s job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub budget: Budget,
    pub lenses: Vec<LensEntry>,
}

/// Why a manifest did not parse. The text names the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError(msg.into()))
}

/// Parse `lel.manifest.json` text.
pub fn parse(text: &str) -> Result<Manifest, ParseError> {
    if text.len() > MAX_BYTES {
        return err(format!("over the {MAX_BYTES}-byte cap"));
    }
    let v = Value::parse(text).map_err(|e| ParseError(format!("not JSON: {e}")))?;
    let top = v.as_object().ok_or(ParseError("object required".into()))?;
    if let Some(k) = top
        .keys()
        .find(|k| !["version", "budget", "lenses"].contains(&k.as_str()))
    {
        return err(format!("unknown key {k:?}"));
    }
    match top.get("version").and_then(uint) {
        Some(1) => {}
        Some(n) => return err(format!("version {n} is not supported (1)")),
        None => return err("version: integer required"),
    }
    let budget = top.get("budget").map_or(Ok(Budget::default()), budget)?;
    let lenses = top
        .get("lenses")
        .and_then(Value::as_array)
        .ok_or(ParseError("lenses: array required".into()))?;
    if lenses.is_empty() {
        return err("lenses: at least one required");
    }
    let lenses = lenses.iter().map(lens).collect::<Result<Vec<_>, _>>()?;
    let mut seen = BTreeSet::new();
    if let Some(l) = lenses.iter().find(|l| !seen.insert(&l.id)) {
        return err(format!("lenses: duplicate id {:?}", l.id));
    }
    Ok(Manifest { budget, lenses })
}

fn uint(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        _ => None,
    }
}

fn budget(v: &Value) -> Result<Budget, ParseError> {
    let m = v
        .as_object()
        .ok_or(ParseError("budget: object required".into()))?;
    if let Some(k) = m
        .keys()
        .find(|k| !["prompt_bytes", "file_bytes"].contains(&k.as_str()))
    {
        return err(format!("budget: unknown key {k:?}"));
    }
    let get = |k: &str| {
        m.get(k)
            .and_then(uint)
            .filter(|n| *n > 0)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(ParseError(format!("budget.{k}: positive integer required")))
    };
    let b = Budget {
        prompt_bytes: get("prompt_bytes")?,
        file_bytes: get("file_bytes")?,
    };
    if b.file_bytes > b.prompt_bytes {
        return err("budget: file_bytes is over prompt_bytes");
    }
    Ok(b)
}

fn lens(v: &Value) -> Result<LensEntry, ParseError> {
    let m = v
        .as_object()
        .ok_or(ParseError("lenses: objects required".into()))?;
    if let Some(k) = m.keys().find(|k| !["id", "domains"].contains(&k.as_str())) {
        return err(format!("lenses: unknown key {k:?}"));
    }
    let id = m
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(ParseError("lenses: id: non-empty string required".into()))?;
    let domains = m
        .get("domains")
        .and_then(Value::as_array)
        .ok_or(ParseError(format!("lens {id:?}: domains: array required")))?
        .iter()
        .map(|d| d.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or(ParseError(format!(
            "lens {id:?}: domains: non-empty strings required"
        )))?;
    if domains.is_empty() || domains.len() > MAX_DOMAINS {
        return err(format!("lens {id:?}: domains: 1 to {MAX_DOMAINS} required"));
    }
    let distinct: BTreeSet<_> = domains.iter().collect();
    if distinct.len() != domains.len() {
        return err(format!("lens {id:?}: domains: duplicate token"));
    }
    Ok(LensEntry {
        id: id.to_owned(),
        domains,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = r#"{"version":1,"budget":{"prompt_bytes":32768,"file_bytes":8192},
        "lenses":[{"id":"architect","domains":["rust","terminal"]},{"id":"adversary","domains":["rust"]}]}"#;

    fn bad(text: &str) -> String {
        parse(text).expect_err("must fail").to_string()
    }

    #[test]
    fn parses_the_spec_example() {
        let m = parse(OK).expect("parses");
        assert_eq!(m.budget, Budget::default());
        assert_eq!(m.lenses.len(), 2);
        assert_eq!(m.lenses[0].domains, ["rust", "terminal"]);
    }

    #[test]
    fn budget_is_optional() {
        let m = parse(r#"{"version":1,"lenses":[{"id":"a","domains":["x"]}]}"#).expect("parses");
        assert_eq!(m.budget, Budget::default());
    }

    #[test]
    fn refuses_bad_shapes() {
        let lens = r#""lenses":[{"id":"a","domains":["x"]}]"#;
        assert!(bad("[]").contains("object"));
        assert!(bad(&format!(r#"{{"version":2,{lens}}}"#)).contains("not supported"));
        assert!(bad(&format!(r#"{{"version":"1",{lens}}}"#)).contains("version"));
        assert!(bad(&format!(r#"{{{lens}}}"#)).contains("version"));
        assert!(bad(&format!(r#"{{"version":1,"x":1,{lens}}}"#)).contains("unknown key"));
        assert!(bad(r#"{"version":1,"lenses":[]}"#).contains("at least one"));
        assert!(
            bad(r#"{"version":1,"lenses":[{"id":"a","domains":["x"],"tools":[]}]}"#)
                .contains("unknown key")
        );
    }

    #[test]
    fn refuses_bad_lenses() {
        let wrap = |l: &str| format!(r#"{{"version":1,"lenses":[{l}]}}"#);
        assert!(bad(&wrap(r#"{"id":"a","domains":[]}"#)).contains("1 to 8"));
        let nine = r#"["a","b","c","d","e","f","g","h","i"]"#;
        assert!(bad(&wrap(&format!(r#"{{"id":"a","domains":{nine}}}"#))).contains("1 to 8"));
        assert!(bad(&wrap(r#"{"id":"a","domains":["x","x"]}"#)).contains("duplicate token"));
        assert!(bad(&wrap(r#"{"id":"","domains":["x"]}"#)).contains("id"));
        assert!(bad(&wrap(
            r#"{"id":"a","domains":["x"]},{"id":"a","domains":["y"]}"#
        ))
        .contains("duplicate id"));
    }

    #[test]
    fn refuses_bad_budgets() {
        let wrap = |b: &str| {
            format!(r#"{{"version":1,"budget":{b},"lenses":[{{"id":"a","domains":["x"]}}]}}"#)
        };
        assert!(bad(&wrap(r#"{"prompt_bytes":10}"#)).contains("file_bytes"));
        assert!(bad(&wrap(r#"{"prompt_bytes":0,"file_bytes":0}"#)).contains("positive"));
        assert!(bad(&wrap(r#"{"prompt_bytes":10,"file_bytes":20}"#)).contains("over prompt_bytes"));
        assert!(bad(&wrap(r#"{"prompt_bytes":10,"file_bytes":5,"x":1}"#)).contains("unknown key"));
    }

    #[test]
    fn refuses_oversize_text() {
        assert!(bad(&" ".repeat(MAX_BYTES + 1)).contains("cap"));
    }
}
