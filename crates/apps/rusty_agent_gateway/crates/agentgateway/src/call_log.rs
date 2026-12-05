//! Opens a route's `lelPolicy.callLog` (Let Em Loose #1382 slice 5,
//! D~lel:1382:s5-call-log-wiring).
//!
//! `agentgateway-mcp` checks the directory and writes the files. This adds
//! the checks that need every route: no two routes share a directory, and
//! none sits inside the route's own policy `dir` or `factory`. And it logs
//! the refusals made before MCP (no or bad token, revoked, `extAuthz`) to
//! `route.jsonl` only, so a caller without a valid token can never write
//! into a session's file.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agentgateway_auth::AuthRejection;
use agentgateway_mcp::CallLogs;
use agentgateway_mcp::call_log::{CallRecord, Decision};

/// Open `lelPolicy.callLog`, if the route names one. Anything wrong stops
/// startup.
///
/// `seen` holds the directories earlier routes opened.
pub(crate) fn open(
    policy: Option<&agentgateway_config::LelPolicy>,
    at: &str,
    seen: &mut HashSet<PathBuf>,
) -> anyhow::Result<Option<Arc<CallLogs>>> {
    let Some(policy) = policy else {
        return Ok(None);
    };
    let Some(dir) = policy.call_log.as_deref() else {
        return Ok(None);
    };
    let at = format!("{at}.policies.lelPolicy.callLog");
    let logs = CallLogs::open(Path::new(dir)).map_err(|e| anyhow::anyhow!("{at}: {e}"))?;
    let real = std::fs::canonicalize(dir).map_err(|e| anyhow::anyhow!("{at}: {e}"))?;
    let inside =
        |other: &str| std::fs::canonicalize(other).is_ok_and(|other| real.starts_with(other));
    if inside(&policy.dir) || policy.factory.as_deref().is_some_and(inside) {
        anyhow::bail!("{at}: `{dir}` is inside the policy `dir` or `factory`");
    }
    if !seen.insert(real) {
        anyhow::bail!("{at}: `{dir}` is already another route's call log");
    }
    Ok(Some(Arc::new(logs)))
}

/// The longest tool name a line keeps, as in the federation.
const MAX_TOOL: usize = 256;

/// The most `tools/call` entries one refused batch logs.
const MAX_CALLS: usize = 64;

/// Why the revoked-token list refused a verified token.
pub(crate) fn revocation_reason(
    rejection: &AuthRejection,
    claims: &serde_json::Value,
) -> &'static str {
    let has_jti = claims
        .get("jti")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|j| !j.is_empty());
    if !has_jti {
        "no_jti"
    } else if rejection.status == http::StatusCode::SERVICE_UNAVAILABLE {
        "revocation_unavailable"
    } else {
        "revoked"
    }
}

/// Log one deny line to `route.jsonl` per `tools/call` in `body`, a refused
/// request. Nothing is logged unless the body is JSON-RPC: a single call or
/// a batch. `claims` are a verified token's, or `None`.
pub(crate) fn refused(
    logs: &CallLogs,
    body: &[u8],
    claims: Option<&serde_json::Value>,
    reason: &'static str,
) {
    let claim = |key: &str| {
        claims
            .and_then(|c| c.get(key))
            .and_then(serde_json::Value::as_str)
    };
    let ts_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    for tool in tools_called(body) {
        let record = CallRecord {
            ts_ms,
            session: None,
            jti: claim("jti"),
            sub: claim("sub"),
            claim: claim("lel.claim"),
            tool: &tool,
            decision: Decision::Deny,
            reason,
        };
        if logs.route(&record).is_err() {
            rusty_log::error!(reason, "callLog: a refusal could not be logged");
        }
    }
}

/// The tool names of every `tools/call` in a JSON-RPC body, each capped.
fn tools_called(body: &[u8]) -> Vec<String> {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) else {
        return vec![];
    };
    let calls = match &value {
        serde_json::Value::Array(items) => items.iter().collect(),
        one => vec![one],
    };
    calls
        .into_iter()
        .filter(|c| c.get("method").and_then(serde_json::Value::as_str) == Some("tools/call"))
        .take(MAX_CALLS)
        .map(|c| {
            let name = c
                .get("params")
                .and_then(|p| p.get("name"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            cap(name).to_owned()
        })
        .collect()
}

fn cap(s: &str) -> &str {
    if s.len() <= MAX_TOOL {
        return s;
    }
    let mut end = MAX_TOOL;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tools_calls_are_picked_from_a_body() {
        assert!(tools_called(b"not json").is_empty());
        assert!(tools_called(br#"{"method":"tools/list"}"#).is_empty());
        assert_eq!(
            tools_called(br#"{"method":"tools/call","params":{"name":"a"}}"#),
            ["a"]
        );
        assert_eq!(
            tools_called(
                br#"[{"method":"tools/call","params":{"name":"a"}},{"method":"ping"},{"method":"tools/call"}]"#
            ),
            ["a", ""]
        );
        let long = format!(
            r#"{{"method":"tools/call","params":{{"name":"{}"}}}}"#,
            "é".repeat(200)
        );
        assert!(tools_called(long.as_bytes())[0].len() <= MAX_TOOL);
        let many = format!(
            "[{}]",
            vec![r#"{"method":"tools/call","params":{"name":"x"}}"#; 100].join(",")
        );
        assert_eq!(tools_called(many.as_bytes()).len(), MAX_CALLS);
    }

    #[test]
    fn revocation_reasons() {
        let reject = |status| AuthRejection {
            status,
            error: None,
            description: String::new(),
        };
        let with = serde_json::json!({ "jti": "a" });
        let without = serde_json::json!({ "sub": "x" });
        assert_eq!(
            revocation_reason(&reject(http::StatusCode::UNAUTHORIZED), &without),
            "no_jti"
        );
        assert_eq!(
            revocation_reason(&reject(http::StatusCode::SERVICE_UNAVAILABLE), &with),
            "revocation_unavailable"
        );
        assert_eq!(
            revocation_reason(&reject(http::StatusCode::UNAUTHORIZED), &with),
            "revoked"
        );
    }
}
