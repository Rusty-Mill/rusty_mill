//! HTTP plumbing shared by the JSON-RPC and REST clients: `rusty_request` for the
//! wire, `rusty_stream::sse` for server-sent events.

use std::pin::Pin;

use rusty_request::{Client, RequestBuilder, StreamingResponse};
use rusty_stream::{sse, try_stream, BoxStream, Stream, StreamExt};
use serde::Serialize;

use super::{ClientError, Result};
use crate::types::StreamResponse;

/// The updates of one streaming call, as every client binding returns them.
pub type EventStream = Pin<Box<dyn Stream<Item = Result<StreamResponse>> + Send>>;

/// Makes sure `rusty_request` has a runtime to run on when the caller is on another executor
/// (`tokio`): the process-wide fallback runtime, started on first use and shared after.
pub(super) fn ensure_runtime() -> Result<()> {
    rusty_tokio::runtime::install_fallback()
        .map(drop)
        .map_err(|e| ClientError::Transport(rusty_request::Error::Io(e)))
}

/// A client with no overall timeout: an SSE call outlives any fixed deadline.
pub(super) fn default_client() -> Client {
    Client::builder().no_timeout().build()
}

/// A POST of `body` as JSON.
pub(super) fn json_post(http: &Client, url: &str, body: &impl Serialize) -> Result<RequestBuilder> {
    Ok(http
        .post(url)?
        .header("Content-Type", "application/json")?
        .body(serde_json::to_vec(body)?))
}

/// Whether the response begins an SSE stream.
pub(super) fn is_event_stream(resp: &StreamingResponse) -> bool {
    resp.headers()
        .get("content-type")
        .is_some_and(|ct| ct.starts_with("text/event-stream"))
}

/// The rest of the body, read whole.
pub(super) async fn read_all(mut resp: StreamingResponse) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn chunks(
    mut resp: StreamingResponse,
) -> BoxStream<'static, std::result::Result<Vec<u8>, rusty_request::Error>> {
    Box::pin(try_stream! {
        while let Some(chunk) = resp.chunk().await? {
            yield chunk;
        }
    })
}

/// Decodes the SSE body of `resp`, turning each event's `data` into an update with `parse`.
pub(super) fn decode(
    resp: StreamingResponse,
    parse: impl Fn(&str) -> Result<StreamResponse> + Send + 'static,
) -> EventStream {
    Box::pin(sse::events(chunks(resp)).filter_map(move |event| {
        std::future::ready(match event {
            Err(e) => Some(Err(ClientError::Stream(e.to_string()))),
            Ok(e) if e.data.is_empty() => None,
            Ok(e) => Some(parse(&e.data)),
        })
    }))
}
