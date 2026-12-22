#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The demo's acceptance suite: the first-party blocking client
//! (`rusty_mcp_client_native`) against the demo over real Streamable HTTP.
//! Ported from the demo's earlier tests, whose assertions these are; they
//! used an in-memory pipe to an `rmcp` server, then an `rmcp` client.
//! `subscriptions/listen` is a long-lived call the blocking client does not
//! carry, so those tests read the event stream from a raw socket.

#[path = "../src/demo.rs"]
mod demo;

use rusty_mcp_client_native::json::{Value, json};
use rusty_mcp_client_native::proto::{ClientCapabilities, Wire};
use rusty_mcp_client_native::{
    Client, ClientConfig, ClientError, HttpConfig as ClientHttp, HttpTransport, NoHandler,
};
use rusty_mcp_server::{HttpConfig, bind_http};
use rusty_serve::{Limits, ShutdownHandle};
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Conn = Client<HttpTransport, NoHandler>;

/// What a test client declares and speaks.
#[derive(Clone, Copy)]
struct Pinned {
    /// `None` for the newest (stateless) revision.
    version: Option<&'static str>,
    tasks: bool,
    /// Declare the `elicitation` capability. The original MRTR tests do not,
    /// and the old scaffold asked anyway; this server follows the spec and
    /// only asks a client that said it can be asked.
    elicitation: bool,
}

const NEWEST: Pinned = Pinned {
    version: None,
    tasks: false,
    elicitation: false,
};

/// A running demo server; stops when dropped.
struct Demo {
    addr: SocketAddr,
    url: String,
    stop: ShutdownHandle,
}

impl Drop for Demo {
    fn drop(&mut self) {
        self.stop.shutdown();
    }
}

fn start() -> Demo {
    let http = bind_http(
        Arc::new(demo::demo_server().unwrap()),
        "127.0.0.1:0".parse().unwrap(),
        HttpConfig::default(),
        Limits::default(),
    )
    .unwrap();
    let addr = http.local_addr().unwrap();
    let url = format!("http://{addr}/mcp");
    let stop = http.shutdown_handle().unwrap();
    std::thread::spawn(move || http.run().unwrap());
    Demo { addr, url, stop }
}

fn connect_with(demo: &Demo, pinned: Pinned) -> Conn {
    let mut config = ClientConfig::new("acceptance", "0.1.0");
    config.versions.retain(|v| match pinned.version {
        None => v.is_stateless(),
        Some(only) => v.as_str() == only,
    });
    let mut caps = json!({});
    if pinned.tasks {
        caps["extensions"] = json!({ "io.modelcontextprotocol/tasks": {} });
    }
    if pinned.elicitation {
        caps["elicitation"] = json!({ "form": {} });
    }
    config.capabilities = ClientCapabilities::from_value(&caps).expect("caps");
    let transport = HttpTransport::new(ClientHttp::new(demo.url.clone())).unwrap();
    Client::connect(transport, config, NoHandler, Duration::from_secs(10)).expect("client connects")
}

fn connect(demo: &Demo) -> Conn {
    connect_with(demo, NEWEST)
}

/// `tools/call` answered as the server answered it (a result, a task handle
/// or a request for input), as raw JSON.
fn call_once(client: &mut Conn, name: &str, args: Value) -> Result<Value, ClientError> {
    client.call(
        "tools/call",
        Some(json!({ "name": name, "arguments": args })),
    )
}

/// A completed call's result.
fn call(client: &mut Conn, name: &str, args: Value) -> Value {
    let result = call_once(client, name, args).expect("call");
    assert_ne!(result["resultType"], "task", "{result:?}");
    result
}

fn structured(result: &Value) -> &Value {
    let content = &result["structuredContent"];
    assert!(!content.is_null(), "tool should return structured content");
    content
}

fn first_text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().expect("text content")
}

fn all_tool_names(client: &mut Conn) -> Vec<String> {
    let mut names: Vec<String> = client
        .list_tools()
        .expect("tools/list")
        .into_iter()
        .map(|t| t.name)
        .collect();
    names.sort();
    names
}

const ALL_TOOLS: [&str; 7] = [
    "add",
    "countdown",
    "divide",
    "drop_table",
    "slugify",
    "text_stats",
    "touch_resource",
];

// ---- tools.rs ---------------------------------------------------------

mod tools {
    use super::*;

    #[test]
    fn lists_tools_from_every_router() {
        let demo = start();
        let mut client = connect(&demo);
        assert_eq!(all_tool_names(&mut client), ALL_TOOLS);
        for tool in client.list_tools().unwrap() {
            assert!(
                tool.description.as_ref().is_some_and(|d| !d.is_empty()),
                "tool {} is missing a description",
                tool.name
            );
        }
    }

    #[test]
    fn list_tools_carries_cache_hints() {
        let demo = start();
        let mut client = connect(&demo);
        let tools = client.call("tools/list", Some(json!({}))).unwrap();
        assert_eq!(
            client.session().negotiated().map(|v| v.as_str()),
            Some("2026-07-28")
        );
        assert!(
            tools["ttlMs"].as_u64().is_some(),
            "expected a ttlMs cache hint"
        );
        assert!(
            tools["cacheScope"].as_str().is_some(),
            "expected a cacheScope hint"
        );
    }

    #[test]
    fn add_returns_structured_output() {
        let demo = start();
        let mut client = connect(&demo);
        let result = call(&mut client, "add", json!({ "a": 2, "b": 40 }));
        assert_ne!(result["isError"], true);
        assert_eq!(structured(&result)["sum"], 42);
    }

    #[test]
    fn state_is_shared_across_calls() {
        let demo = start();
        let mut client = connect(&demo);
        let mut seen = Vec::new();
        for _ in 0..3 {
            let result = call(&mut client, "add", json!({ "a": 1, "b": 1 }));
            seen.push(structured(&result)["calls"].as_u64().expect("calls"));
        }
        assert_eq!(seen, vec![1, 2, 3]);
    }

    #[test]
    fn divide_reports_quotient_and_remainder() {
        let demo = start();
        let mut client = connect(&demo);
        let result = call(&mut client, "divide", json!({ "a": 17, "b": 5 }));
        let value = structured(&result);
        assert_eq!(value["quotient"], 3);
        assert_eq!(value["remainder"], 2);
    }

    #[test]
    fn divide_by_zero_is_a_protocol_error() {
        let demo = start();
        let mut client = connect(&demo);
        let err = call_once(&mut client, "divide", json!({ "a": 1, "b": 0 }))
            .expect_err("divide by zero should fail");
        assert!(err.to_string().contains("divide by zero"), "{err}");
    }

    #[test]
    fn add_overflow_is_rejected_rather_than_panicking() {
        let demo = start();
        let mut client = connect(&demo);
        let err = call_once(&mut client, "add", json!({ "a": i64::MAX, "b": 1 }))
            .expect_err("overflow should fail");
        assert!(err.to_string().contains("overflow"), "{err}");
        assert_eq!(all_tool_names(&mut client).len(), 7);
    }

    #[test]
    fn text_tools_work() {
        let demo = start();
        let mut client = connect(&demo);
        let slug = call(
            &mut client,
            "slugify",
            json!({ "text": "Hello, MCP World!" }),
        );
        assert_eq!(first_text(&slug), "hello-mcp-world");
        let stats = call(
            &mut client,
            "text_stats",
            json!({ "text": "one two\nthree" }),
        );
        let value = structured(&stats);
        assert_eq!(value["words"], 3);
        assert_eq!(value["lines"], 2);
    }

    #[test]
    fn older_clients_still_negotiate_down() {
        let demo = start();
        let pinned = Pinned {
            version: Some("2025-11-25"),
            ..NEWEST
        };
        let mut client = connect_with(&demo, pinned);
        assert_eq!(
            client.session().negotiated().map(|v| v.as_str()),
            Some("2025-11-25")
        );
        let result = call(&mut client, "add", json!({ "a": 20, "b": 22 }));
        assert_eq!(structured(&result)["sum"], 42);
    }
}

// ---- tasks.rs ---------------------------------------------------------

mod tasks {
    use super::*;

    const TASKS: Pinned = Pinned {
        tasks: true,
        ..NEWEST
    };

    fn countdown(client: &mut Conn, steps: u32) -> Value {
        call_once(client, "countdown", json!({ "steps": steps })).expect("call countdown")
    }

    /// Polls `tasks/get` until the task is terminal; its final status.
    fn settle(client: &mut Conn, id: &str, wait_ms: u64) -> Option<String> {
        for _ in 0..100 {
            let got = client
                .call("tasks/get", Some(json!({ "taskId": id })))
                .expect("tasks/get");
            let status = got["status"].as_str().expect("status");
            if matches!(status, "completed" | "failed" | "cancelled") {
                return Some(status.to_owned());
            }
            std::thread::sleep(Duration::from_millis(wait_ms));
        }
        None
    }

    #[test]
    fn a_task_capable_client_gets_a_handle_and_polls_it_to_completion() {
        let demo = start();
        let mut client = connect_with(&demo, TASKS);
        let response = countdown(&mut client, 3);
        assert_eq!(response["resultType"], "task", "{response:?}");
        assert_eq!(response["status"], "working");
        let interval = response["pollIntervalMs"].as_u64().unwrap_or(50).min(100);
        let id = response["taskId"].as_str().unwrap();
        assert_eq!(
            settle(&mut client, id, interval).as_deref(),
            Some("completed")
        );
    }

    #[test]
    fn a_client_without_the_extension_gets_a_plain_result() {
        let demo = start();
        let mut client = connect(&demo);
        let response = countdown(&mut client, 1);
        assert_ne!(response["resultType"], "task", "{response:?}");
        assert_eq!(first_text(&response), "counted down 1 steps");
    }

    #[test]
    fn fast_tools_stay_inline_even_for_task_capable_clients() {
        let demo = start();
        let mut client = connect_with(&demo, TASKS);
        let response = call_once(&mut client, "add", json!({ "a": 2, "b": 40 })).unwrap();
        assert_ne!(response["resultType"], "task", "{response:?}");
        assert_eq!(structured(&response)["sum"], 42);
    }

    #[test]
    fn a_cancelled_task_settles_as_cancelled() {
        let demo = start();
        let mut client = connect_with(&demo, TASKS);
        let response = countdown(&mut client, 100);
        let id = response["taskId"].as_str().expect("a task handle");
        client
            .call("tasks/cancel", Some(json!({ "taskId": id })))
            .expect("tasks/cancel is acknowledged");
        assert_eq!(settle(&mut client, id, 20).as_deref(), Some("cancelled"));
    }

    #[test]
    fn the_server_advertises_the_tasks_extension() {
        let demo = start();
        let client = connect_with(&demo, TASKS);
        let caps = client.session().server_capabilities().expect("server info");
        assert!(
            caps.to_json().contains("io.modelcontextprotocol/tasks"),
            "no tasks extension"
        );
    }

    #[test]
    fn an_unknown_task_id_is_an_error() {
        let demo = start();
        let mut client = connect_with(&demo, TASKS);
        assert!(
            client
                .call("tasks/get", Some(json!({ "taskId": "no-such-task" })))
                .is_err()
        );
    }

    #[test]
    fn tasks_list_still_reports_every_tool() {
        let demo = start();
        let mut client = connect_with(&demo, TASKS);
        assert_eq!(all_tool_names(&mut client), ALL_TOOLS);
    }
}

// ---- mrtr.rs ----------------------------------------------------------

mod mrtr {
    use super::*;

    /// The demo's `connect`, plus the `elicitation` capability.
    fn connect(demo: &Demo) -> Conn {
        connect_with(
            demo,
            Pinned {
                elicitation: true,
                ..NEWEST
            },
        )
    }

    fn answer(key: &str, action: &str, confirm: Option<bool>) -> Value {
        let mut result = json!({ "action": action });
        if let Some(confirm) = confirm {
            result["content"] = json!({ "confirm": confirm });
        }
        let mut responses = Value::object();
        responses.insert(key, result);
        responses
    }

    /// `drop_table` once, with whatever answers and state the caller echoes.
    fn drop_table(
        client: &mut Conn,
        table: &str,
        state: Option<&str>,
        responses: Option<Value>,
    ) -> Result<Value, ClientError> {
        let mut params = json!({ "name": "drop_table", "arguments": { "table": table } });
        if let Some(state) = state {
            params["requestState"] = state.into();
        }
        if let Some(responses) = responses {
            params["inputResponses"] = responses;
        }
        client.call("tools/call", Some(params))
    }

    /// The first call: the server asks. Returns the question's key and the state.
    fn ask(client: &mut Conn, table: &str) -> (String, String) {
        let response = drop_table(client, table, None, None).expect("call drop_table");
        assert_eq!(response["resultType"], "input_required", "{response:?}");
        let (key, request) = response["inputRequests"]
            .as_object()
            .expect("input requests")
            .iter()
            .next()
            .map(|(k, v)| (k.clone(), v.clone()))
            .expect("one request");
        assert_eq!(request["method"], "elicitation/create", "{request:?}");
        let message = request["params"]["message"]
            .as_str()
            .expect("a form message");
        assert!(message.contains(table), "prompt should name the table");
        assert_ne!(
            request["params"]["mode"], "url",
            "expected a form elicitation"
        );
        let state = response["requestState"].as_str().expect("request state");
        (key, state.to_owned())
    }

    fn text_of(response: &Value) -> &str {
        assert_ne!(response["resultType"], "input_required", "{response:?}");
        first_text(response)
    }

    #[test]
    fn the_first_call_asks_instead_of_acting() {
        let demo = start();
        let mut client = connect(&demo);
        let (key, state) = ask(&mut client, "users");
        assert!(!key.is_empty());
        assert!(
            !state.is_empty(),
            "the server must hand back a request state"
        );
    }

    #[test]
    fn confirming_completes_the_operation() {
        let demo = start();
        let mut client = connect(&demo);
        let (key, state) = ask(&mut client, "users");
        let reply = answer(&key, "accept", Some(true));
        let response = drop_table(&mut client, "users", Some(&state), Some(reply)).unwrap();
        assert_eq!(text_of(&response), "dropped `users`");
    }

    #[test]
    fn declining_leaves_it_alone() {
        let demo = start();
        let mut client = connect(&demo);
        let (key, state) = ask(&mut client, "users");
        let reply = answer(&key, "decline", None);
        let response = drop_table(&mut client, "users", Some(&state), Some(reply)).unwrap();
        assert_eq!(text_of(&response), "left `users` alone");
    }

    #[test]
    fn accepting_with_confirm_false_is_not_consent() {
        let demo = start();
        let mut client = connect(&demo);
        let (key, state) = ask(&mut client, "users");
        let reply = answer(&key, "accept", Some(false));
        let response = drop_table(&mut client, "users", Some(&state), Some(reply)).unwrap();
        assert_eq!(text_of(&response), "left `users` alone");
    }

    #[test]
    fn a_tampered_request_state_is_rejected() {
        let demo = start();
        let mut client = connect(&demo);
        let (key, state) = ask(&mut client, "users");
        let mut tampered = state.clone();
        let last = tampered.pop().expect("non-empty");
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        let reply = answer(&key, "accept", Some(true));
        assert!(
            drop_table(&mut client, "users", Some(&tampered), Some(reply)).is_err(),
            "a forged state must not be honoured"
        );
    }

    #[test]
    fn the_confirmed_table_comes_from_the_sealed_state() {
        let demo = start();
        let mut client = connect(&demo);
        let (key, state) = ask(&mut client, "users");
        let reply = answer(&key, "accept", Some(true));
        // The table is changed by the client between rounds.
        let response = drop_table(&mut client, "orders", Some(&state), Some(reply)).unwrap();
        assert_eq!(text_of(&response), "dropped `users`");
    }

    #[test]
    fn answers_without_a_request_state_are_rejected() {
        let demo = start();
        let mut client = connect(&demo);
        let reply = answer("confirm-drop", "accept", Some(true));
        assert!(
            drop_table(&mut client, "users", None, Some(reply)).is_err(),
            "answers with no state must not be silently restarted"
        );
    }
}

// ---- resources_and_prompts.rs ----------------------------------------

mod resources_and_prompts {
    use super::*;

    fn read(client: &mut Conn, uri: &str) -> Result<(String, Value), ClientError> {
        let raw = client.call("resources/read", Some(json!({ "uri": uri })))?;
        let text = raw["contents"][0]["text"].as_str().expect("text contents");
        Ok((text.to_owned(), raw))
    }

    #[test]
    fn advertises_resource_and_prompt_capabilities() {
        let demo = start();
        let client = connect(&demo);
        let caps = client.session().server_capabilities().expect("server info");
        assert!(caps.resources.is_some());
        assert!(caps.prompts.is_some());
    }

    #[test]
    fn lists_resources_with_cache_hints() {
        let demo = start();
        let mut client = connect(&demo);
        let list = client.call("resources/list", Some(json!({}))).unwrap();
        let mut names: Vec<_> = list["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["demo-config", "uptime"].map(String::from).to_vec());
        assert!(list["ttlMs"].as_u64().is_some(), "missing ttlMs");
        assert!(list["cacheScope"].as_str().is_some(), "missing cacheScope");
    }

    #[test]
    fn lists_resource_templates() {
        let demo = start();
        let mut client = connect(&demo);
        let list = client
            .call("resources/templates/list", Some(json!({})))
            .expect("resources/templates/list");
        let templates = list["resourceTemplates"].as_array().unwrap();
        assert_eq!(templates.len(), 1);
        assert_eq!(templates[0]["uriTemplate"], "db://tables/{table}");
        assert!(list["ttlMs"].as_u64().is_some());
    }

    #[test]
    fn reads_a_static_resource() {
        let demo = start();
        let mut client = connect(&demo);
        let (text, raw) = read(&mut client, "config://demo").expect("resources/read");
        assert!(text.contains("\"greeting\""), "unexpected body: {text}");
        assert!(
            raw["ttlMs"].as_u64().is_some(),
            "read results carry cache hints too"
        );
    }

    #[test]
    fn reads_a_generated_resource() {
        let demo = start();
        let mut client = connect(&demo);
        let (text, _) = read(&mut client, "status://uptime").expect("resources/read");
        assert!(text.ends_with(" seconds"));
    }

    #[test]
    fn reads_through_a_uri_template() {
        let demo = start();
        let mut client = connect(&demo);
        let (text, _) = read(&mut client, "db://tables/users").expect("resources/read");
        let body = Value::parse(&text).expect("json body");
        assert_eq!(body["table"], "users");
        assert_eq!(body["columns"][0], "id");
    }

    #[test]
    fn an_unknown_resource_is_an_error() {
        let demo = start();
        let mut client = connect(&demo);
        assert!(read(&mut client, "config://nope").is_err());
    }

    #[test]
    fn a_template_variable_cannot_traverse_out_of_its_namespace() {
        let demo = start();
        let mut client = connect(&demo);
        assert!(read(&mut client, "db://tables/../../etc/passwd").is_err());
    }

    #[test]
    fn an_unknown_table_reports_bad_parameters() {
        let demo = start();
        let mut client = connect(&demo);
        let err = read(&mut client, "db://tables/nonexistent").expect_err("unknown table");
        assert!(err.to_string().contains("no such table"), "{err}");
    }

    #[test]
    fn lists_prompts_with_descriptions() {
        let demo = start();
        let mut client = connect(&demo);
        let page = client.call("prompts/list", Some(json!({}))).unwrap();
        assert!(
            page["ttlMs"].as_u64().is_some(),
            "prompts/list carries cache hints"
        );
        let mut prompts = client.list_prompts().expect("prompts/list");
        prompts.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = prompts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["explain-error", "summarize"]);
        for prompt in &prompts {
            assert!(
                prompt.description.as_ref().is_some_and(|d| !d.is_empty()),
                "prompt {} needs a description",
                prompt.name
            );
        }
    }

    #[test]
    fn gets_a_prompt_with_arguments() {
        let demo = start();
        let mut client = connect(&demo);
        let result = client
            .get_prompt(
                "summarize",
                Some(json!({ "text": "war and peace", "sentences": 2 })),
            )
            .expect("prompts/get");
        assert_eq!(result.messages.len(), 1);
        let rendered = format!("{:?}", result.messages[0]);
        assert!(rendered.contains("war and peace"), "{rendered}");
        assert!(rendered.contains("about 2 sentences"), "{rendered}");
    }

    #[test]
    fn an_optional_prompt_argument_may_be_omitted() {
        let demo = start();
        let mut client = connect(&demo);
        let result = client
            .get_prompt("explain-error", Some(json!({ "error": "segfault" })))
            .expect("prompts/get without the optional argument");
        let rendered = format!("{:?}", result.messages[0]);
        assert!(rendered.contains("segfault"), "{rendered}");
    }

    #[test]
    fn tools_still_work_alongside_resources_and_prompts() {
        let demo = start();
        let mut client = connect(&demo);
        assert_eq!(all_tool_names(&mut client).len(), 7);
    }
}

// ---- subscriptions.rs -------------------------------------------------

mod subscriptions {
    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// An open `subscriptions/listen` stream, read from a raw socket: the
    /// blocking client has one call in flight at a time.
    struct Listener {
        stream: TcpStream,
        buffered: String,
    }

    impl Listener {
        /// Opens the stream and waits for the acknowledgement.
        fn open(demo: &Demo, filter: &str) -> Self {
            let body = format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"subscriptions/listen","params":{{"notifications":{filter},"_meta":{{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{{}}}}}}}}"#
            );
            let mut stream = TcpStream::connect(demo.addr).expect("connects");
            let request = format!(
                "POST /mcp HTTP/1.1\r\nHost: {}\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: subscriptions/listen\r\nContent-Length: {}\r\n\r\n{body}",
                demo.addr,
                body.len()
            );
            stream.write_all(request.as_bytes()).unwrap();
            let mut listener = Self {
                stream,
                buffered: String::new(),
            };
            let ack = listener
                .next(TIMEOUT)
                .expect("subscriptions/listen is acknowledged");
            assert_eq!(
                ack["method"], "notifications/subscriptions/acknowledged",
                "{ack:?}"
            );
            listener
        }

        /// The next event's JSON, or `None` if the stream stays open and quiet for
        /// `wait`. A closed or failed stream panics.
        fn next(&mut self, wait: Duration) -> Option<Value> {
            let deadline = Instant::now() + wait;
            loop {
                if let Some(at) = self.buffered.find("data: ") {
                    let rest = &self.buffered[at + 6..];
                    if let Some(end) = rest.find('\n') {
                        let event = Value::parse(rest[..end].trim()).expect("an SSE event");
                        self.buffered.drain(..at + 6 + end + 1);
                        return Some(event);
                    }
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return None;
                }
                self.stream.set_read_timeout(Some(left)).unwrap();
                let mut buf = [0u8; 2048];
                match self.stream.read(&mut buf) {
                    Ok(0) => panic!("the subscription stream was closed"),
                    Ok(n) => self.buffered.push_str(&String::from_utf8_lossy(&buf[..n])),
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                        return None;
                    }
                    Err(e) => panic!("the subscription stream failed: {e}"),
                }
            }
        }
    }

    fn touch(client: &mut Conn, uri: &str) -> Value {
        call(client, "touch_resource", json!({ "uri": uri }))
    }

    #[test]
    fn a_change_published_in_the_server_reaches_a_listening_client() {
        let demo = start();
        let mut client = connect(&demo);
        let mut subscription = Listener::open(&demo, r#"{"resourcesListChanged":true}"#);
        touch(&mut client, "config://demo");
        let notification = subscription
            .next(TIMEOUT)
            .expect("a notification should arrive");
        assert_eq!(
            notification["method"], "notifications/resources/list_changed",
            "unexpected notification: {notification:?}"
        );
    }

    #[test]
    fn a_client_only_receives_the_categories_it_asked_for() {
        let demo = start();
        let mut client = connect(&demo);
        let mut subscription =
            Listener::open(&demo, r#"{"resourceSubscriptions":["config://demo"]}"#);
        touch(&mut client, "config://demo");
        let notification = subscription
            .next(TIMEOUT)
            .expect("a notification should arrive");
        assert_eq!(
            notification["method"], "notifications/resources/updated",
            "expected a resource update, got {notification:?}"
        );
        assert_eq!(notification["params"]["uri"], "config://demo");
    }

    #[test]
    fn a_resource_update_for_another_uri_is_not_delivered() {
        let demo = start();
        let mut client = connect(&demo);
        let mut subscription =
            Listener::open(&demo, r#"{"resourceSubscriptions":["config://demo"]}"#);
        touch(&mut client, "status://uptime");
        let quiet = subscription.next(Duration::from_millis(300));
        assert!(
            quiet.is_none(),
            "no notification should have arrived: {quiet:?}"
        );
    }

    #[test]
    fn several_clients_each_get_their_own_notifications() {
        let demo = start();
        let mut client = connect(&demo);
        let mut first = Listener::open(&demo, r#"{"resourcesListChanged":true}"#);
        let mut second = Listener::open(&demo, r#"{"resourcesListChanged":true}"#);
        touch(&mut client, "config://demo");
        for (label, subscription) in [("first", &mut first), ("second", &mut second)] {
            let notification = subscription
                .next(TIMEOUT)
                .unwrap_or_else(|| panic!("{label} subscription should have received it"));
            assert_eq!(
                notification["method"],
                "notifications/resources/list_changed"
            );
        }
    }

    #[test]
    fn an_unadvertised_category_is_dropped_from_the_filter() {
        let demo = start();
        // Opening waits for the acknowledgement, so this fails if it never comes.
        let _subscription = Listener::open(&demo, r#"{"promptsListChanged":true}"#);
    }

    #[test]
    fn the_tool_reports_how_many_listeners_it_reached() {
        let demo = start();
        let mut client = connect(&demo);
        let before = touch(&mut client, "config://demo");
        assert!(first_text(&before).contains("0 listener"), "{before:?}");
        let _subscription = Listener::open(&demo, r#"{"resourcesListChanged":true}"#);
        let after = touch(&mut client, "config://demo");
        assert!(first_text(&after).contains("1 listener"), "{after:?}");
    }
}
