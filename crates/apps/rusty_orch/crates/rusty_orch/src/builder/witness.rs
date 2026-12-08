//! The builder session's witness (#1382 slice 5 PR C, D367 item 4).
//!
//! After the session, orch reads the gateway's call log for its own token
//! (`<callLog>/<jti>/*.jsonl` and `.head`, 1382-token-slices.md §2.5), checks
//! the hash chain with its own verifier (D102: the gateway crate is not
//! imported), and posts what it found on the claim as host `finding` notes:
//! one head note per MCP session, and one note per denied call. A finding is
//! non-scoring (C-R13); the ACP mismatch evidence is a later PR (Q92).
//!
//! Everything here is best effort: a failure is a note for stderr and never
//! changes how the session ended (D188). A chain that does not verify is
//! reported as broken, never dropped (fail closed).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use orch_bbp::bounded::output_within;
use rusty_json::Value;

/// One `bbp finding`: `op` makes a retry a replay (R15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub op: String,
    pub text: String,
}

/// The first line's `prev`.
const ZERO: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// Denial notes per session before one summary note.
const MAX_DENIALS: usize = 20;
/// The tool name in a note, bytes.
const TOOL_MAX: usize = 120;
/// One `bbp finding` call's bound.
const POST_WAIT: Duration = Duration::from_secs(60);

/// What a session's log verified to.
#[derive(Debug, PartialEq, Eq)]
struct Log {
    count: u64,
    head: String,
    /// `(seq, tool, reason)` of each `deny` line.
    denials: Vec<(u64, String, String)>,
}

fn sha(bytes: &[u8]) -> String {
    rusty_hex::encode(&rusty_rsa::sha256(bytes))
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` is missing"))
}

/// Verify one session's log bytes against §2.5. `Err((seq, why))` names the
/// first line that breaks the chain.
fn verify(jti: &str, bytes: &[u8]) -> Result<Log, (u64, String)> {
    let mut prev = ZERO.to_owned();
    let mut denials = Vec::new();
    let mut n = 0u64;
    let mut rest = bytes;
    while !rest.is_empty() {
        let Some(end) = rest.iter().position(|b| *b == b'\n') else {
            return Err((n, "torn last line".into()));
        };
        let line = &rest[..end];
        rest = &rest[end + 1..];
        let fail = |why: String| (n, why);
        let text = std::str::from_utf8(line).map_err(|_| fail("not UTF-8".into()))?;
        let v = Value::parse(text).map_err(|e| fail(format!("not JSON: {e}")))?;
        if field(&v, "prev").map_err(fail)? != prev {
            return Err((n, "prev does not match the previous line".into()));
        }
        if v.get("seq").and_then(Value::as_u64) != Some(n) {
            return Err((n, "seq out of order".into()));
        }
        if field(&v, "jti").map_err(fail)? != jti {
            return Err((n, "line names another token".into()));
        }
        let decision = field(&v, "decision").map_err(fail)?;
        let reason = field(&v, "reason").map_err(fail)?;
        let tool = field(&v, "tool").map_err(fail)?;
        match decision {
            "allow" => {}
            "deny" => denials.push((n, tool.to_owned(), reason.to_owned())),
            _ => return Err((n, "unknown decision".into())),
        }
        prev = sha(line);
        n += 1;
    }
    Ok(Log {
        count: n,
        head: prev,
        denials,
    })
}

/// The head file's `(count, head)`.
fn read_head(bytes: &[u8]) -> Option<(u64, String)> {
    let v = Value::parse(std::str::from_utf8(bytes).ok()?).ok()?;
    Some((
        v.get("count")?.as_u64()?,
        v.get("head")?.as_str()?.to_owned(),
    ))
}

/// A tool name as one short ASCII word run.
fn tame(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_graphic() { c } else { '?' })
        .take(TOOL_MAX)
        .collect()
}

fn session_name_ok(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A regular file's bytes; a symlink or anything else is refused.
fn read_regular(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.file_type().is_file() {
        return Err("not a regular file".into());
    }
    fs::read(path).map_err(|e| e.to_string())
}

/// The findings for one session: its head note, then its denials.
fn session_findings(jti: &str, session: &str, dir: &Path) -> Vec<Finding> {
    let op = |what: String| format!("witness-{jti}-{session}-{what}");
    let head = |text: String| Finding {
        op: op("head".into()),
        text: format!("witness: call-log session {session} {text}"),
    };
    let log = match read_regular(&dir.join(format!("{session}.jsonl")))
        .map_err(|e| (0, e))
        .and_then(|b| verify(jti, &b))
    {
        Ok(log) => log,
        Err((seq, why)) => return vec![head(format!("BROKEN at seq {seq}: {why}"))],
    };
    let sealed = match read_regular(&dir.join(format!("{session}.head"))) {
        Err(_) => "unsealed".to_owned(),
        Ok(b) => match read_head(&b) {
            Some((c, h)) if c == log.count && h == log.head => "sealed".to_owned(),
            _ => format!(
                "BROKEN: head file disagrees with the log, last verified seq {}",
                log.count.saturating_sub(1)
            ),
        },
    };
    let mut out = vec![head(format!(
        "{sealed}, count {}, head {}",
        log.count, log.head
    ))];
    for (seq, tool, reason) in log.denials.iter().take(MAX_DENIALS) {
        out.push(Finding {
            op: op(format!("deny-{seq}")),
            text: format!(
                "witness: denied seq {seq} tool {} reason {} (session {session})",
                tame(tool),
                tame(reason)
            ),
        });
    }
    if log.denials.len() > MAX_DENIALS {
        out.push(Finding {
            op: op("deny-more".into()),
            text: format!(
                "witness: +{} more denials, see call log (session {session})",
                log.denials.len() - MAX_DENIALS
            ),
        });
    }
    out
}

/// What the call log holds for `jti`, as findings. Zero session files is one
/// "no calls" note. `route.jsonl` is shared by every claim and is not read.
pub fn findings(call_log: &Path, jti: &str) -> Result<Vec<Finding>, String> {
    if !session_name_ok(jti) {
        return Err(format!("jti {jti:?} is not a log directory name"));
    }
    let dir = call_log.join(jti);
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(vec![Finding {
                op: format!("witness-{jti}-none"),
                text: "witness: call log has no sessions for this token, count 0".into(),
            }]);
        }
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut sessions: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".jsonl").map(str::to_owned))
        .filter(|s| session_name_ok(s))
        .collect();
    sessions.sort();
    if sessions.is_empty() {
        return Ok(vec![Finding {
            op: format!("witness-{jti}-none"),
            text: "witness: call log has no sessions for this token, count 0".into(),
        }]);
    }
    Ok(sessions
        .iter()
        .flat_map(|s| session_findings(jti, s, &dir))
        .collect())
}

/// `bbp finding` for one note. BBP answers a refusal (a terminal task, a
/// body too long) as JSON on a zero exit, so the answer is read, not the exit.
fn post_one(bbp: &Path, dir: &Path, task: &str, claim: u64, f: &Finding) -> Result<(), String> {
    let mut cmd = Command::new(bbp);
    cmd.arg("finding")
        .arg("--dir")
        .arg(dir)
        .args(["--task", task, "--claim", &claim.to_string()])
        .args(["--op", &f.op, "--text", &f.text]);
    let out = output_within(cmd, POST_WAIT).map_err(|e| format!("{}: {e}", bbp.display()))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let body = String::from_utf8_lossy(&out.stdout);
    match Value::parse(body.trim()) {
        Ok(v) if v.get("Rejected").is_some() => Err(format!("refused: {}", body.trim())),
        Ok(_) => Ok(()),
        Err(e) => Err(format!("unreadable answer: {e}")),
    }
}

/// Where the notes go.
pub struct Target<'a> {
    pub bbp: &'a Path,
    pub dir: &'a Path,
    pub task: &'a str,
    pub claim: u64,
}

/// Read the call log and post its findings. Returns the notes for stderr:
/// one per read or post that failed; empty means every finding posted.
pub fn run(call_log: &Path, jti: &str, to: &Target<'_>) -> Vec<String> {
    let found = match findings(call_log, jti) {
        Ok(f) => f,
        Err(e) => return vec![format!("witness: {e}")],
    };
    found
        .iter()
        .filter_map(|f| {
            post_one(to.bbp, to.dir, to.task, to.claim, f)
                .err()
                .map(|e| format!("witness: post {}: {e}", f.op))
        })
        .collect()
}

#[cfg(test)]
mod tests;
