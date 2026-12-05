//! A catalogue-only `bbp mcp` (#1417 O3, Nano 2026-12-05): `BBP_CATALOGUE=claims`
//! serves `initialize`, `ping` and `tools/list` with the claims catalogue and
//! refuses every `tools/call`. It opens no store and holds no credential, so a
//! gateway can start it as a `bbp` target's base child, the one that answers
//! `tools/list`, without any task existing. Calls go to per-session children.

use super::{claims, initialize, obj, text_result};
use rusty_serde::Value;
use std::io::{self, BufRead, Write};

/// The env var selecting catalogue-only mode.
pub const CATALOGUE_ENV: &str = "BBP_CATALOGUE";

/// The binding vars a catalogue server must not be given: it speaks for no one.
/// The relay var is one too: a relay forwards calls to a bound broker.
const BINDING_ENV: [&str; 7] = [
    "BBP_DIR",
    "BBP_TASK",
    "BBP_PRINCIPAL",
    "BBP_TURN",
    "BBP_SESSION",
    super::CLAIM_ENV,
    crate::broker::RELAY_ENV,
];

/// Whether `catalogue` (the [`CATALOGUE_ENV`] value) asks for catalogue mode,
/// given which binding vars are `set`. Pure.
///
/// # Errors
/// An unknown catalogue, or a catalogue given together with a binding.
pub fn wanted(catalogue: Option<&str>, set: &[&str]) -> Result<bool, String> {
    match catalogue {
        None => Ok(false),
        Some("claims") if set.is_empty() => Ok(true),
        Some("claims") => Err(format!(
            "${CATALOGUE_ENV} serves no task; unset {}",
            set.iter()
                .map(|v| format!("${v}"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        Some(other) => Err(format!(
            "${CATALOGUE_ENV} must be \"claims\", not {other:?}"
        )),
    }
}

/// [`wanted`] over the process environment.
///
/// # Errors
/// As [`wanted`].
pub fn from_env() -> Result<bool, String> {
    let catalogue = std::env::var(CATALOGUE_ENV).ok();
    let set: Vec<&str> = BINDING_ENV
        .into_iter()
        .filter(|v| std::env::var_os(v).is_some())
        .collect();
    wanted(catalogue.as_deref(), &set)
}

/// Answer one JSON-RPC request; `None` for notifications. Pure.
pub fn handle(req: &Value) -> Option<Value> {
    let id = req.get("id").filter(|id| !id.is_null())?.clone();
    let empty = Value::Map(vec![]);
    let params = req.get("params").unwrap_or(&empty);
    let result = match req.get("method").and_then(Value::as_str).unwrap_or("") {
        "initialize" => Ok(initialize(params)),
        "ping" => Ok(obj(vec![])),
        "tools/list" => Ok(obj(vec![("tools", claims::tools())])),
        "tools/call" => Ok(text_result(
            "catalogue only: this server serves no task; calls go to a session's own server".into(),
            true,
        )),
        other => Err(format!("method not found: {other}")),
    };
    let body = match result {
        Ok(r) => ("result", r),
        Err(message) => (
            "error",
            obj(vec![
                ("code", Value::Int(-32601)),
                ("message", message.into()),
            ]),
        ),
    };
    Some(obj(vec![("jsonrpc", "2.0".into()), ("id", id), body]))
}

/// Serve newline-delimited requests from `input` to `output` until EOF. A
/// line that is not JSON is skipped: there is no id to answer.
///
/// # Errors
/// Reading `input` or writing `output`.
pub fn serve(input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        let Ok(req) = rusty_serde::json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(resp) = handle(&req) {
            writeln!(output, "{resp}")?;
            output.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]
    use super::*;

    fn req(method: &str) -> Value {
        rusty_serde::json::from_str(&format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"{method}","params":{{"name":"post","arguments":{{}}}}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn it_is_chosen_only_by_claims_and_only_without_a_binding() {
        assert_eq!(wanted(None, &[]), Ok(false));
        assert_eq!(wanted(None, &["BBP_TASK"]), Ok(false));
        assert_eq!(wanted(Some("claims"), &[]), Ok(true));
        assert!(wanted(Some("claims"), &["BBP_DIR", "BBP_TASK"]).is_err());
        assert!(wanted(Some("claims"), &[crate::broker::RELAY_ENV]).is_err());
        assert!(BINDING_ENV.contains(&crate::broker::RELAY_ENV));
        assert!(wanted(Some("stages"), &[]).is_err());
        assert!(wanted(Some(""), &[]).is_err());
    }

    #[test]
    fn it_lists_the_claims_tools_and_refuses_every_call() {
        let list = handle(&req("tools/list")).unwrap();
        assert_eq!(list["result"]["tools"], claims::tools());
        let init = handle(&req("initialize")).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"].as_str(), Some("bbp"));
        let call = handle(&req("tools/call")).unwrap();
        assert_eq!(call["result"]["isError"].as_bool(), Some(true));
        let other = handle(&req("resources/list")).unwrap();
        assert_eq!(other["error"]["code"].as_i64(), Some(-32601));
    }

    #[test]
    fn notifications_and_garbage_get_no_answer() {
        let note: Value = rusty_serde::json::from_str(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        )
        .unwrap();
        assert!(handle(&note).is_none());
        let mut out = Vec::new();
        serve(
            &b"not json\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n"[..],
            &mut out,
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.contains("\"id\":1"), "{text}");
    }
}
