//! HTTP plumbing shared by the JSON-RPC and REST clients: `rusty_request` for the
//! wire, `rusty_stream::sse` for server-sent events.

use std::pin::Pin;
use std::time::Duration;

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

/// The largest response body a default client buffers (task results can carry base64 artifacts).
const MAX_BODY: u64 = 64 << 20;

/// How long an error or fallback body may take to arrive once its headers have.
const BODY_DEADLINE: Duration = Duration::from_secs(60);

/// A client with no overall timeout (an SSE call outlives any fixed deadline) and a
/// 64 MiB body cap, in place of `rusty_request`'s 1 MiB default.
pub(super) fn default_client() -> Client {
    Client::builder()
        .no_timeout()
        .max_response_body_len(MAX_BODY)
        .build()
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

/// The rest of a finite body, read whole: at most `MAX_BODY` bytes in `BODY_DEADLINE`, since
/// `send_streaming` bounds neither. (An SSE body is open-ended and is not read this way.)
pub(super) async fn read_all(mut resp: StreamingResponse) -> Result<Vec<u8>> {
    let read = async {
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            if (body.len() + chunk.len()) as u64 > MAX_BODY {
                return Err(ClientError::Stream(format!(
                    "response body over {MAX_BODY} bytes"
                )));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    };
    rusty_tokio::time::timeout(BODY_DEADLINE, read)
        .await
        .map_err(|_| ClientError::Transport(rusty_request::Error::Timeout))?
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
