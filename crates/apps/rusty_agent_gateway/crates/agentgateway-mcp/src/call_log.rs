//! The hash-chained MCP call log (LEL #1382 slice 5, D~lel:1382:s5-call-log-core).
//!
//! One JSON line per `tools/call` decision. Each line's `prev` is the SHA-256
//! hex of the previous line's exact bytes (without its newline), as BBP's
//! chained framing (D69); the first line's `prev` is [`GENESIS`]. The witness
//! posts the head, so an edit, a dropped line or a reordering anywhere in the
//! file changes the head or breaks the chain, and [`verify`] fails closed on a
//! broken chain (D68).
//!
//! A line never holds the call's arguments, its result or the token: only who
//! (session, `jti`, `sub`, claim), which tool, and the decision with a fixed
//! reason code.
//!
//! [`crate::CallLogs`] keeps these files on disk for a route's `lelPolicy.callLog`.

use std::io::{self, BufRead, Write};

/// `prev` of the first line: 64 zeros.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// What the gateway did with a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The call was forwarded to its target.
    Allow,
    /// The call was refused.
    Deny,
}

impl Decision {
    fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }
}

/// One `tools/call` decision, as the gateway saw it.
///
/// `reason` is `&'static str` on purpose: it is a fixed code chosen by the
/// gateway (`policy`, `no_token`, `revoked`, ...), never text from the caller.
#[derive(Debug, Clone, Copy)]
pub struct CallRecord<'a> {
    /// Milliseconds since the Unix epoch, from the caller's clock.
    pub ts_ms: u64,
    /// The MCP session id, when the call had one.
    pub session: Option<&'a str>,
    /// The token's `jti`, when the call carried a valid token.
    pub jti: Option<&'a str>,
    /// The token's `sub`.
    pub sub: Option<&'a str>,
    /// The token's `lel.claim`.
    pub claim: Option<&'a str>,
    /// The qualified tool name the caller asked for.
    pub tool: &'a str,
    /// Allowed or denied.
    pub decision: Decision,
    /// A fixed reason code.
    pub reason: &'static str,
}

/// Where a chain stands: lines written so far and the hash of the last one
/// ([`GENESIS`] when empty). [`verify`] returns it; [`CallLog::resume`] takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    /// Number of lines; the next line's `seq`.
    pub count: u64,
    /// SHA-256 hex of the last line, or [`GENESIS`].
    pub hash: String,
}

impl Head {
    /// The head of an empty log.
    #[must_use]
    pub fn genesis() -> Self {
        Self {
            count: 0,
            hash: GENESIS.to_owned(),
        }
    }
}

/// Why [`verify`] refused a log.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ChainError {
    /// Line `seq` (0-based) is not a well-formed record or does not chain.
    #[error("call log broken at line {seq}: {why}")]
    Broken {
        /// 0-based line index.
        seq: u64,
        /// What was wrong.
        why: &'static str,
    },
    /// The log could not be read.
    #[error("call log unreadable: {0}")]
    Io(String),
}

/// Appends chained lines to `out`, flushing after each one.
#[derive(Debug)]
pub struct CallLog<W: Write> {
    out: W,
    head: Head,
}

impl<W: Write> CallLog<W> {
    /// A new, empty log.
    pub fn new(out: W) -> Self {
        Self::resume(out, Head::genesis())
    }

    /// Continue a log whose existing lines [`verify`] returned `head` for.
    pub fn resume(out: W, head: Head) -> Self {
        Self { out, head }
    }

    /// The current head.
    #[must_use]
    pub fn head(&self) -> &Head {
        &self.head
    }

    /// The writer, for syncing it to disk before the head is published.
    pub fn get_ref(&self) -> &W {
        &self.out
    }

    /// Write one record and flush. The head moves only once the line is
    /// fully written and flushed.
    ///
    /// # Errors
    /// Any write or flush error from `out`.
    pub fn append(&mut self, record: &CallRecord<'_>) -> io::Result<()> {
        let line = encode(&self.head, record)?;
        self.out.write_all(line.as_bytes())?;
        self.out.write_all(b"\n")?;
        self.out.flush()?;
        self.head = Head {
            count: self.head.count + 1,
            hash: digest(line.as_bytes()),
        };
        Ok(())
    }
}

fn digest(bytes: &[u8]) -> String {
    rusty_hex::encode(&rusty_rsa::sha256(bytes))
}

fn json_str(value: &str) -> io::Result<String> {
    serde_json::to_string(value).map_err(io::Error::other)
}

fn json_opt(value: Option<&str>) -> io::Result<String> {
    value.map_or_else(|| Ok("null".to_owned()), json_str)
}

/// The line for `record` after `head`, without its newline. Field order is
/// fixed so the bytes, and so the chain, are reproducible.
fn encode(head: &Head, record: &CallRecord<'_>) -> io::Result<String> {
    Ok(format!(
        r#"{{"prev":"{}","seq":{},"ts_ms":{},"session":{},"jti":{},"sub":{},"claim":{},"tool":{},"decision":"{}","reason":{}}}"#,
        head.hash,
        head.count,
        record.ts_ms,
        json_opt(record.session)?,
        json_opt(record.jti)?,
        json_opt(record.sub)?,
        json_opt(record.claim)?,
        json_str(record.tool)?,
        record.decision.as_str(),
        json_str(record.reason)?,
    ))
}

/// Check every line of a log and return its head.
///
/// # Errors
/// [`ChainError::Broken`] at the first line that is not valid JSON, has the
/// wrong `seq` or `prev`, an unknown `decision`, or is a final line with no
/// newline (a torn write). [`ChainError::Io`] if reading fails.
pub fn verify<R: BufRead>(mut input: R) -> Result<Head, ChainError> {
    let mut head = Head::genesis();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = input
            .read_until(b'\n', &mut buf)
            .map_err(|e| ChainError::Io(e.to_string()))?;
        if read == 0 {
            return Ok(head);
        }
        let broken = |why| ChainError::Broken {
            seq: head.count,
            why,
        };
        let Some(line) = buf.strip_suffix(b"\n") else {
            return Err(broken("last line has no newline"));
        };
        check_line(line, &head).map_err(broken)?;
        head = Head {
            count: head.count + 1,
            hash: digest(line),
        };
    }
}

fn check_line(line: &[u8], head: &Head) -> Result<(), &'static str> {
    let value: serde_json::Value = serde_json::from_slice(line).map_err(|_| "not JSON")?;
    if value.get("prev").and_then(|v| v.as_str()) != Some(head.hash.as_str()) {
        return Err("prev does not match the previous line");
    }
    if value.get("seq").and_then(serde_json::Value::as_u64) != Some(head.count) {
        return Err("seq out of order");
    }
    match value.get("decision").and_then(|v| v.as_str()) {
        Some("allow" | "deny") => Ok(()),
        _ => Err("decision is not allow or deny"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(tool: &'static str, decision: Decision, reason: &'static str) -> CallRecord<'static> {
        CallRecord {
            ts_ms: 1_796_000_000_000,
            session: Some("sess-1"),
            jti: Some("jti-abc"),
            sub: Some("lens:adversary"),
            claim: Some("claim-7"),
            tool,
            decision,
            reason,
        }
    }

    fn three_lines() -> (Vec<u8>, Head) {
        let mut log = CallLog::new(Vec::new());
        log.append(&record("fs__read", Decision::Allow, "policy"))
            .expect("write");
        log.append(&record("shell__run", Decision::Deny, "policy"))
            .expect("write");
        log.append(&record("fs__write", Decision::Allow, "policy"))
            .expect("write");
        let head = log.head().clone();
        (log.out, head)
    }

    fn lines(bytes: &[u8]) -> Vec<Vec<u8>> {
        bytes
            .split_inclusive(|b| *b == b'\n')
            .map(<[u8]>::to_vec)
            .collect()
    }

    #[test]
    fn empty_log_verifies_to_genesis() {
        assert_eq!(verify(&b""[..]), Ok(Head::genesis()));
    }

    #[test]
    fn written_log_verifies_to_the_writer_head() {
        let (bytes, head) = three_lines();
        assert_eq!(head.count, 3);
        assert_eq!(verify(&bytes[..]), Ok(head));
        let first = &lines(&bytes)[0];
        assert!(first.starts_with(format!(r#"{{"prev":"{GENESIS}","seq":0,"#).as_bytes()));
    }

    #[test]
    fn deny_line_records_the_decision_and_reason() {
        let mut log = CallLog::new(Vec::new());
        let mut denied = record("shell__run", Decision::Deny, "no_token");
        denied.jti = None;
        denied.sub = None;
        denied.claim = None;
        log.append(&denied).expect("write");
        let text = String::from_utf8(log.out).expect("utf8");
        assert!(text.contains(r#""jti":null,"sub":null,"claim":null,"tool":"shell__run","decision":"deny","reason":"no_token""#));
    }

    #[test]
    fn resume_continues_the_chain() {
        let (mut bytes, _) = three_lines();
        let head = verify(&bytes[..]).expect("verify");
        let mut log = CallLog::resume(&mut bytes, head);
        log.append(&record("fs__read", Decision::Allow, "policy"))
            .expect("write");
        let after = log.head().clone();
        assert_eq!(verify(&bytes[..]), Ok(after));
    }

    #[test]
    fn tampered_line_breaks_the_next_one() {
        let (bytes, _) = three_lines();
        let mut parts = lines(&bytes);
        let edited = String::from_utf8(parts[1].clone())
            .expect("utf8")
            .replace(r#""decision":"deny""#, r#""decision":"allow""#);
        parts[1] = edited.into_bytes();
        let err = verify(&parts.concat()[..]).expect_err("tamper");
        assert_eq!(
            err,
            ChainError::Broken {
                seq: 2,
                why: "prev does not match the previous line"
            }
        );
    }

    #[test]
    fn tampered_last_line_changes_the_head() {
        let (bytes, head) = three_lines();
        let mut parts = lines(&bytes);
        let edited = String::from_utf8(parts[2].clone())
            .expect("utf8")
            .replace("fs__write", "fs__wrote");
        parts[2] = edited.into_bytes();
        let tampered = verify(&parts.concat()[..]).expect("still chains");
        assert_ne!(tampered.hash, head.hash);
    }

    #[test]
    fn torn_last_line_is_refused() {
        let (bytes, _) = three_lines();
        let torn = &bytes[..bytes.len() - 5];
        let err = verify(torn).expect_err("torn");
        assert_eq!(
            err,
            ChainError::Broken {
                seq: 2,
                why: "last line has no newline"
            }
        );
    }

    #[test]
    fn dropped_line_is_refused() {
        let (bytes, _) = three_lines();
        let mut parts = lines(&bytes);
        parts.remove(1);
        assert!(matches!(
            verify(&parts.concat()[..]),
            Err(ChainError::Broken { seq: 1, .. })
        ));
    }

    #[test]
    fn reordered_lines_are_refused() {
        let (bytes, _) = three_lines();
        let mut parts = lines(&bytes);
        parts.swap(1, 2);
        assert!(matches!(
            verify(&parts.concat()[..]),
            Err(ChainError::Broken { seq: 1, .. })
        ));
    }

    #[test]
    fn unknown_decision_is_refused() {
        let line = format!(r#"{{"prev":"{GENESIS}","seq":0,"decision":"maybe"}}"#);
        let err = verify(format!("{line}\n").as_bytes()).expect_err("decision");
        assert_eq!(
            err,
            ChainError::Broken {
                seq: 0,
                why: "decision is not allow or deny"
            }
        );
    }

    #[test]
    fn garbage_is_refused() {
        assert!(matches!(
            verify(&b"not json\n"[..]),
            Err(ChainError::Broken {
                seq: 0,
                why: "not JSON"
            })
        ));
    }

    #[test]
    fn tool_names_are_json_escaped() {
        let mut log = CallLog::new(Vec::new());
        log.append(&record("a\"b\nc", Decision::Allow, "policy"))
            .expect("write");
        let head = log.head().clone();
        assert_eq!(verify(&log.out[..]), Ok(head));
    }

    #[test]
    fn a_line_holds_no_argument_or_token_bytes() {
        // The record type has no field for arguments, results or the token,
        // so they cannot reach the line. Check the line's keys are exactly
        // the documented set.
        let (bytes, _) = three_lines();
        let first: serde_json::Value =
            serde_json::from_slice(lines(&bytes)[0].trim_ascii_end()).expect("json");
        let mut keys: Vec<&str> = first
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "claim", "decision", "jti", "prev", "reason", "seq", "session", "sub", "tool",
                "ts_ms"
            ]
        );
    }
}
