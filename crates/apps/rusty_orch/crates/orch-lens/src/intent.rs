//! The Intent lens's pure core (#1456, D301): suggest which claims and
//! domains a draft intent revision affects, as a `bbp human … intent`
//! line Nano runs or edits. Nothing here posts; `intent_revised` stays a
//! human operation (D59).
//!
//! [`body`] shows the current brief, the draft and the task's claims;
//! [`parse`] checks the reply `{"claims": [ids], "domains": [names]}`
//! against what was shown, dropping and noting anything else; [`command`]
//! prints the line.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use rusty_bbp::claims::DOMAIN_CAP;
use rusty_bbp::MsgId;
use rusty_json::{Map, Value};

use crate::post::domain_ok;

/// One claim as the Intent lens is shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub id: MsgId,
    pub text: String,
    pub domains: Vec<String>,
}

/// The lens's suggestion, checked against what it was shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggestion {
    /// Ascending, each one a shown claim.
    pub claims: Vec<MsgId>,
    /// Sorted, each one a domain some shown claim carries.
    pub domains: Vec<String>,
    /// What the reply named that was not shown, for the operator.
    pub dropped: Vec<String>,
}

/// The question: both briefs and every shown claim, then the reply rule.
pub fn body(current: &str, draft: &str, claims: &[Shown]) -> String {
    let mut out = format!("# Current intent\n{current}\n\n# Draft revision\n{draft}\n\n# Claims\n");
    for c in claims {
        let _ = writeln!(out, "{} [{}] {}", c.id.0, c.domains.join(", "), c.text);
    }
    if claims.is_empty() {
        out.push_str("(none)\n");
    }
    let _ = write!(
        out,
        "\nWhich claims does the revision change the truth of, and which domains does it touch? \
Reply with exactly one JSON object and nothing else: {{\"claims\": [claim numbers from the list], \
\"domains\": [domain names from the list, 1 to {DOMAIN_CAP} characters of a-z, 0-9, _ and -]}}. \
Name only what the revision changes; an empty list in both means you see nothing affected.\n"
    );
    out
}

/// Parse and check one reply. Tolerates one ``` fence around the object.
///
/// # Errors
///
/// A reply that is not the object, or whose lists are not numbers and
/// strings.
pub fn parse(text: &str, shown: &[Shown]) -> Result<Suggestion, String> {
    let v = Value::parse(orch_cli::unfence(text)).map_err(|e| format!("reply is not JSON: {e}"))?;
    let m: &Map = v.as_object().ok_or("reply is not an object")?;
    if let Some(k) = m
        .keys()
        .find(|k| !["claims", "domains"].contains(&k.as_str()))
    {
        return Err(format!("reply has unknown field {k:?}"));
    }
    let list = |k: &str| {
        m.get(k)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("reply has no {k:?} array"))
    };
    let ids: BTreeSet<MsgId> = shown.iter().map(|c| c.id).collect();
    let known: BTreeSet<&str> = shown
        .iter()
        .flat_map(|c| c.domains.iter().map(String::as_str))
        .collect();
    let mut out = Suggestion::default();
    let mut claims = BTreeSet::new();
    for v in list("claims")? {
        let n = v.as_u64().ok_or("claims: numbers required")?;
        match ids.contains(&MsgId(n)) {
            true => {
                claims.insert(MsgId(n));
            }
            false => out.dropped.push(format!("claim {n} was not shown")),
        }
    }
    let mut domains = BTreeSet::new();
    for v in list("domains")? {
        let d = v.as_str().ok_or("domains: strings required")?;
        match domain_ok(d) && known.contains(d) {
            true => {
                domains.insert(d.to_owned());
            }
            false => out
                .dropped
                .push(format!("domain {d:?} is on no shown claim")),
        }
    }
    out.claims = claims.into_iter().collect();
    out.domains = domains.into_iter().collect();
    Ok(out)
}

/// The suggested command. With no claim and no domain, it says so on a
/// `#` line first: `intent FILE` with no list reopens every claim.
pub fn command(dir: &str, task: &str, draft: &str, s: &Suggestion) -> String {
    let mut line = format!(
        "bbp human --dir {} --task {} intent {}",
        quote(dir),
        quote(task),
        quote(draft)
    );
    if !s.claims.is_empty() {
        let ids: Vec<String> = s.claims.iter().map(|c| format!("msg:{}", c.0)).collect();
        let _ = write!(line, " claims={}", ids.join(","));
    }
    if !s.domains.is_empty() {
        let _ = write!(line, " domains={}", s.domains.join(","));
    }
    match s.claims.is_empty() && s.domains.is_empty() {
        true => format!(
            "# the Intent lens saw no claim or domain affected; with no list, BBP reopens every claim\n{line}\n"
        ),
        false => format!("{line}\n"),
    }
}

/// `s` as one POSIX shell word: bare when it is only safe characters,
/// else single-quoted.
fn quote(s: &str) -> String {
    let safe = !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-:@%+=,".contains(&b));
    match safe {
        true => s.to_owned(),
        false => format!("'{}'", s.replace('\'', r"'\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown() -> Vec<Shown> {
        vec![
            Shown {
                id: MsgId(4),
                text: "Quarantine keeps every copy".to_owned(),
                domains: vec!["tests".to_owned(), "storage".to_owned()],
            },
            Shown {
                id: MsgId(9),
                text: "Scan follows no links".to_owned(),
                domains: vec!["scan".to_owned()],
            },
        ]
    }

    #[test]
    fn the_body_shows_both_briefs_and_each_claim() {
        let b = body("always: a", "always: b", &shown());
        assert!(b.contains("# Current intent\nalways: a"));
        assert!(b.contains("# Draft revision\nalways: b"));
        assert!(b.contains("4 [tests, storage] Quarantine keeps every copy"));
        assert!(b.contains("{\"claims\""));
        assert!(body("a", "b", &[]).contains("(none)"));
    }

    #[test]
    fn parse_keeps_what_was_shown_and_notes_the_rest() {
        let s = parse(
            "```json\n{\"claims\": [9, 4, 9, 77], \"domains\": [\"storage\", \"gui\", \"Bad\"]}\n```",
            &shown(),
        )
        .unwrap();
        assert_eq!(s.claims, [MsgId(4), MsgId(9)]);
        assert_eq!(s.domains, ["storage"]);
        assert_eq!(
            s.dropped,
            [
                "claim 77 was not shown",
                "domain \"gui\" is on no shown claim",
                "domain \"Bad\" is on no shown claim"
            ]
        );
    }

    #[test]
    fn parse_refusals_name_the_field() {
        for (text, expected) in [
            ("nope", "not JSON"),
            ("[]", "not an object"),
            (r#"{"claims": []}"#, "no \"domains\" array"),
            (
                r#"{"claims": [], "domains": [], "why": 1}"#,
                "unknown field \"why\"",
            ),
            (r#"{"claims": ["4"], "domains": []}"#, "claims: numbers"),
            (r#"{"claims": [], "domains": [3]}"#, "domains: strings"),
        ] {
            let e = parse(text, &shown()).unwrap_err();
            assert!(e.contains(expected), "{expected:?} not in {e:?}");
        }
    }

    #[test]
    fn the_command_is_the_hosts_intent_line() {
        let s = Suggestion {
            claims: vec![MsgId(4), MsgId(9)],
            domains: vec!["storage".to_owned()],
            dropped: vec![],
        };
        assert_eq!(
            command("/srv/lel/bbp", "dedup", "intent v2.md", &s),
            "bbp human --dir /srv/lel/bbp --task dedup intent 'intent v2.md' claims=msg:4,msg:9 domains=storage\n"
        );
        let domains_only = Suggestion {
            domains: vec!["scan".to_owned()],
            ..Suggestion::default()
        };
        assert_eq!(
            command("d", "t", "f", &domains_only),
            "bbp human --dir d --task t intent f domains=scan\n"
        );
        let none = command("d", "t", "it's", &Suggestion::default());
        assert!(none.starts_with("# the Intent lens saw no claim"), "{none}");
        assert!(none.ends_with("intent 'it'\\''s'\n"), "{none}");
    }
}
