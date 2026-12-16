//! One-request loopback fixture. Consume the entire request before replying so
//! closing a socket with unread request bytes cannot reset the response on Windows.
use std::io;
use std::time::Duration;

use rusty_tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use rusty_tokio::net::TcpListener;
use rusty_tokio::task::JoinHandle;

const LIMIT: Duration = Duration::from_secs(5);
const MAX_REQUEST_BYTES: usize = 64 * 1024;

pub(crate) struct Server {
    pub(crate) addr: String,
    task: Option<JoinHandle<io::Result<String>>>,
}

impl Server {
    pub(crate) async fn oversized() -> Self {
        let len = crate::http::MAX_RESPONSE_BODY_BYTES as u64 + 1;
        Self::start(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
        ))
        .await
    }

    pub(crate) async fn json(body: &str) -> Self {
        Self::start(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ))
        .await
    }

    async fn start(response: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fixture");
        let addr = listener.local_addr().expect("fixture address").to_string();
        let task = rusty_tokio::spawn(async move {
            rusty_tokio::time::timeout(LIMIT, async {
                let (mut stream, _) = listener.accept().await?;
                let request = read_request(&mut stream).await?;
                stream.write_all(response.as_bytes()).await?;
                stream.flush().await?;
                // Keep the header-only oversized response alive until the client
                // rejects it. Do not race its header read with a server-side close.
                let mut extra = [0];
                match stream.read(&mut extra).await {
                    Ok(0) => Ok(request),
                    Err(e) if e.kind() == io::ErrorKind::ConnectionReset => Ok(request),
                    Err(e) => Err(e),
                    Ok(_) => Err(io::Error::other("unexpected bytes after request")),
                }
            })
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "fixture I/O deadline"))?
        });
        Self {
            addr,
            task: Some(task),
        }
    }

    pub(crate) async fn finish(mut self) -> String {
        let task = self.task.as_mut().expect("fixture task");
        let result = rusty_tokio::time::timeout(LIMIT + Duration::from_secs(1), task)
            .await
            .expect("fixture completion deadline")
            .expect("fixture task panicked")
            .expect("fixture I/O failed");
        self.task.take();
        result
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

async fn read_request(stream: &mut (impl AsyncRead + Unpin + Send)) -> io::Result<String> {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        if request.len() == MAX_REQUEST_BYTES {
            return Err(io::Error::other("fixture request headers too large"));
        }
        let mut byte = [0];
        stream.read_exact(&mut byte).await?;
        request.push(byte[0]);
    }
    let headers = std::str::from_utf8(&request).map_err(io::Error::other)?;
    let mut length = None;
    for line in headers.split("\r\n").skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(io::Error::other("fixture expects Content-Length framing"));
        }
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(io::Error::other("duplicate Content-Length"));
            }
            length = Some(value.trim().parse::<usize>().map_err(io::Error::other)?);
        }
    }
    let length = length.ok_or_else(|| io::Error::other("missing Content-Length"))?;
    if length > MAX_REQUEST_BYTES - request.len() {
        return Err(io::Error::other("fixture request body too large"));
    }
    let headers_len = request.len();
    request.resize(headers_len + length, 0);
    stream.read_exact(&mut request[headers_len..]).await?;
    String::from_utf8(request).map_err(io::Error::other)
}

#[rusty_tokio::test]
async fn reads_split_headers_and_body_before_completing() {
    // Capacity one forces every header and body byte through separate reads;
    // no scheduling sleeps or assumptions about TCP packet boundaries.
    let (mut client, mut server) = rusty_tokio::io::duplex(1);
    let request = "POST / HTTP/1.1\r\ncontent-length: 5\r\n\r\nhello";
    let exchange = async {
        let write = async { client.write_all(request.as_bytes()).await.unwrap() };
        let read = read_request(&mut server);
        let ((), received) = rusty_tokio::join!(write, read);
        assert_eq!(received.unwrap(), request);
    };
    rusty_tokio::time::timeout(LIMIT, exchange)
        .await
        .expect("split request deadline");
}

#[rusty_tokio::test]
async fn rejects_truncated_body() {
    let request = b"POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nhi";
    let error = read_request(&mut &request[..]).await.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}

#[rusty_tokio::test]
async fn rejects_unbounded_body() {
    let request = format!(
        "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
        MAX_REQUEST_BYTES
    );
    let error = read_request(&mut request.as_bytes()).await.unwrap_err();
    assert_eq!(error.to_string(), "fixture request body too large");
}
