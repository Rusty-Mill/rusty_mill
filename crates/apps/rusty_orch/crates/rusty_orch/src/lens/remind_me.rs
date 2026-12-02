//! remind-me's HTTP API, as `rusty_orch lessons` uses it (D286, D289):
//! `POST /api/memories` to add a lesson, `GET /api/memories?tags=…` to find
//! one whose send was unconfirmed.
//!
//! Plain `http://` to a loopback host only: `rusty_http` has no TLS, and a
//! bearer token must not cross a network in clear, so https and any other
//! host are refused before anything is sent (D289, Q76). The token comes
//! only from env `REMIND_ME_TOKEN`, never a flag. Redirects are not followed.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::time::Duration;

use orch_lens::lesson::Lesson;
use rusty_http::body::response_framing;
use rusty_http::head::RequestHead;
use rusty_http::sync::{BodyReader, SyncTransport};
use rusty_http::{HeaderMap, Method, Url, Version};
use rusty_json::Value;

/// Env var naming remind-me's base URL when `--remind-me` is not given.
pub const URL_ENV: &str = "REMIND_ME_URL";
/// Env var holding remind-me's API key.
pub const TOKEN_ENV: &str = "REMIND_ME_TOKEN";

const MAX_HEAD_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

/// Where lessons are written.
pub trait Memories {
    /// Add `lesson`; its memory id.
    fn add(&mut self, lesson: &Lesson) -> Result<String, SendError>;
    /// The id of the one memory tagged exactly `key` by this writer, if
    /// any. More than one is an error: recovery fails closed.
    fn find(&mut self, key: &str) -> Result<Option<String>, String>;
}

/// Why a request failed, and whether it can have reached remind-me.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// No request byte was written (bad URL, connect or socket setup
    /// failed): it provably never left, so it may be sent again.
    Unsent(String),
    /// Bytes were written: remind-me may have stored it. Never resent
    /// blind; look it up instead.
    Unknown(String),
}

impl SendError {
    fn context(self, what: &str) -> Self {
        match self {
            Self::Unsent(e) => Self::Unsent(format!("{what}: {e}")),
            Self::Unknown(e) => Self::Unknown(format!("{what}: {e}")),
        }
    }
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsent(e) => write!(f, "not sent: {e}"),
            Self::Unknown(e) => write!(f, "may have been sent: {e}"),
        }
    }
}

/// A bearer token, kept out of `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(pub String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

/// remind-me over its HTTP API.
#[derive(Debug)]
pub struct HttpMemories {
    url: Url,
    addr: IpAddr,
    token: Option<Token>,
}

impl HttpMemories {
    /// # Errors
    ///
    /// When `url` is not `http://` to a loopback host.
    pub fn new(url: &str, token: Option<Token>) -> Result<Self, String> {
        let parsed = Url::parse(url).map_err(|e| format!("remind-me url: {e}"))?;
        if parsed.scheme != "http" {
            return Err(format!(
                "remind-me url: https is not built yet (Q76); use http:// to a loopback host, got {}://",
                parsed.scheme
            ));
        }
        let addr = loopback(&parsed.host).ok_or_else(|| {
            format!(
                "remind-me url: plain http is only allowed to a loopback host, got {}",
                parsed.host
            )
        })?;
        Ok(Self {
            url: parsed,
            addr,
            token,
        })
    }

    /// One request. Everything before the first request byte is written
    /// fails [`SendError::Unsent`]; anything after, [`SendError::Unknown`].
    fn request(&self, method: Method, target: &str, body: &[u8]) -> Result<Value, SendError> {
        let unsent = |e: &dyn fmt::Display| SendError::Unsent(e.to_string());
        let base = self.url.path.trim_end_matches('/');
        let stream = TcpStream::connect((self.addr, self.url.port)).map_err(|e| unsent(&e))?;
        stream
            .set_read_timeout(Some(TIMEOUT))
            .and_then(|()| stream.set_write_timeout(Some(TIMEOUT)))
            .map_err(|e| unsent(&e))?;
        let transport = SyncTransport::new(stream);
        let mut headers = HeaderMap::new();
        let auth = self.token.as_ref().map(|t| format!("Bearer {}", t.0));
        let fields = [
            ("Host", Some(self.url.host_header())),
            ("Accept", Some("application/json".to_owned())),
            ("Content-Type", Some("application/json".to_owned())),
            ("Content-Length", Some(body.len().to_string())),
            ("Connection", Some("close".to_owned())),
            ("Authorization", auth),
        ];
        for (name, value) in fields {
            if let Some(value) = value {
                headers.insert(name, &value).map_err(|e| unsent(&e))?;
            }
        }
        let head = RequestHead {
            method: method.clone(),
            target: format!("{base}{target}"),
            version: Version::Http11,
            headers,
        };
        exchange(transport, &head, body).map_err(SendError::Unknown)
    }
}

/// Write the request and read the reply's JSON: past the first byte, so
/// every failure here may follow a stored request.
fn exchange(
    mut transport: SyncTransport<TcpStream>,
    request: &RequestHead,
    body: &[u8],
) -> Result<Value, String> {
    let method = &request.method;
    transport
        .write_request_head(request)
        .and_then(|()| transport.write_body(body))
        .map_err(|e| e.to_string())?;
    {
        let head = transport
            .read_response_head(MAX_HEAD_BYTES)
            .map_err(|e| e.to_string())?;
        let status = head.status.as_u16();
        let framing =
            response_framing(&head.headers, method, head.status).map_err(|e| e.to_string())?;
        let text = read_all(&mut transport.into_body_reader(framing))?;
        if !(200..300).contains(&status) {
            let reply = Value::parse(&text).ok();
            let why = reply
                .as_ref()
                .and_then(|r| r.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("no error message");
            return Err(format!("{status} {why}"));
        }
        Value::parse(&text).map_err(|e| e.to_string())
    }
}

impl Memories for HttpMemories {
    fn add(&mut self, lesson: &Lesson) -> Result<String, SendError> {
        let what = format!("remind-me add {}", lesson.key);
        let body = add_body(lesson).to_json_string().into_bytes();
        let reply = self
            .request(Method::Post, "/api/memories", &body)
            .map_err(|e| e.context(&what))?;
        reply
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| SendError::Unknown(format!("{what}: the reply has no id")))
    }

    fn find(&mut self, key: &str) -> Result<Option<String>, String> {
        let target = format!(
            "/api/memories?tags={}&source={SOURCE}&include_sensitive=1&limit=50",
            encode(key)
        );
        let reply = self
            .request(Method::Get, &target, &[])
            .map_err(|e| format!("remind-me find {key}: {e}"))?;
        let memories = reply
            .get("memories")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("remind-me find {key}: the reply has no memories"))?;
        let ids: Vec<String> = memories.iter().filter_map(|m| tagged(m, key)).collect();
        match ids.as_slice() {
            [] => Ok(None),
            [id] => Ok(Some(id.clone())),
            _ => Err(format!(
                "remind-me find {key}: {} memories carry it; not choosing one",
                ids.len()
            )),
        }
    }
}

/// Every lesson is written by this source (D286).
const SOURCE: &str = "rusty_orch";

/// The memory's id when it carries tag `key`.
fn tagged(memory: &Value, key: &str) -> Option<String> {
    let tags = memory.get("tags")?.as_array()?;
    if !tags.iter().any(|t| t.as_str() == Some(key)) {
        return None;
    }
    memory.get("id")?.as_str().map(str::to_owned)
}

/// The `POST /api/memories` body for `lesson` (D286's template fields).
pub fn add_body(lesson: &Lesson) -> Value {
    let mut tags = Value::array();
    for t in &lesson.tags {
        tags.push(t.as_str());
    }
    let mut metadata = Value::object();
    metadata
        .insert("task", lesson.task.as_str())
        .insert("claim", lesson.claim)
        .insert("task_instance", lesson.instance.as_str())
        .insert("trigger", lesson.trigger.as_str())
        .insert("rev", lesson.rev)
        .insert("lesson_key", lesson.key.as_str());
    let mut body = Value::object();
    body.insert("content", lesson.content.as_str())
        .insert("category", "fact")
        .insert("memory_type", "learning")
        .insert("project", "let-em-loose")
        .insert("source", SOURCE)
        .insert("sensitive", lesson.sensitive)
        .insert("tags", tags)
        .insert("metadata", metadata);
    body
}

/// The address to connect to for a loopback `host`: `localhost` or a
/// loopback IP literal (IPv6 in brackets or not). `None` for any other.
fn loopback(host: &str) -> Option<IpAddr> {
    if host.eq_ignore_ascii_case("localhost") {
        return Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<IpAddr>().ok().filter(IpAddr::is_loopback)
}

/// Percent-encode a query value: unreserved characters pass, the rest is
/// `%XX` per UTF-8 byte.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn read_all(reader: &mut BodyReader<TcpStream>) -> Result<String, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = reader.next_chunk().map_err(|e| e.to_string())? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_BODY_BYTES {
            return Err("response too large".into());
        }
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use orch_lens::lesson::Trigger;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    fn lesson() -> Lesson {
        Lesson {
            task: "t1".to_owned(),
            instance: "00ab".to_owned(),
            claim: 4,
            trigger: Trigger::Choose,
            rev: 8,
            key: "lesson:t1:4:choose".to_owned(),
            content: "Lesson (choose): …".to_owned(),
            tags: vec!["lesson".to_owned(), "lesson:t1:4:choose".to_owned()],
            sensitive: true,
        }
    }

    /// A one-request server on loopback: answers `status` and `body`, and
    /// hands back the request it read (head, then body).
    fn serve(status: &str, body: &str) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("line");
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().expect("length");
                }
                head.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).expect("body");
            reader.get_mut().write_all(reply.as_bytes()).expect("reply");
            head + &String::from_utf8(body).expect("utf8")
        });
        (url, handle)
    }

    #[test]
    fn add_posts_the_template_with_the_bearer_token() {
        let (url, server) = serve("201 Created", r#"{"id":"mem_1","content":"x"}"#);
        let mut m = HttpMemories::new(&url, Some(Token("k3y".to_owned()))).expect("client");
        assert_eq!(m.add(&lesson()), Ok("mem_1".to_owned()));
        let request = server.join().expect("server");
        assert!(
            request.starts_with("POST /api/memories HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(
            request.contains("Authorization: Bearer k3y\r\n"),
            "{request}"
        );
        let body = Value::parse(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body, add_body(&lesson()));
        assert_eq!(
            body.get("memory_type").and_then(Value::as_str),
            Some("learning")
        );
        assert_eq!(
            body.get("project").and_then(Value::as_str),
            Some("let-em-loose")
        );
        assert_eq!(body.get("sensitive"), Some(&Value::from(true)));
        let meta = body.get("metadata").unwrap();
        assert_eq!(
            meta.get("lesson_key").and_then(Value::as_str),
            Some("lesson:t1:4:choose")
        );
        assert_eq!(
            meta.get("task_instance").and_then(Value::as_str),
            Some("00ab")
        );
    }

    #[test]
    fn find_queries_by_tag_and_checks_the_tag() {
        let reply = r#"{"memories":[{"id":"mem_0","tags":["lesson"]},{"id":"mem_2","tags":["lesson","lesson:t 1:4:choose"]}]}"#;
        let (url, server) = serve("200 OK", reply);
        let mut m = HttpMemories::new(&url, None).expect("client");
        assert_eq!(m.find("lesson:t 1:4:choose"), Ok(Some("mem_2".to_owned())));
        let request = server.join().expect("server");
        assert!(
            request.starts_with(
                "GET /api/memories?tags=lesson%3At%201%3A4%3Achoose&source=rusty_orch&include_sensitive=1&limit=50 HTTP/1.1\r\n"
            ),
            "{request}"
        );
        assert!(!request.contains("Authorization"), "no token, no header");
        let (url, _server) = serve("200 OK", r#"{"memories":[]}"#);
        let mut m = HttpMemories::new(&url, None).expect("client");
        assert_eq!(m.find("lesson:t:4:choose"), Ok(None));
    }

    #[test]
    fn errors_and_redirects_are_failures() {
        let (url, _server) = serve("401 Unauthorized", r#"{"error":"bad key"}"#);
        let mut m = HttpMemories::new(&url, None).expect("client");
        let err = m.add(&lesson()).unwrap_err();
        assert!(
            matches!(&err, SendError::Unknown(e) if e.ends_with("401 bad key")),
            "{err:?}"
        );
        let (url, _server) = serve("302 Found", "");
        let mut m = HttpMemories::new(&url, None).expect("client");
        assert!(m.find("k").unwrap_err().contains("302"));
        let (url, _server) = serve("201 Created", r#"{"content":"x"}"#);
        let mut m = HttpMemories::new(&url, None).expect("client");
        let err = m.add(&lesson()).unwrap_err();
        assert!(
            matches!(&err, SendError::Unknown(e) if e.contains("no id")),
            "{err:?}"
        );
    }

    /// Nothing listens: the request provably never left.
    #[test]
    fn a_refused_connection_is_unsent() {
        let port = TcpListener::bind("127.0.0.1:0")
            .expect("bind")
            .local_addr()
            .expect("addr")
            .port();
        let mut m = HttpMemories::new(&format!("http://127.0.0.1:{port}"), None).expect("client");
        let err = m.add(&lesson()).unwrap_err();
        assert!(matches!(err, SendError::Unsent(_)), "{err:?}");
    }

    /// The server read the whole request, then hung up without a reply: it
    /// may have stored it.
    #[test]
    fn a_lost_reply_is_possibly_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            while reader.read_line(&mut line).expect("line") > 0 && line != "\r\n" {
                line.clear();
            }
        });
        let mut m = HttpMemories::new(&url, None).expect("client");
        let err = m.add(&lesson()).unwrap_err();
        server.join().expect("server");
        assert!(matches!(err, SendError::Unknown(_)), "{err:?}");
    }

    /// Two memories carry the exact key: recovery refuses to choose.
    #[test]
    fn find_fails_closed_on_more_than_one_match() {
        let reply = r#"{"memories":[{"id":"mem_1","tags":["k"]},{"id":"mem_2","tags":["k"]}]}"#;
        let (url, _server) = serve("200 OK", reply);
        let mut m = HttpMemories::new(&url, None).expect("client");
        let err = m.find("k").unwrap_err();
        assert!(err.contains("2 memories carry it"), "{err}");
    }

    #[test]
    fn only_plain_http_to_loopback_is_allowed() {
        for ok in [
            "http://127.0.0.1:8080",
            "http://localhost:8080/rm",
            "http://[::1]:8080",
            "http://127.9.9.9",
        ] {
            assert!(HttpMemories::new(ok, None).is_ok(), "{ok}");
        }
        let https = HttpMemories::new("https://remind.example.com", None).unwrap_err();
        assert!(https.contains("https is not built yet"), "{https}");
        for bad in [
            "http://remind.example.com",
            "http://10.0.0.5:80",
            "ftp://127.0.0.1",
        ] {
            assert!(HttpMemories::new(bad, None).is_err(), "{bad}");
        }
    }

    #[test]
    fn query_values_are_percent_encoded() {
        assert_eq!(encode("lesson:a b,c/é"), "lesson%3Aa%20b%2Cc%2F%C3%A9");
        assert_eq!(encode("A-z_0.~"), "A-z_0.~");
    }

    #[test]
    fn the_token_stays_out_of_debug_output() {
        let m = HttpMemories::new("http://127.0.0.1:1", Some(Token("s3cret".to_owned())));
        assert!(!format!("{m:?}").contains("s3cret"));
    }
}
