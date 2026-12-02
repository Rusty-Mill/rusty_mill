//! The manifest: canonical JSON Lines naming the tree exactly, and its digest.
//!
//! Line 1 is the header, then one line per entry in plan order, then one line
//! per expected group. The bytes are canonical (fixed field order, no
//! whitespace), so `sha256(manifest)` with the seed, scale and profile digest
//! names the tree. The manifest is the answer key: it stays in a harness-only
//! directory, never under the tree or any sandbox or builder mount.

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::plan::{Entry, Group, MAX_ENTRIES, Plan, ProfileId};
use crate::profile::{ProfileError, hex};

/// Manifest schema and generator version.
pub const SCHEMA: &str = "lel-treegen/1";

#[derive(Serialize)]
struct Header<'a> {
    record: &'static str,
    schema: &'static str,
    seed: u64,
    scale: f64,
    profile_source: &'a str,
    profile_sha256: &'a str,
    entries: usize,
    groups: usize,
    bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    delta_of: Option<&'a str>,
}

#[derive(Serialize)]
struct EntryLine<'a> {
    record: &'static str,
    #[serde(flatten)]
    entry: &'a Entry,
}

#[derive(Serialize)]
struct GroupLine<'a> {
    record: &'static str,
    #[serde(flatten)]
    group: &'a Group,
}

/// The canonical manifest bytes. The header's seed, scale and profile
/// identity come from the plan itself, never from the caller.
///
/// # Errors
/// Only if serialization fails, which a plan from [`crate::plan`] never does.
pub fn render(plan: &Plan) -> Result<Vec<u8>, ProfileError> {
    render_with(plan, None)
}

fn render_with(plan: &Plan, delta_of: Option<&str>) -> Result<Vec<u8>, ProfileError> {
    let header = Header {
        record: "header",
        schema: SCHEMA,
        seed: plan.seed(),
        scale: plan.scale(),
        profile_source: &plan.profile().source,
        profile_sha256: &plan.profile().sha256,
        entries: plan.entries().len(),
        groups: plan.groups().len(),
        bytes: plan.bytes(),
        delta_of,
    };
    let mut out = Vec::new();
    line(&mut out, &header)?;
    for entry in plan.entries() {
        line(
            &mut out,
            &EntryLine {
                record: "entry",
                entry,
            },
        )?;
    }
    for group in plan.groups() {
        line(
            &mut out,
            &GroupLine {
                record: "group",
                group,
            },
        )?;
    }
    Ok(out)
}

fn line(out: &mut Vec<u8>, value: &impl Serialize) -> Result<(), ProfileError> {
    serde_json::to_writer(&mut *out, value).map_err(|e| ProfileError(e.to_string()))?;
    out.push(b'\n');
    Ok(())
}

/// A manifest read back: the plan, and for a delta the sha256 of the base
/// manifest its header names in `delta_of`.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub plan: Plan,
    pub delta_of: Option<String>,
}

/// Parses manifest bytes written by [`render`] (or a delta written by
/// [`render_delta`], whose header has the same shape) back into the plan,
/// with the profile identity and `delta_of` its header names. Paths are not
/// checked here: run [`crate::validate::entries`] before using them.
///
/// # Errors
/// A line that is not JSON, an unknown record, a missing or repeated header,
/// another schema, a missing header field, counts that disagree with the
/// header, or more than [`MAX_ENTRIES`] entries or groups.
pub fn parse(bytes: &[u8]) -> Result<Parsed, ProfileError> {
    parse_limited(bytes, MAX_ENTRIES)
}

/// [`parse`] with an explicit bound on entries and on groups.
///
/// # Errors
/// As [`parse`], with `max` in place of [`MAX_ENTRIES`].
pub fn parse_limited(bytes: &[u8], max: usize) -> Result<Parsed, ProfileError> {
    let text = std::str::from_utf8(bytes).map_err(|e| ProfileError(format!("manifest: {e}")))?;
    let mut header: Option<serde_json::Value> = None;
    let mut entries: Vec<Entry> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let bad = |e: &dyn std::fmt::Display| ProfileError(format!("manifest line {}: {e}", n + 1));
        let v: serde_json::Value = serde_json::from_str(line).map_err(|e| bad(&e))?;
        match (v["record"].as_str(), header.is_some()) {
            (Some("header"), false) => header = Some(v),
            (Some("entry"), true) => entries.push(serde_json::from_value(v).map_err(|e| bad(&e))?),
            (Some("group"), true) => groups.push(serde_json::from_value(v).map_err(|e| bad(&e))?),
            _ => return Err(bad(&"unexpected record")),
        }
        if entries.len() > max || groups.len() > max {
            return Err(bad(&format!("more than {max} entries or groups")));
        }
    }
    let h = header.ok_or_else(|| ProfileError("manifest has no header".into()))?;
    if h["schema"] != SCHEMA {
        return Err(ProfileError(format!("manifest schema must be {SCHEMA}")));
    }
    let count = |k: &str| h[k].as_u64().and_then(|n| usize::try_from(n).ok());
    if count("entries") != Some(entries.len()) || count("groups") != Some(groups.len()) {
        return Err(ProfileError(
            "manifest counts disagree with its header".into(),
        ));
    }
    let field = |k: &str| ProfileError(format!("manifest header has no {k}"));
    let text_field = |k: &str| h[k].as_str().map(str::to_owned).ok_or_else(|| field(k));
    let seed = h["seed"].as_u64().ok_or_else(|| field("seed"))?;
    let scale = h["scale"].as_f64().ok_or_else(|| field("scale"))?;
    let profile = ProfileId {
        source: text_field("profile_source")?,
        sha256: text_field("profile_sha256")?,
    };
    let delta_of = match &h["delta_of"] {
        serde_json::Value::Null => None,
        serde_json::Value::String(d) => Some(d.clone()),
        _ => return Err(field("delta_of as a string")),
    };
    Ok(Parsed {
        plan: Plan::new(seed, scale, profile, entries, groups),
        delta_of,
    })
}

/// The canonical delta manifest: a header naming the base manifest's digest
/// in `delta_of`, the added entries, then every expected group after the delta.
///
/// # Errors
/// Only if serialization fails.
pub fn render_delta(delta: &Plan, base_sha256: &str) -> Result<Vec<u8>, ProfileError> {
    render_with(delta, Some(base_sha256))
}

/// Lowercase hex sha256 of manifest bytes.
#[must_use]
pub fn digest(manifest: &[u8]) -> String {
    hex(&Sha256::digest(manifest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Profile;
    use crate::plan::plan;

    fn manifest(seed: u64, scale: f64) -> Vec<u8> {
        render(&plan(seed, scale, &Profile::default()).expect("plan")).expect("render")
    }

    fn header(m: &[u8]) -> serde_json::Value {
        let first = m.split(|&b| b == b'\n').next().expect("header line");
        serde_json::from_slice(first).expect("json")
    }

    #[test]
    fn same_seed_gives_the_same_digest() {
        assert_eq!(digest(&manifest(11, 0.001)), digest(&manifest(11, 0.001)));
        assert_ne!(digest(&manifest(11, 0.001)), digest(&manifest(12, 0.001)));
    }

    /// A seed must name the same tree forever: any change to the PRNG, the
    /// planner, the default profile or the manifest format breaks this pin and
    /// needs a new `SCHEMA` version.
    #[test]
    fn golden_digest_is_pinned() {
        assert_eq!(
            digest(&manifest(1, 0.0001)),
            "316f774fe70905f6047c40dfe8c82de26605441225e853ae7764796ae0eebdfe"
        );
    }

    #[test]
    fn lines_are_header_entries_then_groups() {
        let m = String::from_utf8(manifest(13, 0.001)).expect("utf-8");
        let records: Vec<String> = m
            .lines()
            .map(|l| {
                serde_json::from_str::<serde_json::Value>(l).expect("json line")["record"]
                    .to_string()
            })
            .collect();
        assert_eq!(records[0], "\"header\"");
        let first_group = records
            .iter()
            .position(|r| r == "\"group\"")
            .expect("some group");
        assert!(records[1..first_group].iter().all(|r| r == "\"entry\""));
        assert!(records[first_group..].iter().all(|r| r == "\"group\""));
        let header: serde_json::Value =
            serde_json::from_str(m.lines().next().expect("header")).expect("json");
        assert_eq!(header["schema"], SCHEMA);
        assert_eq!(header["entries"].as_u64(), Some(first_group as u64 - 1));
    }

    #[test]
    fn parse_round_trips_and_refuses_tampering() {
        let profile = Profile::default();
        let tree = plan(14, 0.001, &profile).expect("plan");
        let bytes = render(&tree).expect("render");
        let parsed = parse(&bytes).expect("parse");
        assert_eq!(parsed.plan, tree);
        assert_eq!(parsed.delta_of, None);
        assert_eq!(
            parsed.plan.profile().sha256,
            profile.digest().expect("digest")
        );
        let text = String::from_utf8(bytes).expect("utf-8");
        let dropped: String = text.lines().take(3).map(|l| format!("{l}\n")).collect();
        assert!(
            parse(dropped.as_bytes()).is_err(),
            "counts disagree with the header"
        );
        assert!(parse_limited(text.as_bytes(), 3).is_err(), "over the bound");
        let headless: String = text.lines().skip(1).map(|l| format!("{l}\n")).collect();
        assert!(parse(headless.as_bytes()).is_err(), "no header");
    }

    #[test]
    fn delta_header_names_its_base() {
        let profile = Profile::default();
        let tree = plan(15, 0.001, &profile).expect("plan");
        let bytes = render_delta(&tree, "abc").expect("render");
        let first = String::from_utf8(bytes).expect("utf-8");
        let header: serde_json::Value =
            serde_json::from_str(first.lines().next().expect("header")).expect("json");
        assert_eq!(header["delta_of"], "abc");
        let bytes = render_delta(&tree, "abc").expect("render");
        assert_eq!(
            parse(&bytes).expect("parse").delta_of.as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn profile_changes_the_digest() {
        let base = Profile::default();
        let other = Profile {
            nas_share: 0.5,
            ..Profile::default()
        };
        let a = render(&plan(1, 0.001, &base).expect("plan")).expect("render");
        let b = render(&plan(1, 0.001, &other).expect("plan")).expect("render");
        assert_ne!(digest(&a), digest(&b));
    }

    /// The header names the profile the plan was made from, whatever profile
    /// the caller has in hand when rendering.
    #[test]
    fn header_carries_the_plan_profile() {
        let other = Profile {
            nas_share: 0.5,
            ..Profile::default()
        };
        let tree = plan(1, 0.001, &other).expect("plan");
        let h = header(&render(&tree).expect("render"));
        assert_eq!(h["profile_source"], other.source.as_str());
        assert_eq!(
            h["profile_sha256"],
            other.digest().expect("digest").as_str()
        );
        assert_ne!(
            h["profile_sha256"],
            Profile::default().digest().expect("digest").as_str()
        );
        assert_eq!(tree.profile().sha256, other.digest().expect("digest"));
    }
}
