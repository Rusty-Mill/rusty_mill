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

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use orch_bbp::acp::tools_capture_count;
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
/// One session's log, bytes. A larger one is reported, not read.
const MAX_LOG_BYTES: u64 = 8 << 20;
/// A head file, bytes.
const MAX_HEAD_BYTES: u64 = 4 << 10;
/// Every log of one token together, bytes.
const MAX_TOTAL_BYTES: u64 = 32 << 20;
/// Directory entries looked at, and sessions read.
const MAX_ENTRIES: usize = 4096;
const MAX_SESSIONS: usize = 64;
/// The tools capture, bytes.
const MAX_TOOLS_BYTES: u64 = 1 << 20;

/// What a session's log verified to.
#[derive(Debug, PartialEq, Eq)]
struct Log {
    count: u64,
    head: String,
    /// `(seq, tool, reason)` of the first [`MAX_DENIALS`] `deny` lines.
    denials: Vec<(u64, String, String)>,
    /// Every `deny` line, kept or not.
    denied: u64,
}

pub(super) fn sha(bytes: &[u8]) -> String {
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
    let mut denied = 0u64;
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
            "deny" => {
                denied += 1;
                if denials.len() < MAX_DENIALS {
                    denials.push((n, tool.to_owned(), reason.to_owned()));
                }
            }
            _ => return Err((n, "unknown decision".into())),
        }
        prev = sha(line);
        n += 1;
    }
    Ok(Log {
        count: n,
        head: prev,
        denials,
        denied,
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

/// What reading one piece of evidence found.
enum Read1 {
    Missing,
    /// Present but not readable as evidence: a symlink or non-regular file,
    /// an I/O error, or over its size bound.
    Unreadable(String),
    Bytes(Vec<u8>),
}

/// The token's log directory, held open: opened without following a final
/// symlink, and every file is then opened by name through the held
/// descriptor, so a swap of the directory's name changes nothing.
struct Held {
    dir: File,
}

impl Held {
    fn open(call_log: &Path, jti: &str) -> std::io::Result<Self> {
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(
                rusty_libc::fd::O_DIRECTORY
                    | rusty_libc::fd::O_NOFOLLOW
                    | rusty_libc::fd::O_CLOEXEC,
            )
            .open(call_log.join(jti))?;
        Ok(Self { dir })
    }

    fn path(&self) -> String {
        format!("/proc/self/fd/{}", self.dir.as_raw_fd())
    }

    /// Entry names, at most [`MAX_ENTRIES`]; more is an error.
    fn names(&self) -> std::io::Result<Vec<String>> {
        let mut out = Vec::new();
        for (scanned, e) in fs::read_dir(self.path())?.enumerate() {
            let e = e?;
            if scanned == MAX_ENTRIES {
                return Err(std::io::Error::other("too many entries"));
            }
            if let Ok(n) = e.file_name().into_string() {
                out.push(n);
            }
        }
        Ok(out)
    }

    /// `name`'s bytes, at most `limit` and what is left of `budget`: opened
    /// with `O_NOFOLLOW`, checked to be a regular file on the open
    /// descriptor, then read with the bound, never the whole file first.
    /// Every byte read is debited from `budget`, and the total never passes
    /// it: the one-byte overflow probe is read only when the budget can pay
    /// for it, and a read that fills the budget exactly is refused, because
    /// its end was not confirmed.
    fn read(&self, name: &str, limit: u64, budget: &mut u64) -> Read1 {
        if *budget == 0 {
            return Read1::Unreadable("the byte budget is spent".into());
        }
        let probe = *budget > limit;
        let want = if probe { limit + 1 } else { *budget };
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(
                rusty_libc::fd::O_NOFOLLOW | rusty_libc::fd::O_NONBLOCK | rusty_libc::fd::O_CLOEXEC,
            )
            .open(format!("{}/{name}", self.path()));
        let file = match file {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::NotFound => return Read1::Missing,
            Err(e) => return Read1::Unreadable(e.to_string()),
        };
        match file.metadata() {
            Ok(m) if m.is_file() => {}
            Ok(_) => return Read1::Unreadable("not a regular file".into()),
            Err(e) => return Read1::Unreadable(e.to_string()),
        }
        let mut bytes = Vec::new();
        let read = file.take(want).read_to_end(&mut bytes);
        let got = bytes.len() as u64;
        *budget -= got;
        match read {
            Ok(_) if probe && got > limit => Read1::Unreadable(format!("over {limit} bytes")),
            Ok(_) if !probe && got == want => {
                Read1::Unreadable("the byte budget ran out before the end of the file".into())
            }
            Ok(_) => Read1::Bytes(bytes),
            Err(e) => Read1::Unreadable(e.to_string()),
        }
    }
}

/// The findings for one session: its head note, then its denials. `budget`
/// is what is left of the token's total byte budget.
fn session_findings(
    jti: &str,
    session: &str,
    held: &Held,
    budget: &mut u64,
) -> (Vec<Finding>, Option<u64>) {
    let op = |what: String| format!("witness-{jti}-{session}-{what}");
    let head = |text: String| Finding {
        op: op("head".into()),
        text: format!("witness: call-log session {session} {text}"),
    };
    let bytes = match held.read(&format!("{session}.jsonl"), MAX_LOG_BYTES, budget) {
        Read1::Bytes(b) => b,
        Read1::Missing => return (vec![head("UNREADABLE: the log vanished".into())], None),
        Read1::Unreadable(why) => return (vec![head(format!("UNREADABLE: {why}"))], None),
    };
    let log = match verify(jti, &bytes) {
        Ok(log) => log,
        Err((seq, why)) => return (vec![head(format!("BROKEN at seq {seq}: {why}"))], None),
    };
    let last = log.count.saturating_sub(1);
    let mut is_sealed = false;
    let sealed = match held.read(&format!("{session}.head"), MAX_HEAD_BYTES, budget) {
        Read1::Missing => "unsealed".to_owned(),
        Read1::Unreadable(why) => format!("UNREADABLE head file: {why}, last verified seq {last}"),
        Read1::Bytes(b) => match read_head(&b) {
            Some((c, h)) if c == log.count && h == log.head => {
                is_sealed = true;
                "sealed".to_owned()
            }
            Some(_) => {
                format!("BROKEN: head file disagrees with the log, last verified seq {last}")
            }
            None => format!("BROKEN: head file is not valid, last verified seq {last}"),
        },
    };
    let mut out = vec![head(format!(
        "{sealed}, count {}, head {}",
        log.count, log.head
    ))];
    for (seq, tool, reason) in &log.denials {
        out.push(Finding {
            op: op(format!("deny-{seq}")),
            text: format!(
                "witness: denied seq {seq} tool {} reason {} (session {session})",
                tame(tool),
                tame(reason)
            ),
        });
    }
    if log.denied > log.denials.len() as u64 {
        out.push(Finding {
            op: op("deny-more".into()),
            text: format!(
                "witness: +{} more denials, see call log (session {session})",
                log.denied - log.denials.len() as u64
            ),
        });
    }
    // Forwarded calls are the `allow` lines; only a sealed, verified log
    // counts them.
    (out, is_sealed.then(|| log.count - log.denied))
}

/// Records in `acp-tools.jsonl` when the capture is provably complete: a
/// regular file opened without following a symlink, within
/// [`MAX_TOOLS_BYTES`], newline-ended, and sealed by the builder's end line
/// whose count matches its records (D1133, [`tools_capture_count`]). Anything
/// else, an unsealed prefix included, is `None`, never a count.
fn count_tools(path: &Path) -> Option<u64> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(
            rusty_libc::fd::O_NOFOLLOW | rusty_libc::fd::O_NONBLOCK | rusty_libc::fd::O_CLOEXEC,
        )
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_TOOLS_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_TOOLS_BYTES || !bytes.ends_with(b"\n") {
        return None;
    }
    let n = tools_capture_count(std::str::from_utf8(&bytes).ok()?)?;
    u64::try_from(n).ok()
}

/// `(forwarded, reported)` when the gateway forwarded more calls than the
/// agent's ACP session reported (D1126). One-directional: ACP also lists
/// built-in tools, so more ACP records than forwarded calls is normal.
/// Without both counts there is nothing to say.
fn under_reported(forwarded: Option<u64>, reported: Option<u64>) -> Option<(u64, u64)> {
    let (f, r) = (forwarded?, reported?);
    (f > r).then_some((f, r))
}

fn note(jti: &str, what: &str, text: String) -> Vec<Finding> {
    vec![Finding {
        op: format!("witness-{jti}-{what}"),
        text: format!("witness: {text}"),
    }]
}

/// What the call log holds for `jti`, as findings. Only a directory that
/// does not exist, or holds no session file, is "no calls"; anything
/// unreadable or invalid is its own finding. `route.jsonl` is shared by
/// every claim and is not read.
pub fn findings(call_log: &Path, jti: &str) -> Vec<Finding> {
    findings_within(call_log, jti, MAX_TOTAL_BYTES, None)
}

/// [`findings`] with an explicit total byte budget.
/// `reported` is the ACP tool-call count, when the capture is complete.
fn findings_within(call_log: &Path, jti: &str, total: u64, reported: Option<u64>) -> Vec<Finding> {
    if !session_name_ok(jti) {
        return note(
            jti.get(..16).unwrap_or(""),
            "unreadable",
            "call log UNREADABLE: the token id is not a directory name".into(),
        );
    }
    let held = match Held::open(call_log, jti) {
        Ok(h) => h,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return note(
                jti,
                "none",
                "call log has no directory for this token, count 0".into(),
            );
        }
        Err(e) => return note(jti, "unreadable", format!("call log UNREADABLE: {e}")),
    };
    let names = match held.names() {
        Ok(n) => n,
        Err(e) => return note(jti, "unreadable", format!("call log UNREADABLE: {e}")),
    };
    let mut sessions: Vec<&str> = names
        .iter()
        .filter_map(|n| n.strip_suffix(".jsonl"))
        .filter(|s| session_name_ok(s))
        .collect();
    sessions.sort_unstable();
    if sessions.is_empty() {
        return note(
            jti,
            "none",
            "call log has no sessions for this token, count 0".into(),
        );
    }
    let mut budget = total;
    let mut out = Vec::new();
    let mut forwarded = Some(0u64);
    for s in sessions.iter().take(MAX_SESSIONS) {
        let (found, allowed) = session_findings(jti, s, &held, &mut budget);
        out.extend(found);
        forwarded = forwarded.zip(allowed).map(|(a, b)| a + b);
    }
    if sessions.len() > MAX_SESSIONS {
        forwarded = None;
        out.extend(note(
            jti,
            "sessions-more",
            format!(
                "call log UNREAD: {} sessions past the first {MAX_SESSIONS}",
                sessions.len() - MAX_SESSIONS
            ),
        ));
    }
    if let Some((f, r)) = under_reported(forwarded, reported) {
        out.extend(note(
            jti,
            "count",
            format!(
                "ACP under-reported: the gateway forwarded {f} calls, the agent's ACP session reported {r} tool calls (counts only, unvalidated)"
            ),
        ));
    }
    out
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
    // Only `{"Posted":N}` is a posted note (a replay answers the same).
    match Value::parse(body.trim()) {
        Ok(v) if v.get("Posted").and_then(Value::as_u64).is_some() => Ok(()),
        Ok(_) => Err(format!("not posted: {}", body.trim())),
        Err(e) => Err(format!("unreadable answer: {e}")),
    }
}

/// What runs once a session is over and saved. Without a call-log directory
/// or a token id nothing happens, and `revoke` is not called. Otherwise
/// `revoke` runs first, so no finding is read or posted while the credential
/// is still valid and only if the revocation succeeded; then, only if teardown is confirmed (`torn_down`), the
/// log is read and posted. An unconfirmed teardown reports nothing from the
/// log, since a live session's log is not post-session evidence. Returns
/// the notes for stderr; none of it changes how the session ended.
pub fn after_session(
    call_log: Option<&Path>,
    jti: Option<&str>,
    torn_down: bool,
    revoke: impl FnOnce() -> Result<(), String>,
    to: &Target<'_>,
) -> Vec<String> {
    let (Some(dir), Some(jti)) = (call_log, jti) else {
        return Vec::new();
    };
    if let Err(e) = revoke() {
        return vec![format!("witness: skipped, the token was not revoked: {e}")];
    }
    if !torn_down {
        return vec!["witness: skipped, teardown was not confirmed".into()];
    }
    run(dir, jti, to)
}

/// Where the notes go.
pub struct Target<'a> {
    pub bbp: &'a Path,
    pub dir: &'a Path,
    pub task: &'a str,
    pub claim: u64,
    /// The session's `acp-tools.jsonl`, when the capture was on.
    pub tools: Option<&'a Path>,
    /// The staged candidate diff's SHA-256 (lowercase hex) and byte length,
    /// when the session posted one (#1382 PR D, D367 item 4).
    pub diff: Option<(&'a str, usize)>,
}

/// The diff digest note: what orch staged from the sealed git dir, hashed
/// outside the jail, so the claim carries a digest the agent cannot edit.
/// Only a 64-character lowercase hex digest is posted; anything else is
/// dropped rather than echoed. Non-scoring, like every witness note.
fn diff_note(jti: &str, diff: Option<(&str, usize)>) -> Vec<Finding> {
    let Some((hex, len)) = diff else {
        return Vec::new();
    };
    let ok = hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !ok || !session_name_ok(jti) {
        return Vec::new();
    }
    note(
        jti,
        "diff",
        format!("candidate diff sha256 {hex}, {len} bytes"),
    )
}

/// Read the call log and post its findings. Returns the notes for stderr:
/// one per read or post that failed; empty means every finding posted.
pub fn run(call_log: &Path, jti: &str, to: &Target<'_>) -> Vec<String> {
    let mut all = findings_within(
        call_log,
        jti,
        MAX_TOTAL_BYTES,
        to.tools.and_then(count_tools),
    );
    all.extend(diff_note(jti, to.diff));
    all.iter()
        .filter_map(|f| {
            post_one(to.bbp, to.dir, to.task, to.claim, f)
                .err()
                .map(|e| format!("witness: post {}: {e}", f.op))
        })
        .collect()
}

#[cfg(test)]
mod tests;
