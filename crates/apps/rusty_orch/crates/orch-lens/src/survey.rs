//! The Survey lens's pure core (#1456, D275, D276, D281,
//! D~lel:1456:survey-line-ids-and-reply): seed claims for a task, one per
//! intent line and, with a `baseline`, a few that state what the base code
//! already does.
//!
//! [`lines`] enumerates the frozen intent's lines (D178's identity: the
//! text alone, as [`crate::untested::normal`] gives it). The prompt numbers them;
//! a reply ([`parse`]) names each line by number and never echoes its text.
//! [`plan`] turns a reply into ordinary claims: it adds the `tests` domain,
//! builds every ref itself (the brief artifact with a `line/<sha256>` or
//! `base/<path>` fragment), skips lines already covered, keeps at most
//! `max_claims` base claims and logs whatever it drops. Posting and reading
//! the board are the shell's job.

use std::collections::{BTreeMap, BTreeSet};

use rusty_bbp::claims::DOMAIN_CAP;
use rusty_bbp::record::FRAGMENT_CAP;
use rusty_bbp::{ArtId, ClaimBody, Ref, Sha256, Stakes};
use rusty_json::{Map, Value};

use crate::post::{Post, MAX_TEXT};
use crate::untested::normal;

/// The domain every Survey claim carries (D276).
pub const TESTS: &str = "tests";
/// Most files one base-behaviour claim may cite.
pub const MAX_FILES: usize = 4;
/// Most items one reply may hold in `lines` or in `base`, refused whole
/// past it.
pub const MAX_ITEMS: usize = 200;

const LINE: &str = "line/";
const BASE: &str = "base/";

/// The intent section a line came from: half of its coverage key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Always,
    Never,
    Examples,
    Targets,
}

impl Section {
    fn of(key: &str) -> Option<Self> {
        match key {
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            "examples" | "example" => Some(Self::Examples),
            "targets" => Some(Self::Targets),
            _ => None,
        }
    }

    /// The section's name in a coverage key.
    pub fn name(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Never => "never",
            Self::Examples => "examples",
            Self::Targets => "targets",
        }
    }
}

/// One intent line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// D178's line id: the normalized text.
    pub id: String,
    pub section: Section,
}

impl Line {
    /// Survey's coverage key, `<section>/<id>`: a line that moves section
    /// is a new key, so evidence never crosses sections. D178's own uses
    /// keep the bare `id`.
    pub fn key(&self) -> String {
        format!("{}/{}", self.section.name(), self.id)
    }

    /// The sha256 hex of the key, as [`line_of`] reads it back.
    pub fn hash(&self) -> String {
        Sha256::of(self.key().as_bytes()).hex()
    }

    /// The ref fragment that names this line: `line/<sha256 hex of the key>`.
    pub fn fragment(&self) -> String {
        format!("{LINE}{}", self.hash())
    }
}

/// The intent's lines in order, and the texts seen twice in one section
/// (kept once).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lines {
    pub lines: Vec<Line>,
    pub doubled: Vec<String>,
}

/// Enumerate the frozen intent's lines: each list item under `always`,
/// `never` and `examples` (or `example`), and each `key: value` entry under
/// `targets`. Blank and `#` comment lines are skipped.
///
/// # Errors
///
/// Any other line shape inside those blocks, a section key with an inline
/// value, the same text in two sections, or both `example` and `examples`,
/// quoting the line: the pass fails closed rather than seed a partial or
/// ambiguous line set.
pub fn lines(intent: &str) -> Result<Lines, String> {
    let mut out = Lines::default();
    let mut seen: BTreeMap<String, Section> = BTreeMap::new();
    let mut example_keys = BTreeSet::new();
    let mut section: Option<Section> = None;
    for raw in intent.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !raw.starts_with([' ', '\t']) {
            if let (Some(s), true) = (section, trimmed.starts_with('-')) {
                return Err(format!(
                    "intent line {trimmed:?} under {} is not indented; indent its items",
                    s.name()
                ));
            }
            section = top_level(trimmed)?;
            if section == Some(Section::Examples) {
                example_keys.insert(trimmed.trim_end_matches(':').trim().to_owned());
            }
            if example_keys.len() > 1 {
                return Err("the intent has both `example` and `examples`; use one".to_owned());
            }
            continue;
        }
        let Some(s) = section else { continue };
        let id = item(s, trimmed)
            .ok_or_else(|| format!("intent line {trimmed:?} is not a {s:?} item"))?;
        match seen.get(&id) {
            None => {
                seen.insert(id.clone(), s);
                out.lines.push(Line { id, section: s });
            }
            Some(&first) if first == s => out.doubled.push(id),
            Some(&first) => {
                return Err(format!(
                    "intent line {id:?} is under both {} and {}",
                    first.name(),
                    s.name()
                ))
            }
        }
    }
    Ok(out)
}

/// The section a top-level line opens, or `None` for any other key.
///
/// # Errors
///
/// A section key with anything after its colon (`always: [a]`, say): its
/// items would otherwise vanish from the line set, so it fails closed.
fn top_level(line: &str) -> Result<Option<Section>, String> {
    let Some((key, rest)) = line.split_once(':') else {
        return Ok(None);
    };
    match (Section::of(key.trim()), rest.trim().is_empty()) {
        (Some(s), true) => Ok(Some(s)),
        (Some(_), false) => Err(format!(
            "intent line {line:?} gives {:?} an inline value; list its items on their own lines",
            key.trim()
        )),
        (None, _) => Ok(None),
    }
}

/// The line id of one item inside a section block, if its shape fits.
fn item(section: Section, trimmed: &str) -> Option<String> {
    let id = normal(trimmed);
    let fits = match section {
        Section::Targets => !trimmed.starts_with('-') && target_entry(trimmed),
        _ => trimmed.starts_with("- "),
    };
    (fits && !id.is_empty()).then_some(id)
}

/// `key: value` with a non-empty key and value.
fn target_entry(line: &str) -> bool {
    line.split_once(':')
        .is_some_and(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
}

/// The hex line hash a ref names, if it is a `line/` fragment.
pub fn line_of(r: &Ref) -> Option<&str> {
    match r {
        Ref::Art {
            fragment: Some(f), ..
        } => f.strip_prefix(LINE),
        _ => None,
    }
}

/// Is `r` a base-behaviour file ref (`base/<path>`)?
pub fn is_base(r: &Ref) -> bool {
    matches!(r, Ref::Art { fragment: Some(f), .. } if f.starts_with(BASE))
}

/// The part of a claim both sorts share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub text: String,
    pub domain: String,
    pub stakes: Stakes,
    pub reversible: bool,
}

/// One intent-line claim as the reply gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineClaim {
    /// 1-based, as the prompt numbers the lines.
    pub line: usize,
    pub shape: Shape,
}

/// One base-behaviour claim as the reply gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseClaim {
    pub shape: Shape,
    /// 1 to [`MAX_FILES`] repo-relative paths it was read from.
    pub files: Vec<String>,
}

/// A checked Survey reply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    pub lines: Vec<LineClaim>,
    pub base: Vec<BaseClaim>,
}

/// The reply protocol in words, for the Survey prompt. Its example parses.
pub fn protocol(base: bool) -> String {
    let base_rule = match base {
        true => format!(
            "\"base\": one item per observable behaviour of the base code, each {{\"text\", \"domain\", \"stakes\", \"reversible\", \"files\": [1 to {MAX_FILES} repo-relative paths you read it from]}}."
        ),
        false => "\"base\": [] (this task has no base code).".to_owned(),
    };
    format!(
        "Reply with exactly one JSON object and nothing else: {{\"lines\": [...], \"base\": [...]}}.\n\
\"lines\": one item per numbered intent line, each {{\"line\": its number, \"text\", \"domain\", \"stakes\", \"reversible\"}}.\n\
{base_rule}\n\
\"text\" is the behaviour stated so a test can check it, 1 to {MAX_TEXT} characters. \
\"domain\" is one name of 1 to {DOMAIN_CAP} characters from a-z, 0-9, _ and -. \
\"stakes\" is \"low\", \"medium\" or \"high\"; \"reversible\" is true or false. No other fields.\n\
Example: {EXAMPLE}\n"
    )
}

const EXAMPLE: &str = r#"{"lines": [{"line": 1, "text": "A file is never moved until the user confirms its group.", "domain": "safety", "stakes": "high", "reversible": true}], "base": []}"#;

/// Parse and check one reply against `count` numbered lines. Tolerates one
/// ``` fence around the object.
///
/// # Errors
///
/// A message naming the first offending item and field; the reply is
/// refused whole.
pub fn parse(text: &str, count: usize) -> Result<Reply, String> {
    let v = Value::parse(orch_cli::unfence(text)).map_err(|e| format!("reply is not JSON: {e}"))?;
    let top = v.as_object().ok_or("reply is not an object")?;
    only(top, &["lines", "base"], "reply")?;
    let lines = items(top, "lines")?
        .iter()
        .enumerate()
        .map(|(i, v)| line_claim(v, count).map_err(|e| format!("lines[{i}]: {e}")))
        .collect::<Result<_, _>>()?;
    let base = items(top, "base")?
        .iter()
        .enumerate()
        .map(|(i, v)| base_claim(v).map_err(|e| format!("base[{i}]: {e}")))
        .collect::<Result<_, _>>()?;
    Ok(Reply { lines, base })
}

fn items<'a>(m: &'a Map, k: &str) -> Result<&'a Vec<Value>, String> {
    let a = m
        .get(k)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("reply has no {k:?} array"))?;
    if a.len() > MAX_ITEMS {
        return Err(format!(
            "{k}: {} items exceeds the cap of {MAX_ITEMS}",
            a.len()
        ));
    }
    Ok(a)
}

fn line_claim(v: &Value, count: usize) -> Result<LineClaim, String> {
    let m = v.as_object().ok_or("object required")?;
    only(
        m,
        &["line", "text", "domain", "stakes", "reversible"],
        "item",
    )?;
    let line = m
        .get("line")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (1..=count).contains(n))
        .ok_or_else(|| format!("line: a number from 1 to {count} required"))?;
    Ok(LineClaim {
        line,
        shape: shape(m)?,
    })
}

fn base_claim(v: &Value) -> Result<BaseClaim, String> {
    let m = v.as_object().ok_or("object required")?;
    only(
        m,
        &["text", "domain", "stakes", "reversible", "files"],
        "item",
    )?;
    let files = m
        .get("files")
        .and_then(Value::as_array)
        .ok_or("files: array required")?
        .iter()
        .map(|f| {
            f.as_str()
                .map(str::to_owned)
                .ok_or("files: strings required")
        })
        .collect::<Result<Vec<_>, _>>()?;
    if files.is_empty() || files.len() > MAX_FILES {
        return Err(format!("files: 1 to {MAX_FILES} required"));
    }
    Ok(BaseClaim {
        shape: shape(m)?,
        files,
    })
}

fn shape(m: &Map) -> Result<Shape, String> {
    let text = m
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty() && t.chars().count() <= MAX_TEXT)
        .ok_or_else(|| format!("text: 1 to {MAX_TEXT} characters required"))?;
    let domain = m
        .get("domain")
        .and_then(Value::as_str)
        .filter(|d| crate::post::domain_ok(d))
        .ok_or_else(|| format!("domain: 1 to {DOMAIN_CAP} bytes of [a-z0-9_-] required"))?;
    let stakes = m
        .get("stakes")
        .and_then(Value::as_str)
        .ok_or_else(|| "stakes: string required".to_owned())
        .and_then(crate::post::stakes)?;
    let reversible = m
        .get("reversible")
        .and_then(Value::as_bool)
        .ok_or("reversible: true or false required")?;
    Ok(Shape {
        text: text.to_owned(),
        domain: domain.to_owned(),
        stakes,
        reversible,
    })
}

fn only(m: &Map, keys: &[&str], what: &str) -> Result<(), String> {
    match m.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("{what} has unknown field {k:?}")),
        None => Ok(()),
    }
}

/// What [`plan`] reads besides the reply.
#[derive(Debug, Clone, Copy)]
pub struct Task<'a> {
    /// The current brief artifact, which every ref names.
    pub brief: ArtId,
    pub lines: &'a [Line],
    /// Line hashes ([`Line::hash`], as [`line_of`] reads them) already
    /// on a Survey claim in this task, in any state.
    pub covered: &'a BTreeSet<String>,
    /// The task has a `baseline` and no base-behaviour claim yet.
    pub base_due: bool,
    pub max_claims: usize,
}

/// The claims to post, in reply order, and what was dropped and why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub posts: Vec<Post>,
    pub log: Vec<String>,
}

/// Turn a checked reply into claims. `exists` says whether a path exists
/// at `baseline`.
pub fn plan(reply: &Reply, task: Task, exists: &dyn Fn(&str) -> bool) -> Plan {
    let mut out = Plan::default();
    let mut posted = BTreeSet::new();
    for c in &reply.lines {
        let Some(line) = task.lines.get(c.line - 1) else {
            out.log.push(format!("line {}: no such line", c.line));
            continue;
        };
        if task.covered.contains(&line.hash()) {
            out.log.push(format!("line {}: already surveyed", c.line));
            continue;
        }
        if !posted.insert(c.line) {
            out.log
                .push(format!("line {}: doubled; first kept", c.line));
            continue;
        }
        let refs = vec![Ref::Art {
            id: task.brief,
            fragment: Some(line.fragment()),
        }];
        out.posts.push(claim(&c.shape, refs));
    }
    for n in (1..=task.lines.len()).filter(|n| !posted.contains(n)) {
        if !task.covered.contains(&task.lines[n - 1].hash()) {
            out.log
                .push(format!("line {n}: missing; the next run fills it"));
        }
    }
    base(reply, task, exists, &mut out);
    out
}

fn base(reply: &Reply, task: Task, exists: &dyn Fn(&str) -> bool, out: &mut Plan) {
    if !task.base_due {
        if !reply.base.is_empty() {
            out.log.push(format!(
                "base: {} claims not due; dropped",
                reply.base.len()
            ));
        }
        return;
    }
    let mut kept = 0;
    for (i, c) in reply.base.iter().enumerate() {
        if kept == task.max_claims {
            out.log.push(format!(
                "base[{i}]: over max_claims {}; dropped",
                task.max_claims
            ));
            continue;
        }
        let mut refs = vec![Ref::art(task.brief)];
        for f in &c.files {
            match file_fragment(f, exists) {
                Ok(fragment) => refs.push(Ref::Art {
                    id: task.brief,
                    fragment: Some(fragment),
                }),
                Err(why) => out
                    .log
                    .push(format!("base[{i}]: file {f:?} {why}; dropped")),
            }
        }
        if refs.len() == 1 {
            out.log.push(format!("base[{i}]: no valid file; dropped"));
            continue;
        }
        out.posts.push(claim(&c.shape, refs));
        kept += 1;
    }
}

/// `base/<path>` for a clean repo-relative path that exists at `baseline`
/// and fits the fragment cap.
fn file_fragment(path: &str, exists: &dyn Fn(&str) -> bool) -> Result<String, &'static str> {
    let clean = !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..");
    if !clean {
        return Err("is not a clean relative path");
    }
    let fragment = format!("{BASE}{path}");
    if fragment.len() > FRAGMENT_CAP {
        return Err("is too long for a ref");
    }
    if !exists(path) {
        return Err("is not at the baseline");
    }
    Ok(fragment)
}

fn claim(s: &Shape, refs: Vec<Ref>) -> Post {
    let mut domains = vec![TESTS.to_owned()];
    if s.domain != TESTS {
        domains.push(s.domain.clone());
    }
    Post::Claim {
        body: ClaimBody {
            text: s.text.clone(),
            domains,
            deps: vec![],
            answers: None,
            supersedes: None,
            stakes: s.stakes,
            reversible: s.reversible,
        },
        refs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTENT: &str = "id: dedup-manager\ngoal: find duplicates\ntargets:\n  first_full_scan: at most 30 minutes per TB\n  ui_responsive_during_scan: true\nalways:\n  - nothing moves until Nano confirms\n  # a comment\n  - nothing moves until Nano confirms\n\nnever:\n  - lose the last copy of any file\nexamples:\n  - same name, different bytes -> not a duplicate\ntaste: pending\n";

    fn ids(l: &Lines) -> Vec<&str> {
        l.lines.iter().map(|l| l.id.as_str()).collect()
    }

    #[test]
    fn lines_are_list_items_and_target_entries_in_order() {
        let l = lines(INTENT).unwrap();
        assert_eq!(
            ids(&l),
            [
                "first_full_scan: at most 30 minutes per TB",
                "ui_responsive_during_scan: true",
                "nothing moves until Nano confirms",
                "lose the last copy of any file",
                "same name, different bytes -> not a duplicate",
            ]
        );
        assert_eq!(l.lines[0].section, Section::Targets);
        assert_eq!(l.lines[4].section, Section::Examples);
        assert_eq!(l.doubled, ["nothing moves until Nano confirms"]);
    }

    #[test]
    fn example_is_accepted_for_examples() {
        let l = lines("example:\n  - a -> b\n").unwrap();
        assert_eq!(l.lines[0].section, Section::Examples);
    }

    #[test]
    fn other_shapes_in_a_block_fail_closed() {
        for (intent, bad) in [
            ("always:\n  nothing moves\n", "nothing moves"),
            ("always:\n  -\n", "-"),
            ("never:\n    continued text\n", "continued text"),
            ("targets:\n  - a list item\n", "- a list item"),
            ("targets:\n  nested:\n", "nested:"),
        ] {
            let e = lines(intent).unwrap_err();
            assert!(e.contains(bad), "{bad:?} not in {e:?}");
        }
    }

    #[test]
    fn a_section_with_an_inline_value_fails_closed() {
        for intent in [
            "always: never lose a copy\n",
            "never: [follow links]\n",
            "examples: []\n",
            "targets: {p95: 2s}\n",
            "goal: x\nalways :  - a\n",
        ] {
            let e = lines(intent).unwrap_err();
            assert!(e.contains("inline value"), "{intent:?}: {e:?}");
        }
        assert!(lines("goal: keep: it\nalways:\n  - a\n").is_ok());
    }

    #[test]
    fn the_same_text_in_two_sections_fails_closed() {
        let e = lines("always:\n  - keep a copy\nnever:\n  - keep a copy\n").unwrap_err();
        assert_eq!(
            e,
            "intent line \"keep a copy\" is under both always and never"
        );
        let e = lines("example:\n  - a -> b\nexamples:\n  - c -> d\n").unwrap_err();
        assert!(e.contains("both `example` and `examples`"), "{e}");
        assert!(lines("examples:\n  - a -> b\nexamples:\n  - c -> d\n").is_ok());
    }

    #[test]
    fn an_unindented_item_under_a_section_fails_closed() {
        let e = lines("always:\n- keep a copy\nnever:\n  - keep a copy\n").unwrap_err();
        assert!(e.contains("is not indented"), "{e}");
        assert!(lines("goal: x\n- loose item\nalways:\n  - a\n").is_ok());
    }

    #[test]
    fn the_coverage_key_carries_the_section() {
        let always = &lines("always:\n  - keep a copy\n").unwrap().lines[0];
        let never = &lines("never:\n  - keep a copy\n").unwrap().lines[0];
        assert_eq!(always.id, never.id, "D178's id is the text alone");
        assert_eq!(always.key(), "always/keep a copy");
        assert_ne!(always.fragment(), never.fragment());
    }

    #[test]
    fn lines_outside_the_four_blocks_are_ignored() {
        let l =
            lines("goal: x\ninterface:\n  - one engine\nreversibility:\n  irreversible: purging\n")
                .unwrap();
        assert_eq!(l, Lines::default());
    }

    #[test]
    fn the_fragment_is_the_line_ids_hash_and_fits_the_cap() {
        let line = Line {
            id: "lose the last copy of any file".to_owned(),
            section: Section::Never,
        };
        let f = line.fragment();
        assert_eq!(f.len(), 69);
        assert!(f.len() <= FRAGMENT_CAP);
        let r = Ref::Art {
            id: ArtId(3),
            fragment: Some(f.clone()),
        };
        assert_eq!(line_of(&r), Some(&f[5..]));
        assert_eq!(line_of(&Ref::art(ArtId(3))), None);
        assert!(!is_base(&r));
        let b = Ref::Art {
            id: ArtId(3),
            fragment: Some("base/src/a.rs".to_owned()),
        };
        assert!(is_base(&b));
        assert_eq!(line_of(&b), None);
    }

    fn item(line: usize, domain: &str) -> String {
        format!(
            r#"{{"line": {line}, "text": "t{line}", "domain": "{domain}", "stakes": "low", "reversible": true}}"#
        )
    }

    fn base_item(files: &str) -> String {
        format!(
            r#"{{"text": "b", "domain": "scan", "stakes": "medium", "reversible": false, "files": [{files}]}}"#
        )
    }

    #[test]
    fn the_protocol_example_parses() {
        let text = protocol(false);
        let example = text.split("Example: ").nth(1).unwrap().trim();
        assert_eq!(parse(example, 1).unwrap().lines.len(), 1);
        assert!(protocol(true).contains("\"files\""));
    }

    #[test]
    fn parse_reads_both_sorts() {
        let text = format!(
            "```json\n{{\"lines\": [{}], \"base\": [{}]}}\n```",
            item(2, "safety"),
            base_item(r#""src/scan.rs""#)
        );
        let r = parse(&text, 2).unwrap();
        assert_eq!(r.lines[0].line, 2);
        assert_eq!(r.lines[0].shape.domain, "safety");
        assert_eq!(r.base[0].files, ["src/scan.rs"]);
        assert_eq!(r.base[0].shape.stakes, Stakes::Medium);
        assert!(!r.base[0].shape.reversible);
    }

    #[test]
    fn parse_refusals_name_the_item_and_field() {
        let long = "x".repeat(MAX_TEXT + 1);
        let too_many = (0..=MAX_ITEMS)
            .map(|_| item(1, "a"))
            .collect::<Vec<_>>()
            .join(",");
        for (text, expected) in [
            ("nope".to_owned(), "not JSON"),
            ("[]".to_owned(), "not an object"),
            (r#"{"lines": []}"#.to_owned(), "no \"base\" array"),
            (r#"{"lines": [], "base": [], "x": 1}"#.to_owned(), "unknown field \"x\""),
            (format!(r#"{{"lines": [{}], "base": []}}"#, item(0, "a")), "lines[0]: line: a number from 1 to 3"),
            (format!(r#"{{"lines": [{}], "base": []}}"#, item(4, "a")), "lines[0]: line"),
            (format!(r#"{{"lines": [{}], "base": []}}"#, item(1, "Bad")), "lines[0]: domain"),
            (
                r#"{"lines": [{"line": 1, "text": "", "domain": "a", "stakes": "low", "reversible": true}], "base": []}"#.to_owned(),
                "lines[0]: text",
            ),
            (
                format!(r#"{{"lines": [{{"line": 1, "text": "{long}", "domain": "a", "stakes": "low", "reversible": true}}], "base": []}}"#),
                "lines[0]: text: 1 to 500",
            ),
            (
                r#"{"lines": [{"line": 1, "text": "t", "domain": "a", "stakes": "huge", "reversible": true}], "base": []}"#.to_owned(),
                "stakes \"huge\"",
            ),
            (
                r#"{"lines": [{"line": 1, "text": "t", "domain": "a", "stakes": "low"}], "base": []}"#.to_owned(),
                "reversible",
            ),
            (
                r#"{"lines": [{"line": 1, "text": "t", "domain": "a", "stakes": "low", "reversible": true, "refs": []}], "base": []}"#.to_owned(),
                "item has unknown field \"refs\"",
            ),
            (format!(r#"{{"lines": [], "base": [{}]}}"#, base_item("")), "base[0]: files: 1 to 4"),
            (format!(r#"{{"lines": [], "base": [{}]}}"#, base_item(r#""a","b","c","d","e""#)), "files: 1 to 4"),
            (format!(r#"{{"lines": [], "base": [{}]}}"#, base_item("3")), "files: strings"),
            (format!(r#"{{"lines": [{too_many}], "base": []}}"#), "exceeds the cap"),
        ] {
            let e = parse(&text, 3).unwrap_err();
            assert!(e.contains(expected), "{expected:?} not in {e:?}");
        }
    }

    fn task_lines() -> Vec<Line> {
        lines(INTENT).unwrap().lines
    }

    fn reply(lines: &[(usize, &str)], base: Vec<BaseClaim>) -> Reply {
        Reply {
            lines: lines
                .iter()
                .map(|(n, d)| LineClaim {
                    line: *n,
                    shape: Shape {
                        text: format!("t{n}"),
                        domain: (*d).to_owned(),
                        stakes: Stakes::Low,
                        reversible: true,
                    },
                })
                .collect(),
            base,
        }
    }

    fn base_claim_of(files: &[&str]) -> BaseClaim {
        BaseClaim {
            shape: Shape {
                text: "b".to_owned(),
                domain: "scan".to_owned(),
                stakes: Stakes::Medium,
                reversible: true,
            },
            files: files.iter().map(|f| (*f).to_owned()).collect(),
        }
    }

    fn task<'a>(lines: &'a [Line], covered: &'a BTreeSet<String>, base_due: bool) -> Task<'a> {
        Task {
            brief: ArtId(9),
            lines,
            covered,
            base_due,
            max_claims: 2,
        }
    }

    fn body(p: &Post) -> (&ClaimBody, &[Ref]) {
        match p {
            Post::Claim { body, refs } => (body, refs),
            Post::Evidence { .. } => panic!("a claim"),
        }
    }

    #[test]
    fn each_line_claim_gets_tests_and_a_line_ref() {
        let lines = task_lines();
        let none = BTreeSet::new();
        let r = reply(
            &[
                (1, "perf"),
                (2, "tests"),
                (3, "safety"),
                (4, "safety"),
                (5, "scan"),
            ],
            vec![],
        );
        let p = plan(&r, task(&lines, &none, false), &|_| true);
        assert!(p.log.is_empty(), "{:?}", p.log);
        assert_eq!(p.posts.len(), 5);
        let (b, refs) = body(&p.posts[0]);
        assert_eq!(b.domains, ["tests", "perf"]);
        assert_eq!(b.answers, None);
        assert_eq!(
            refs,
            [Ref::Art {
                id: ArtId(9),
                fragment: Some(lines[0].fragment())
            }]
        );
        assert_eq!(body(&p.posts[1]).0.domains, ["tests"], "no doubled domain");
    }

    #[test]
    fn covered_doubled_and_missing_lines_are_logged_not_posted() {
        let lines = task_lines();
        let covered: BTreeSet<String> = [lines[0].hash()].into();
        let r = reply(&[(1, "a"), (2, "a"), (2, "b")], vec![]);
        let p = plan(&r, task(&lines, &covered, false), &|_| true);
        assert_eq!(p.posts.len(), 1);
        assert_eq!(body(&p.posts[0]).0.domains, ["tests", "a"], "first kept");
        assert_eq!(
            p.log,
            [
                "line 1: already surveyed",
                "line 2: doubled; first kept",
                "line 3: missing; the next run fills it",
                "line 4: missing; the next run fills it",
                "line 5: missing; the next run fills it",
            ]
        );
    }

    #[test]
    fn base_claims_wait_for_a_baseline_and_none_yet() {
        let lines = task_lines();
        let all: BTreeSet<String> = lines.iter().map(|l| l.hash()).collect();
        let r = reply(&[], vec![base_claim_of(&["src/a.rs"])]);
        let p = plan(&r, task(&lines, &all, false), &|_| true);
        assert!(p.posts.is_empty());
        assert_eq!(p.log, ["base: 1 claims not due; dropped"]);
    }

    #[test]
    fn base_claims_cite_their_files_and_are_capped() {
        let lines = task_lines();
        let all: BTreeSet<String> = lines.iter().map(|l| l.hash()).collect();
        let long = format!("src/{}.rs", "x".repeat(FRAGMENT_CAP));
        let r = reply(
            &[],
            vec![
                base_claim_of(&["src/a.rs", "src/gone.rs"]),
                base_claim_of(&["../etc/passwd", "/abs", "src//b.rs", &long]),
                base_claim_of(&["src/b.rs"]),
                base_claim_of(&["src/c.rs"]),
            ],
        );
        let p = plan(&r, task(&lines, &all, true), &|f| f != "src/gone.rs");
        assert_eq!(p.posts.len(), 2);
        let (b, refs) = body(&p.posts[0]);
        assert_eq!(b.domains, ["tests", "scan"]);
        assert_eq!(
            refs,
            [
                Ref::art(ArtId(9)),
                Ref::Art {
                    id: ArtId(9),
                    fragment: Some("base/src/a.rs".to_owned())
                }
            ]
        );
        assert_eq!(
            p.log,
            [
                "base[0]: file \"src/gone.rs\" is not at the baseline; dropped".to_owned(),
                "base[1]: file \"../etc/passwd\" is not a clean relative path; dropped".to_owned(),
                "base[1]: file \"/abs\" is not a clean relative path; dropped".to_owned(),
                "base[1]: file \"src//b.rs\" is not a clean relative path; dropped".to_owned(),
                format!("base[1]: file {long:?} is too long for a ref; dropped"),
                "base[1]: no valid file; dropped".to_owned(),
                "base[3]: over max_claims 2; dropped".to_owned(),
            ]
        );
    }
}
