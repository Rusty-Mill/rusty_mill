//! `archive-export ID` (C84, card #1570, rusty_term D452): one archived
//! run as the arguments of a remind-me `auto_capture`, on one JSON line,
//! for an agent to post. The mux never writes to remind-me itself.
//!
//! Pure: [`capture`] reads the text of `archive-show`. A record marked
//! `sensitive: yes` exports its header only, never its transcript (D339).

use rusty_json::{Map, Value};

/// The most transcript bytes a capture carries: remind-me takes at most
/// 500,000 characters of dialog. A longer transcript keeps its end, the
/// run's last output, and says so in the metadata.
pub(crate) const MAX_DIALOG: usize = 500_000;

/// The header fields copied into the capture's metadata, in order.
const FIELDS: [&str; 10] = [
    "id",
    "when",
    "exit",
    "sensitive",
    "card",
    "label",
    "why",
    "by",
    "block",
    "program",
];

/// The capture for record `text` (an `archive-show` reply), or why it is
/// not a record.
pub(crate) fn capture(text: &str) -> Result<Value, String> {
    let (head, transcript) = text.split_once("\n\n").ok_or("the record has no header")?;
    let header = Header(head.lines().filter_map(|l| l.split_once(": ")).collect());
    let get = |name: &str| header.get(name);
    let id = get("id");
    if id.is_empty() {
        return Err("the record names no id".into());
    }
    let sensitive = get("sensitive") == "yes";
    let card = get("card");
    let mut meta = Map::new();
    for name in FIELDS {
        let value = get(name);
        meta.insert(format!("archive_{name}"), Value::from(value));
    }
    meta.insert("archive_sensitive".into(), Value::Bool(sensitive));
    if let Some(at) = get("when").parse().ok().map(rfc3339) {
        meta.insert("occurred_at".into(), Value::from(at));
    }
    let (dialog, cut) = match sensitive {
        // The header is the dialog: the transcript never leaves the box.
        true => (head.to_owned(), false),
        false => tail(transcript, MAX_DIALOG),
    };
    meta.insert("transcript_cut".into(), Value::Bool(cut));
    let mut out = Map::new();
    out.insert("title".into(), Value::from(title(id, card)));
    out.insert(
        "summary".into(),
        Value::from(summary(&header, sensitive, cut)),
    );
    out.insert("conversation".into(), Value::from(nonempty(dialog)));
    out.insert("tags".into(), Value::Array(tags(card, get("label"))));
    out.insert("metadata".into(), Value::Object(meta));
    Ok(Value::Object(out))
}

/// A record's `name: value` header lines.
struct Header<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Header<'a> {
    /// The value of `name`, empty when the record has none.
    fn get(&self, name: &str) -> &'a str {
        self.0
            .iter()
            .find(|(n, _)| *n == name)
            .map_or("", |(_, v)| v)
    }
}

fn title(id: &str, card: &str) -> String {
    match card.is_empty() {
        true => format!("Archived agent run {id}"),
        false => format!("Archived agent run {id} (card {card})"),
    }
}

/// One self-contained paragraph, with the archive time as a date.
fn summary(header: &Header<'_>, sensitive: bool, cut: bool) -> String {
    let get = |name: &str| header.get(name);
    let when = get("when")
        .parse()
        .map_or_else(|_| "an unknown time".to_owned(), rfc3339);
    let or = |v: &str, none: &str| {
        if v.is_empty() {
            none.to_owned()
        } else {
            v.to_owned()
        }
    };
    let mut text = format!(
        "Agent run archived from the mux at {when}: card {}, program {}, ended {}, label {}, archived by {}. Why: {}.",
        or(get("card"), "none"),
        or(get("program"), "unknown"),
        or(get("exit"), "unknown"),
        or(get("label"), "none"),
        or(get("by"), "unknown"),
        or(get("why"), "not given"),
    );
    if sensitive {
        text.push_str(" The transcript is left out: the archive marked it sensitive.");
    } else if cut {
        text.push_str(" The transcript is cut to its last 500,000 bytes.");
    }
    text
}

fn tags(card: &str, label: &str) -> Vec<Value> {
    let mut tags = vec![Value::from("rusty_mux"), Value::from("agent-run")];
    if !card.is_empty() {
        tags.push(Value::from(format!("card-{card}")));
    }
    if !label.is_empty() {
        tags.push(Value::from(format!("label-{label}")));
    }
    tags
}

/// remind-me refuses an empty dialog.
fn nonempty(dialog: String) -> String {
    match dialog.trim().is_empty() {
        true => "(no output)".to_owned(),
        false => dialog,
    }
}

/// The last `max` bytes of `text`, starting on a character, and whether
/// any were left out.
fn tail(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_owned(), false);
    }
    let mut at = text.len() - max;
    while !text.is_char_boundary(at) {
        at += 1;
    }
    (text[at..].to_owned(), true)
}

/// Unix seconds as `YYYY-MM-DDTHH:MM:SSZ` (proleptic Gregorian, UTC).
fn rfc3339(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 as a date (Hinnant's `civil_from_days`).
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: &str = "id: 001764864000-abcd1234\nwhen: 1764864000\nexit: code:1\nsensitive: no\ncard: lel/7/1\nlabel: failed\nwhy: orch builder: no candidate\nby: uid:1000\nblock: b\nprogram: lel-jail\n\nhello\nworld\n";

    #[test]
    fn a_record_becomes_a_capture_with_its_transcript_and_metadata() {
        let c = capture(RECORD).expect("a record");
        assert_eq!(
            c["title"],
            Value::from("Archived agent run 001764864000-abcd1234 (card lel/7/1)")
        );
        assert_eq!(c["conversation"], Value::from("hello\nworld\n"));
        let summary = c["summary"].as_str().unwrap_or("");
        assert!(summary.contains("2025-12-04T16:00:00Z"), "{summary}");
        assert!(summary.contains("ended code:1, label failed"), "{summary}");
        assert_eq!(c["metadata"]["archive_card"], Value::from("lel/7/1"));
        assert_eq!(c["metadata"]["archive_block"], Value::from("b"));
        assert_eq!(c["metadata"]["archive_sensitive"], Value::Bool(false));
        assert_eq!(
            c["metadata"]["occurred_at"],
            Value::from("2025-12-04T16:00:00Z")
        );
        assert_eq!(
            c["tags"],
            Value::Array(vec![
                Value::from("rusty_mux"),
                Value::from("agent-run"),
                Value::from("card-lel/7/1"),
                Value::from("label-failed"),
            ])
        );
    }

    #[test]
    fn a_sensitive_record_exports_its_header_and_never_its_transcript() {
        let text = RECORD.replace("sensitive: no", "sensitive: yes");
        let c = capture(&text).expect("a record");
        let dialog = c["conversation"].as_str().unwrap_or("");
        assert!(!dialog.contains("hello") && dialog.contains("exit: code:1"));
        assert_eq!(c["metadata"]["archive_sensitive"], Value::Bool(true));
        assert!(c["summary"].as_str().unwrap_or("").contains("left out"));
    }

    #[test]
    fn a_long_transcript_keeps_its_end_on_a_character() {
        let (kept, cut) = tail("aé€bc", 4);
        assert!(cut);
        assert_eq!(kept, "bc", "the euro sign straddles the cut");
        assert_eq!(tail("short", 10), ("short".into(), false));
    }

    #[test]
    fn an_empty_transcript_and_a_bad_record() {
        let c = capture("id: x\nwhen: 0\n\n").expect("a record");
        assert_eq!(c["conversation"], Value::from("(no output)"));
        assert!(capture("no header here").is_err());
        assert!(capture("when: 1\n\nbody").is_err());
    }

    #[test]
    fn dates_are_utc_calendar_dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(4_102_444_799), "2099-12-31T23:59:59Z");
    }
}
