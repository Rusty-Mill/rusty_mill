//! HTTP response-body hardening shared by every network-backed
//! [`skillopt_core::ChatBackend`] (`anthropic`, `azure_openai`,
//! `openai_compat`): a misbehaving or hostile endpoint that returns (or
//! declares) an arbitrarily large body must not be able to grow this
//! process without bound. [`client`] and [`send_json`] replace the unbounded
//! `resp.text()` every backend used to call directly.
//!
//! Per-call HTTP *timeouts* aren't handled here -- each backend carries its
//! own `timeout: Duration` field (default `DEFAULT_TIMEOUT`, overridable via
//! `with_timeout`), mirroring the convention `aisf_stage`/`claude_cli`
//! already use for their own (subprocess-based) request paths.

/// Caps how much of a chat response body this crate will buffer in memory.
/// Mirrors the `MAX_BODY_BYTES` convention already used elsewhere in the
/// workspace for bounding untrusted response/message bodies (e.g.
/// `rusty_llama`'s server, `nexus-lsp`/`nexus-dap`'s transport framing).
pub(crate) const MAX_RESPONSE_BODY_BYTES: usize = 16 * 1024 * 1024;

/// A client whose response bodies are capped at [`MAX_RESPONSE_BODY_BYTES`]:
/// `rusty_request` checks a declared `Content-Length` before reading and a
/// running total while streaming, failing the request past the cap.
pub(crate) fn client() -> rusty_request::Client {
    // `proxy_from_env` keeps reqwest's behaviour of honouring HTTP(S)_PROXY,
    // ALL_PROXY-style variables and NO_PROXY. A malformed variable is ignored
    // rather than failing construction, so `new()` stays infallible.
    let builder = rusty_request::Client::builder();
    let builder = match builder.proxy_from_env() {
        Ok(b) => b,
        Err(_) => rusty_request::Client::builder(),
    };
    builder
        .max_response_body_len(MAX_RESPONSE_BODY_BYTES as u64)
        .build()
}

/// Sends `req` as a JSON body and returns the status with the (capped) body
/// text. Replaces `resp.text().await`, which buffers however much the
/// endpoint sends.
pub(crate) async fn send_json<T: serde::Serialize>(
    builder: rusty_request::RequestBuilder,
    req: &T,
) -> anyhow::Result<(rusty_request::StatusCode, String)> {
    let resp = builder
        .header("content-type", "application/json")?
        .body(serde_json::to_vec(req)?)
        .send()
        .await?;
    Ok((
        resp.status(),
        String::from_utf8_lossy(resp.bytes()).into_owned(),
    ))
}
