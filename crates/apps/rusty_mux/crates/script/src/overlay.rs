//! The client settings overlay (C59): keys a client UI changed, kept in a
//! file of their own next to the config and laid over it, so the user's
//! file is only ever read. Pure text in, text out; callers do the I/O.
//!
//! The overlay is a JSON object with the config's own key names. Objects
//! merge key by key (`server.cwd`), anything else, arrays included,
//! replaces the file's value whole. A key is a dotted path.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rusty_json::{Map, Value};

/// The most bytes (UTF-8) of text a reader accepts for the config file or
/// its overlay. The writer refuses past it too, so an edit that succeeds is
/// one the server can load.
pub const MAX_BYTES: u64 = 1 << 20;

/// The overlay file: `$RUSTY_MUX_OVERLAY`, else `overlay.json` beside the
/// config file `config`.
pub fn path(var: impl Fn(&str) -> Option<OsString>, config: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = var("RUSTY_MUX_OVERLAY") {
        return Some(path.into());
    }
    config.map(|c| c.with_file_name("overlay.json"))
}

fn object(text: &str, what: &str) -> Result<Map, String> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match Value::from_json_str(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(format!("{what}: expected an object")),
        Err(e) => Err(format!("{what}: not JSON: {e}")),
    }
}

fn lay(base: &mut Map, over: Map) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(Value::Object(b)), Value::Object(o)) => lay(b, o),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// `file` with `overlay` laid over it, as config text; either may be empty.
pub fn merge(file: &str, overlay: &str) -> Result<String, String> {
    let mut base = object(file, "config")?;
    lay(&mut base, object(overlay, "overlay")?);
    Ok(Value::Object(base).to_json_string())
}

/// The dotted paths of the leaves the overlay sets, sorted: what a
/// listing marks as coming from the overlay.
pub fn keys(overlay: &str) -> Result<Vec<String>, String> {
    fn walk(prefix: &str, map: &Map, out: &mut Vec<String>) {
        for (key, value) in map.iter() {
            let at = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            match value {
                Value::Object(inner) if !inner.is_empty() => walk(&at, inner, out),
                _ => out.push(at),
            }
        }
    }
    let mut out = Vec::new();
    walk("", &object(overlay, "overlay")?, &mut out);
    Ok(out)
}

/// `overlay` with the value at dotted path `key` set to `value` (JSON).
pub fn set(overlay: &str, key: &str, value: &str) -> Result<String, String> {
    let value =
        Value::from_json_str(value).map_err(|e| format!("{key}: value is not JSON: {e}"))?;
    let mut root = object(overlay, "overlay")?;
    let parts: Vec<&str> = key.split('.').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return Err(format!("`{key}` is not a key path"));
    }
    let (last, parents) = parts.split_last().expect("split is never empty");
    let mut at = &mut root;
    for part in parents {
        let slot = at
            .entry((*part).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !matches!(slot, Value::Object(_)) {
            *slot = Value::Object(Map::new());
        }
        let Value::Object(inner) = slot else {
            unreachable!("made an object just above")
        };
        at = inner;
    }
    at.insert((*last).to_owned(), value);
    Ok(Value::Object(root).to_json_string_pretty())
}

/// `overlay` without the value at `key`, or empty when `key` is `None`
/// (back to the file). A key the overlay does not set is an error, so a
/// typo does not look like a reset. Objects left empty are dropped.
pub fn reset(overlay: &str, key: Option<&str>) -> Result<String, String> {
    fn remove(map: &mut Map, parts: &[&str]) -> bool {
        let Some((first, rest)) = parts.split_first() else {
            return false;
        };
        if rest.is_empty() {
            return map.remove(*first).is_some();
        }
        let Some(Value::Object(inner)) = map.get_mut(*first) else {
            return false;
        };
        let found = remove(inner, rest);
        if found && inner.is_empty() {
            map.remove(*first);
        }
        found
    }
    let Some(key) = key else {
        return Ok(Value::Object(Map::new()).to_json_string_pretty());
    };
    let mut root = object(overlay, "overlay")?;
    let parts: Vec<&str> = key.split('.').collect();
    if !remove(&mut root, &parts) {
        return Err(format!("`{key}` is not set in the overlay"));
    }
    Ok(Value::Object(root).to_json_string_pretty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{"server":{"cwd":"/a","command":"zsh"},"binds":[{"keys":"x"}]}"#;

    #[test]
    fn the_overlay_wins_over_the_file_key_by_key() {
        let merged = merge(FILE, r#"{"server":{"cwd":"/b"}}"#).unwrap();
        assert!(merged.contains(r#""cwd":"/b""#) && merged.contains(r#""command":"zsh""#));
        assert!(merged.contains("binds"));
    }

    #[test]
    fn an_array_is_replaced_whole() {
        let merged = merge(FILE, r#"{"binds":[]}"#).unwrap();
        assert!(merged.contains(r#""binds":[]"#));
    }

    #[test]
    fn either_side_may_be_empty() {
        assert_eq!(merge("", "").unwrap(), "{}");
        assert_eq!(merge(FILE, "").unwrap(), merge(FILE, "{}").unwrap());
        assert_eq!(merge("", r#"{"a":1}"#).unwrap(), r#"{"a":1}"#);
    }

    #[test]
    fn bad_input_names_its_side() {
        assert!(merge("[]", "").unwrap_err().starts_with("config:"));
        assert!(merge("", "{").unwrap_err().starts_with("overlay: not JSON"));
    }

    #[test]
    fn set_nests_and_keys_lists_leaves() {
        let o = set("", "server.cwd", r#""/b""#).unwrap();
        let o = set(&o, "home", r#""lap""#).unwrap();
        assert_eq!(keys(&o).unwrap(), ["home", "server.cwd"]);
        assert!(set("", "a..b", "1").is_err());
        assert!(set("", "a", "nope").is_err());
    }

    #[test]
    fn set_over_a_non_object_makes_it_an_object() {
        let o = set(r#"{"server":1}"#, "server.cwd", r#""/b""#).unwrap();
        assert_eq!(keys(&o).unwrap(), ["server.cwd"]);
    }

    #[test]
    fn reset_one_key_leaves_the_file_value_showing() {
        let o = set("", "server.cwd", r#""/b""#).unwrap();
        let back = reset(&o, Some("server.cwd")).unwrap();
        assert_eq!(keys(&back).unwrap(), Vec::<String>::new());
        assert_eq!(merge(FILE, &back).unwrap(), merge(FILE, "").unwrap());
    }

    #[test]
    fn reset_all_empties_and_a_typo_is_an_error() {
        let o = set("", "a", "1").unwrap();
        assert_eq!(keys(&reset(&o, None).unwrap()).unwrap().len(), 0);
        assert!(reset(&o, Some("b")).unwrap_err().contains("not set"));
    }

    #[test]
    fn path_prefers_the_variable_then_sits_beside_the_config() {
        let env = |v: &str| (v == "RUSTY_MUX_OVERLAY").then(|| OsString::from("/o.json"));
        assert_eq!(path(env, None), Some("/o.json".into()));
        let none = |_: &str| None;
        assert_eq!(
            path(none, Some(Path::new("/c/config.json"))),
            Some("/c/overlay.json".into())
        );
        assert_eq!(path(none, None), None);
    }
}
