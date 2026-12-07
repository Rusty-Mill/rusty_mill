//! A task's frozen profile set as `bbp profile-set` prints it (#1456,
//! D339): the digest-checked `baseline` and
//! `protected` globs that Survey's base call, the seal and admission read.
//! Parsed strictly; `protected` is matched with the host's own grammar
//! ([`rusty_bbp::paths::path_matches`]).

use rusty_bbp::paths::{check_glob, is_commit_id, path_matches};
use rusty_json::{Map, Value};

/// The fields orch reads from a frozen profile set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frozen {
    /// The commit every candidate builds on, when the task pins one.
    pub baseline: Option<String>,
    pub protected: Vec<String>,
    pub test_paths: Vec<String>,
    /// Each profile's name and args.
    pub profiles: Vec<(String, Vec<String>)>,
}

impl Frozen {
    /// Whether `path` matches a `protected` glob.
    pub fn protects(&self, path: &str) -> bool {
        self.protected.iter().any(|g| path_matches(g, path))
    }
}

/// Parse `bbp profile-set` output.
///
/// # Errors
///
/// Output that is not the printed object: a missing or mistyped field, or
/// one the command never prints. The digest the host checked does not
/// cover the host's own rules, so they are checked again here: a baseline
/// is a full commit id, each `protected` glob is in the matched grammar,
/// and `protected` paths need a baseline.
pub fn parse(text: &str) -> Result<Frozen, String> {
    let v = Value::parse(text.trim()).map_err(|e| format!("profile set is not JSON: {e}"))?;
    let m: &Map = v.as_object().ok_or("profile set is not an object")?;
    const KEYS: [&str; 4] = ["baseline", "protected", "test_paths", "profiles"];
    if let Some(k) = m.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!("profile set has unknown field {k:?}"));
    }
    let baseline = match m.get("baseline") {
        Some(Value::Null) => None,
        Some(b) => Some(b.as_str().ok_or("baseline: string or null")?.to_owned()),
        None => return Err("profile set has no \"baseline\"".to_owned()),
    };
    let profiles = list(m, "profiles")?
        .iter()
        .map(profile)
        .collect::<Result<_, _>>()?;
    let protected = strings(list(m, "protected")?, "protected")?;
    check(baseline.as_deref(), &protected)?;
    Ok(Frozen {
        baseline,
        protected,
        test_paths: strings(list(m, "test_paths")?, "test_paths")?,
        profiles,
    })
}

/// The host's `check_protected` rules, applied to what it printed.
fn check(baseline: Option<&str>, protected: &[String]) -> Result<(), String> {
    if let Some(b) = baseline.filter(|b| !is_commit_id(b)) {
        return Err(format!("baseline {b:?} is not a full commit id"));
    }
    for g in protected {
        check_glob(g).map_err(|e| format!("protected glob {g:?}: {e}"))?;
    }
    if baseline.is_none() && !protected.is_empty() {
        return Err("protected paths need a baseline commit".to_owned());
    }
    Ok(())
}

fn list<'a>(m: &'a Map, k: &str) -> Result<&'a Vec<Value>, String> {
    m.get(k)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("profile set has no {k:?} array"))
}

fn strings(v: &[Value], k: &str) -> Result<Vec<String>, String> {
    v.iter()
        .map(|s| {
            s.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{k}: strings required"))
        })
        .collect()
}

fn profile(v: &Value) -> Result<(String, Vec<String>), String> {
    let m = v.as_object().ok_or("profiles: objects required")?;
    let name = m
        .get("name")
        .and_then(Value::as_str)
        .ok_or("profiles: a name is required")?;
    Ok((name.to_owned(), strings(list(m, "args")?, "args")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef01234567";
    const SHOWN: &str = r#"{"baseline":"0123456789abcdef0123456789abcdef01234567","protected":["tests/frozen/**"],"test_paths":["tests/**"],"profiles":[{"name":"build-tests","args":["-c","true"]}]}"#;

    #[test]
    fn the_printed_set_parses_and_protects_by_the_hosts_grammar() {
        let f = parse(SHOWN).unwrap();
        assert_eq!(f.baseline.as_deref(), Some(ID));
        assert_eq!(
            f.profiles,
            [(
                "build-tests".to_owned(),
                vec!["-c".to_owned(), "true".to_owned()]
            )]
        );
        assert!(f.protects("tests/frozen/a/b.rs"));
        assert!(!f.protects("tests/other.rs"));
        let none = parse(
            &SHOWN
                .replace(&format!("\"{ID}\""), "null")
                .replace("\"tests/frozen/**\"", ""),
        )
        .unwrap();
        assert_eq!((none.baseline, none.protected), (None, vec![]));
    }

    #[test]
    fn anything_else_is_refused() {
        for (text, want) in [
            ("nope", "not JSON"),
            ("[]", "not an object"),
            (
                r#"{"protected":[],"test_paths":[],"profiles":[]}"#,
                "no \"baseline\"",
            ),
            (
                r#"{"baseline":1,"protected":[],"test_paths":[],"profiles":[]}"#,
                "string or null",
            ),
            (
                r#"{"baseline":null,"test_paths":[],"profiles":[]}"#,
                "no \"protected\" array",
            ),
            (
                r#"{"baseline":null,"protected":[2],"test_paths":[],"profiles":[]}"#,
                "protected: strings",
            ),
            (
                r#"{"baseline":null,"protected":[],"test_paths":[],"profiles":[{"args":[]}]}"#,
                "a name",
            ),
            (
                r#"{"baseline":null,"protected":[],"test_paths":[],"profiles":[],"env":[]}"#,
                "unknown field \"env\"",
            ),
            (
                r#"{"baseline":"abc","protected":[],"test_paths":[],"profiles":[]}"#,
                "not a full commit id",
            ),
            (
                &SHOWN.replace("tests/frozen/**", "tests/[ab]/**"),
                "'[' is not supported",
            ),
            (
                &SHOWN.replace("tests/frozen/**", "/tests/**"),
                "protected glob \"/tests/**\"",
            ),
            (
                &SHOWN.replace(&format!("\"{ID}\""), "null"),
                "need a baseline",
            ),
        ] {
            let e = parse(text).unwrap_err();
            assert!(e.contains(want), "{want:?} not in {e:?}");
        }
    }
}
