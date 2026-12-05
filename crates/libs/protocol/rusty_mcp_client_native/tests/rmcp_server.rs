#![allow(clippy::unwrap_used)]
//! The client against an independent server: `rmcp`'s Streamable HTTP
//! server, with and without sessions. First-party code on both ends proves
//! little about the protocol; this is the other end.

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::session::SessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{RoleServer, ServerHandler};
use rusty_axum::{
    Body, BoxFuture, Handler, HeaderMap, Request, Response, Router, ServeOptions, StatusCode,
    Stream,
};
use rusty_axum_tokio::TokioBridge;
use rusty_mcp_client_native::json::Value;
use rusty_mcp_client_native::{Client, ClientConfig, HttpConfig, HttpTransport, NoHandler};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

#[derive(Clone)]
struct Adder;

impl ServerHandler for Adder {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let schema = serde_json::json!({"type": "object"});
        let tool = Tool::new(
            "add",
            "Add two integers",
            Arc::new(schema.as_object().cloned().unwrap()),
        );
        Ok(ListToolsResult::with_all_items(vec![tool]))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let n = |k: &str| {
            request
                .arguments
                .as_ref()
                .and_then(|a| a.get(k))
                .and_then(serde_json::Value::as_i64)
        };
        match (request.name.as_ref(), n("a"), n("b")) {
            ("add", Some(a), Some(b)) => {
                Ok(CallToolResult::success(vec![ContentBlock::text((a + b).to_string())]).into())
            }
            _ => Err(ErrorData::invalid_params("add needs a and b", None)),
        }
    }
}

/// Serves an `rmcp` service from `rusty_axum`: each request becomes an
/// `http::Request` for `StreamableHttpService::handle`, and its response
/// (an SSE stream for most calls) is streamed back frame by frame.
struct Rmcp<M: SessionManager>(Arc<StreamableHttpService<Adder, M>>);

impl<M: SessionManager> Clone for Rmcp<M> {
    fn clone(&self) -> Self {
        Rmcp(Arc::clone(&self.0))
    }
}

impl<M: SessionManager> Handler<Rmcp<M>, ()> for Rmcp<M> {
    fn call(self, mut req: Request, _state: &()) -> BoxFuture<'static, Response> {
        Box::pin(async move {
            let Ok(body) = String::from_utf8(req.take_body()) else {
                return Response::new(StatusCode::BAD_REQUEST, "body is not UTF-8");
            };
            let mut http_req = http::Request::builder()
                .method(req.method().as_str())
                .uri(req.target());
            for (name, value) in req.headers().iter() {
                http_req = http_req.header(name, value);
            }
            let http_req = http_req.body(body).unwrap();
            let resp = self.0.handle(http_req).await;
            let mut headers = HeaderMap::new();
            for (name, value) in resp.headers() {
                headers
                    .append(name.as_str(), value.to_str().unwrap())
                    .unwrap();
            }
            let status = StatusCode::from_u16(resp.status().as_u16());
            let body = Body::from_stream(Frames(Box::pin(resp.into_body())));
            let mut out = Response::new(status, body);
            out.headers = headers;
            out
        })
    }
}

/// An `http_body::Body` as the byte stream `rusty_axum` writes out; trailers
/// (none from rmcp) are skipped.
struct Frames<B>(Pin<Box<B>>);

impl<B> Stream for Frames<B>
where
    B: http_body::Body<Error = Infallible>,
    B::Data: AsRef<[u8]>,
{
    type Item = Result<Vec<u8>, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            let frame = match self.0.as_mut().poll_frame(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Ready(Some(Ok(frame))) => frame,
                Poll::Ready(Some(Err(never))) => match never {},
            };
            if let Ok(data) = frame.into_data() {
                return Poll::Ready(Some(Ok(data.as_ref().to_vec())));
            }
        }
    }
}

/// Serves `svc` on `rusty_tokio`, bridged to a tokio runtime for rmcp, on a
/// thread of its own; returns the URL.
fn serve<M: SessionManager>(
    make: impl FnOnce() -> StreamableHttpService<Adder, M> + Send + 'static,
) -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let svc = {
            let _entered = tokio.enter();
            Arc::new(make())
        };
        let router = Router::new()
            .fallback(Rmcp(svc))
            .layer(TokioBridge::new(tokio.handle().clone()));
        let rt = rusty_tokio::Builder::new_multi_thread()
            .worker_threads(2)
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = rusty_tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .unwrap();
            let server =
                rusty_axum::serve(listener, None, ServeOptions::default(), router).unwrap();
            tx.send(server.local_addr()).unwrap();
            server.shutdown_on(std::future::pending()).await;
        });
    });
    format!("http://{}/mcp", rx.recv().unwrap())
}

/// Host `Adder`, with or without sessions; returns the URL.
fn host(sessions: bool) -> String {
    if sessions {
        serve(|| {
            StreamableHttpService::new(
                || Ok(Adder),
                Arc::new(LocalSessionManager::default()),
                StreamableHttpServerConfig::default(),
            )
        })
    } else {
        serve(|| {
            StreamableHttpService::new(
                || Ok(Adder),
                Arc::new(NeverSessionManager::default()),
                StreamableHttpServerConfig::default(),
            )
        })
    }
}

fn args() -> Option<Value> {
    let mut v = Value::object();
    v.insert("a", 40);
    v.insert("b", 2);
    Some(v)
}

fn client(url: &str, config: ClientConfig) -> Client<HttpTransport, NoHandler> {
    let t = HttpTransport::new(HttpConfig::new(url)).unwrap();
    Client::connect(t, config, NoHandler, Duration::from_secs(10)).unwrap()
}

#[test]
fn an_rmcp_server_with_sessions_works_after_the_discover_fallback() {
    let url = host(true);
    let mut c = client(&url, ClientConfig::new("c", "1"));
    assert_eq!(c.list_tools().unwrap()[0].name, "add");
    let r = c.call_tool("add", args()).unwrap();
    assert!(format!("{r:?}").contains("42"));
}

#[test]
fn an_rmcp_server_without_sessions_works() {
    let url = host(false);
    let mut c = client(&url, ClientConfig::new("c", "1"));
    assert_eq!(c.list_tools().unwrap()[0].name, "add");
    let r = c.call_tool("add", args()).unwrap();
    assert!(format!("{r:?}").contains("42"));
}
