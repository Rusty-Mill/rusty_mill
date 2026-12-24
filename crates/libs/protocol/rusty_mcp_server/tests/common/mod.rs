#![allow(dead_code, clippy::unwrap_used)]
//! The scenario both interop tests run against the first-party blocking
//! client (`rusty_mcp_client_native`), whatever the transport: a separately
//! written reader of the server's wire output, in both handshake modes.
//! `subscriptions/listen` is covered on the raw wire by `subscriptions.rs`
//! and `http.rs`: the blocking client has no long-lived call to carry it.

use rusty_json::{json, Value};
use rusty_mcp_client_native::proto::ResourceContents;
use rusty_mcp_client_native::{Client, ClientConfig, ClientError, Handler, Transport};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Remembers every notification the server sends.
#[derive(Clone, Default)]
pub struct Recorder {
    pub progress: Arc<Mutex<Vec<f64>>>,
    /// URIs of `notifications/resources/updated` received.
    pub updated: Arc<Mutex<Vec<String>>>,
    /// Count of `notifications/resources/list_changed` received.
    pub list_changed: Arc<Mutex<usize>>,
}

impl Handler for Recorder {
    fn notification(&mut self, method: &str, params: Option<&Value>) {
        let field = |key: &str| params.and_then(|p| p.get(key));
        match method {
            "notifications/progress" => {
                let n = field("progress").and_then(Value::as_f64).unwrap();
                self.progress.lock().unwrap().push(n);
            }
            "notifications/resources/updated" => {
                let uri = field("uri").and_then(Value::as_str).unwrap();
                self.updated.lock().unwrap().push(uri.to_owned());
            }
            "notifications/resources/list_changed" => *self.list_changed.lock().unwrap() += 1,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Mode {
    Classic,
    Stateless,
}

/// The client's side of each handshake mode: `Classic` speaks only the
/// `initialize` revisions, `Stateless` only the `server/discover` one.
pub fn config(mode: Mode) -> ClientConfig {
    let mut config = ClientConfig::new("interop-client", "0.1.0");
    config
        .versions
        .retain(|v| v.is_stateless() == matches!(mode, Mode::Stateless));
    config
}

/// Wait for `cond`, up to five seconds.
pub fn eventually(cond: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cond() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    cond()
}

type Conn<T> = Client<T, Recorder>;

fn call<T: Transport>(c: &mut Conn<T>, method: &str, params: Value) -> Result<Value, ClientError> {
    c.call(method, Some(params))
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

fn invalid_params<V: std::fmt::Debug>(got: &Result<V, ClientError>) -> bool {
    matches!(got, Err(ClientError::Rpc(e)) if e.code.0 == -32602)
}

/// The server under test offers `add`, `fail`, `progress`, `wait` and
/// `touch`, three tools to a page. `saw_cancel` says whether `wait` has seen
/// its cancellation.
pub fn exercise<T: Transport>(
    mode: Mode,
    mut client: Conn<T>,
    recorder: &Recorder,
    saw_cancel: &dyn Fn() -> bool,
) {
    // Handshake: the client learned who it is talking to.
    assert_eq!(
        client.session().server_info().unwrap().name,
        "interop",
        "{mode:?}"
    );

    // Pagination: five tools at three per page, followed by the client.
    let first = call(&mut client, "tools/list", json!({})).unwrap();
    assert_eq!(first["tools"].as_array().unwrap().len(), 3, "{mode:?}");
    assert!(first["nextCursor"].as_str().is_some(), "{mode:?}");
    if matches!(mode, Mode::Stateless) {
        assert_eq!(first["ttlMs"], 0, "stateless lists carry cache hints");
    }
    let names: Vec<String> = client
        .list_tools()
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(
        names,
        ["add", "fail", "progress", "wait", "touch"],
        "{mode:?}"
    );

    // A call, a tool failure (a result), and malformed calls (errors).
    let sum = call(
        &mut client,
        "tools/call",
        json!({"name": "add", "arguments": {"a": 20, "b": 22}}),
    )
    .unwrap();
    assert_eq!(text(&sum), "42", "{mode:?}");
    let failed = call(&mut client, "tools/call", json!({"name": "fail"})).unwrap();
    assert_eq!(failed["isError"], true, "{mode:?}");
    let missing = call(
        &mut client,
        "tools/call",
        json!({"name": "add", "arguments": {"a": 1}}),
    );
    assert!(invalid_params(&missing), "{mode:?}: {missing:?}");
    let unknown = call(&mut client, "tools/call", json!({"name": "nope"}));
    assert!(invalid_params(&unknown), "{mode:?}: {unknown:?}");

    exercise_prompts_resources_and_completion(&mut client, mode);

    // Progress: the client attaches a token; the server reports against it.
    let done = call(
        &mut client,
        "tools/call",
        json!({"name": "progress", "_meta": {"progressToken": "p1"}}),
    )
    .unwrap();
    assert_eq!(text(&done), "finished", "{mode:?}");
    assert!(
        eventually(|| recorder.progress.lock().unwrap().len() >= 3),
        "{mode:?}"
    );
    assert_eq!(
        *recorder.progress.lock().unwrap(),
        [1.0, 2.0, 3.0],
        "{mode:?}"
    );

    // Cancellation: the client gives up on a running call (it sends the
    // cancellation itself when its wait runs out); the tool notices.
    client.set_call_timeout(Duration::from_millis(300));
    let waited = call(&mut client, "tools/call", json!({"name": "wait"}));
    assert!(
        matches!(waited, Err(ClientError::Timeout)),
        "{mode:?}: {waited:?}"
    );
    assert!(
        eventually(saw_cancel),
        "{mode:?}: the tool never saw the cancellation"
    );

    // And the connection still works afterwards.
    client.set_call_timeout(Duration::from_secs(10));
    let again = call(
        &mut client,
        "tools/call",
        json!({"name": "add", "arguments": {"a": 1, "b": 1}}),
    )
    .unwrap();
    assert_eq!(text(&again), "2", "{mode:?}");
}

/// The "resource not found" code the negotiated revision expects.
fn not_found(mode: Mode) -> i32 {
    match mode {
        Mode::Classic => -32002,
        Mode::Stateless => -32602,
    }
}

fn read<T: Transport>(c: &mut Conn<T>, uri: &str) -> Result<String, ClientError> {
    let read = c.read_resource(uri)?;
    match read.contents.first() {
        Some(ResourceContents::Text { text, .. }) => Ok(text.clone()),
        other => panic!("not text: {other:?}"),
    }
}

/// Prompts, resources, templates and completion, as a client sees them.
fn exercise_prompts_resources_and_completion<T: Transport>(client: &mut Conn<T>, mode: Mode) {
    // Prompts: listed, fetched with arguments, required arguments enforced.
    let prompts: Vec<String> = client
        .list_prompts()
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(prompts, ["greet", "bye"], "{mode:?}");
    let greeting = call(
        client,
        "prompts/get",
        json!({"name": "greet", "arguments": {"name": "Ada"}}),
    )
    .unwrap();
    assert_eq!(
        greeting["messages"][0]["content"]["text"], "Hello, Ada!",
        "{mode:?}"
    );
    assert_eq!(greeting["messages"][0]["role"], "user", "{mode:?}");
    let missing = call(client, "prompts/get", json!({"name": "greet"}));
    assert!(invalid_params(&missing), "{mode:?}: {missing:?}");

    // Resources: four at three per page (so a second page is followed), two
    // templates, reads by exact URI and through each template.
    let resources: Vec<String> = client
        .list_resources()
        .unwrap()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(resources, ["a", "b", "c", "d"], "{mode:?}");
    let templates: Vec<String> = client
        .list_resource_templates()
        .unwrap()
        .into_iter()
        .map(|t| t.uri_template)
        .collect();
    assert_eq!(
        templates,
        ["file:///{dir}/{name}", "log://{+path}"],
        "{mode:?}"
    );
    assert_eq!(
        read(client, "mem://c").unwrap(),
        "contents of c",
        "{mode:?}"
    );
    assert_eq!(
        read(client, "file:///src/lib.rs").unwrap(),
        "src:lib.rs",
        "{mode:?}"
    );
    assert_eq!(
        read(client, "log://a/b/c.log").unwrap(),
        "a/b/c.log",
        "{mode:?}"
    );
    let gone = read(client, "mem://nope");
    assert!(
        // 2026-07-28 reports a missing resource as Invalid Params (SEP-2164).
        matches!(&gone, Err(ClientError::Rpc(e)) if e.code.0 == not_found(mode)),
        "{mode:?}: {gone:?}"
    );

    // Completion: for a prompt argument and for a template variable.
    let complete = |c: &mut Conn<T>, reference: Value, argument: &str, value: &str| {
        call(
            c,
            "completion/complete",
            json!({"ref": reference, "argument": {"name": argument, "value": value}}),
        )
    };
    let values = |r: Value| -> Vec<String> {
        r["completion"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    };
    let by_name = complete(
        client,
        json!({"type": "ref/prompt", "name": "greet"}),
        "name",
        "A",
    )
    .unwrap();
    assert_eq!(values(by_name), ["Ada", "Alan"], "{mode:?}");
    let dirs = complete(
        client,
        json!({"type": "ref/resource", "uri": "file:///{dir}/{name}"}),
        "dir",
        "d",
    )
    .unwrap();
    assert_eq!(values(dirs), ["docs"], "{mode:?}");
    let unknown = complete(
        client,
        json!({"type": "ref/prompt", "name": "nope"}),
        "name",
        "",
    );
    assert!(invalid_params(&unknown), "{mode:?}: {unknown:?}");
}

/// Classic `resources/subscribe` over a session: the server pushes what the
/// session follows on the standalone `GET` stream, which the transport opens
/// by itself. `touch` publishes an update to `mem://a` and a list change.
pub fn classic_subscribe<T: Transport>(client: &mut Conn<T>, recorder: &Recorder) {
    call(client, "resources/subscribe", json!({"uri": "mem://a"})).expect("resources/subscribe");
    // Events published before the stream connects are kept for it.
    call(client, "tools/call", json!({"name": "touch"})).unwrap();
    let heard = || {
        recorder
            .updated
            .lock()
            .unwrap()
            .contains(&"mem://a".to_owned())
            && *recorder.list_changed.lock().unwrap() >= 1
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while !heard() && Instant::now() < deadline {
        let _ = client.pump(Duration::from_millis(100));
    }
    assert!(heard(), "no resources/updated and list_changed pushed");
    call(client, "resources/unsubscribe", json!({"uri": "mem://a"}))
        .expect("resources/unsubscribe");
}
