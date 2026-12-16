//! HTTP plumbing shared by the JSON-RPC and REST clients: `rusty_request` for the
//! wire, `rusty_stream::sse` for server-sent events.

use std::pin::Pin;
use std::time::{Duration, Instant};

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

/// When a call must be over by: the caller's `with_timeout`, counted from the start of the
/// call, or never (the default, so an SSE stream is open-ended).
#[derive(Clone, Copy)]
pub(super) struct Deadline(Option<Instant>);

impl Deadline {
    pub(super) fn after(timeout: Option<Duration>) -> Self {
        Deadline(timeout.map(|t| Instant::now() + t))
    }

    /// Time left, or `None` with no deadline; zero once it has passed.
    fn remaining(self) -> Option<Duration> {
        self.0.map(|at| at.saturating_duration_since(Instant::now()))
    }
}

/// The rest of a finite body, read whole.
pub(super) async fn read_all(resp: StreamingResponse, deadline: Deadline) -> Result<Vec<u8>> {
    read_all_capped(resp, deadline, MAX_BODY).await
}

/// At most `cap` bytes, by `deadline` (or `BODY_DEADLINE` with none), since `send_streaming`
/// bounds neither once the headers are in. An SSE body is open-ended and is not read this way.
async fn read_all_capped(mut resp: StreamingResponse, deadline: Deadline, cap: u64) -> Result<Vec<u8>> {
    let read = async {
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            if (body.len() + chunk.len()) as u64 > cap {
                return Err(ClientError::Stream(format!("response body over {cap} bytes")));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    };
    let limit = deadline.remaining().unwrap_or(BODY_DEADLINE);
    rusty_tokio::time::timeout(limit, read)
        .await
        .map_err(|_| ClientError::Transport(rusty_request::Error::Timeout))?
}

/// The body's chunks; with a deadline, each wait for one ends at it.
fn chunks(
    mut resp: StreamingResponse,
    deadline: Deadline,
) -> BoxStream<'static, std::result::Result<Vec<u8>, rusty_request::Error>> {
    Box::pin(try_stream! {
        loop {
            let next = match deadline.remaining() {
                None => resp.chunk().await?,
                Some(left) => rusty_tokio::time::timeout(left, resp.chunk())
                    .await
                    .map_err(|_| rusty_request::Error::Timeout)??,
            };
            let Some(chunk) = next else { break };
            yield chunk;
        }
    })
}

/// Decodes the SSE body of `resp`, turning each event's `data` into an update with `parse`.
pub(super) fn decode(
    resp: StreamingResponse,
    deadline: Deadline,
    parse: impl Fn(&str) -> Result<StreamResponse> + Send + 'static,
) -> EventStream {
    Box::pin(sse::events(chunks(resp, deadline)).filter_map(move |event| {
        std::future::ready(match event {
            Err(rusty_request::Error::Timeout) => {
                Some(Err(ClientError::Transport(rusty_request::Error::Timeout)))
            }
            Err(e) => Some(Err(ClientError::Stream(e.to_string()))),
            Ok(e) if e.data.is_empty() => None,
            Ok(e) => Some(parse(&e.data)),
        })
    }))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// A streaming response to a canned `body` of `len` bytes, served from a local socket.
    async fn respond_with(len: usize) -> StreamingResponse {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = conn.read(&mut buf);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\n\r\n");
            let _ = conn.write_all(head.as_bytes());
            let _ = conn.write_all(&vec![b'x'; len]);
        });
        ensure_runtime().unwrap();
        default_client()
            .get(&url)
            .unwrap()
            .send_streaming()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_body_at_the_cap_is_read_whole() {
        let body = read_all_capped(respond_with(4096).await, Deadline::after(None), 4096)
            .await
            .unwrap();
        assert_eq!(body.len(), 4096);
    }

    #[tokio::test]
    async fn a_body_over_the_cap_is_refused() {
        let err = read_all_capped(respond_with(4097).await, Deadline::after(None), 4096)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, ClientError::Stream(m) if m.contains("over 4096")),
            "{err:?}"
        );
    }
}
