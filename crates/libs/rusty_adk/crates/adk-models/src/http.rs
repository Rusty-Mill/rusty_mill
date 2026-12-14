//! Shared HTTP plumbing for the live connectors, on `rusty_request`.

use adk_core::{AdkError, Result};
use rusty_request::Client;
use serde_json::Value;

/// Cap on a buffered provider reply. Model output (long text, reasoning, tool
/// arguments) can pass `rusty_request`'s 1 MiB default; this still bounds a
/// broken server.
const MAX_REPLY_BYTES: u64 = 64 * 1024 * 1024;

/// The client both connectors use: no overall timeout (generation can take
/// minutes, as with the `reqwest` default this replaced) and a reply cap
/// sized for model output.
pub(crate) fn client() -> Client {
    Client::builder()
        .no_timeout()
        .max_response_body_len(MAX_REPLY_BYTES)
        .build()
}

/// POSTs `body` as JSON and returns the parsed JSON reply.
///
/// A non-2xx status becomes a model error carrying the provider's
/// `error.message`, so both connectors report failures identically.
pub(crate) async fn post_json(
    client: &Client,
    model: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: &Value,
) -> Result<Value> {
    let err = |e: &dyn std::fmt::Display| AdkError::model(model, e.to_string());
    let mut request = client.post(url).map_err(|e| err(&e))?;
    for (name, value) in headers {
        request = request.header(name, value).map_err(|e| err(&e))?;
    }
    let response = request
        .header("content-type", "application/json")
        .map_err(|e| err(&e))?
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| err(&e))?;

    let status = response.status();
    let payload: Value = serde_json::from_slice(response.bytes())
        .map_err(|e| AdkError::model(model, format!("malformed response: {e}")))?;
    if status.is_success() {
        return Ok(payload);
    }
    let message = payload
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or("request failed");
    Err(AdkError::model(model, format!("HTTP {status}: {message}")))
}
