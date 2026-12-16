//! #1318 S3: the ACP client's codec, a whole turn against a scripted fake
//! agent over a socketpair, permission answers, failure endings and the
//! `acp.log` renderer.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread::JoinHandle;

use rusty_json::{json, Value};

use crate::acp::{
    self, tools_capture_count, Client, Incoming, Render, StopReason, Turn, TurnError, Usage,
};

#[test]
fn messages_round_trip_through_the_codec() {
    let line = acp::request(3, "session/new", json!({"cwd": "/w"}));
    assert_eq!(
        Value::parse(&line).expect("json"),
        json!({"jsonrpc": "2.0", "id": 3, "method": "session/new", "params": {"cwd": "/w"}})
    );
    assert_eq!(
        acp::parse(r#"{"jsonrpc":"2.0","id":3,"result":{"sessionId":"s"}}"#),
        Ok(Incoming::Response {
            id: 3,
            outcome: Ok(json!({"sessionId": "s"}))
        })
    );
    assert_eq!(
        acp::parse(r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32000,"message":"no"}}"#),
        Ok(Incoming::Response {
            id: 4,
            outcome: Err("-32000 no".into())
        })
    );
    assert_eq!(
        acp::parse(
            r#"{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{}}"#
        ),
        Ok(Incoming::Request {
            id: json!("p1"),
            method: "session/request_permission".into(),
            params: json!({})
        })
    );
    assert_eq!(
        acp::parse(r#"{"jsonrpc":"2.0","method":"session/update","params":{"x":1}}"#),
        Ok(Incoming::Notification {
            method: "session/update".into(),
            params: json!({"x": 1})
        })
    );
    let answer = acp::answer(&json!("p1"), Err((-32601, "not offered")));
    assert_eq!(
        Value::parse(&answer).expect("json"),
        json!({"jsonrpc": "2.0", "id": "p1", "error": {"code": -32601, "message": "not offered"}})
    );
}

#[test]
fn lines_that_are_not_json_rpc_are_refused() {
    for bad in [
        "not json",
        r#"{"id":1,"result":{}}"#,
        r#"{"jsonrpc":"2.0"}"#,
        r#"{"jsonrpc":"2.0","id":"x","result":{}}"#,
    ] {
        assert!(
            matches!(acp::parse(bad), Err(TurnError::Malformed(_))),
            "{bad}"
        );
    }
}

#[test]
fn initialize_offers_no_fs_or_terminal() {
    let caps = acp::initialize_params();
    assert_eq!(caps["clientCapabilities"]["terminal"], json!(false));
    assert_eq!(
        caps["clientCapabilities"]["fs"]["readTextFile"],
        json!(false)
    );
    assert_eq!(
        caps["clientCapabilities"]["fs"]["writeTextFile"],
        json!(false)
    );
    assert_eq!(
        acp::new_session_params(Path::new("/wt/7/1")),
        json!({"cwd": "/wt/7/1", "mcpServers": []})
    );
}

fn options(kinds: &[&str]) -> Value {
    let options: Vec<Value> = kinds
        .iter()
        .map(|k| json!({"optionId": format!("id-{k}"), "name": *k, "kind": *k}))
        .collect();
    json!({"toolCall": {"title": "Edit src/main.rs"}, "options": options})
}

#[test]
fn permission_prefers_allow_once_then_allow_always_else_cancels() {
    let all = options(&["reject_once", "allow_always", "allow_once"]);
    assert_eq!(
        acp::permission_choice(&all).as_deref(),
        Some("id-allow_once")
    );
    let always = options(&["reject_once", "allow_always"]);
    assert_eq!(
        acp::permission_choice(&always).as_deref(),
        Some("id-allow_always")
    );
    assert_eq!(acp::permission_choice(&options(&["reject_once"])), None);
    assert_eq!(
        acp::permission_result(None),
        json!({"outcome": {"outcome": "cancelled"}})
    );
    assert_eq!(
        acp::permission_result(Some("id-allow_once")),
        json!({"outcome": {"outcome": "selected", "optionId": "id-allow_once"}})
    );
}

/// A scripted agent on its end of a socketpair: answers each request in
/// order with what `script` gives for it, after sending `before` lines.
/// Returns every line orch sent.
fn fake_agent(
    end: UnixStream,
    script: impl Fn(&str, &Value, &mut dyn FnMut(&str)) -> Option<Value> + Send + 'static,
) -> JoinHandle<Vec<Value>> {
    std::thread::spawn(move || {
        let mut writer = end.try_clone().expect("clone");
        let mut seen = Vec::new();
        for line in BufReader::new(end).lines() {
            let Ok(line) = line else { break };
            let msg = Value::parse(&line).expect("orch sent json");
            seen.push(msg.clone());
            let (Some(id), Some(method)) =
                (msg.get("id"), msg.get("method").and_then(Value::as_str))
            else {
                continue;
            };
            let mut send = |l: &str| {
                writeln!(writer, "{l}").expect("agent write");
            };
            let Some(result) = script(method, &msg["params"], &mut send) else {
                break;
            };
            let reply = json!({"jsonrpc": "2.0", "id": id.clone(), "result": result});
            writeln!(writer, "{}", reply.to_json_string()).expect("agent reply");
        }
        seen
    })
}

fn update(u: Value) -> String {
    acp::notification("session/update", json!({"sessionId": "s1", "update": u}))
}

fn client(orch: &UnixStream) -> Client<BufReader<UnixStream>, UnixStream, Vec<u8>> {
    Client::new(
        BufReader::new(orch.try_clone().expect("clone")),
        orch.try_clone().expect("clone"),
        Vec::new(),
    )
}

#[test]
fn a_whole_turn_runs_against_a_scripted_agent() {
    let (orch, agent) = UnixStream::pair().expect("pair");
    let agent = fake_agent(agent, |method, _params, send| match method {
        "initialize" => Some(json!({"protocolVersion": 1, "agentCapabilities": {}})),
        "session/new" => Some(json!({"sessionId": "s1"})),
        "session/prompt" => {
            send(&update(json!({
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "Reading the intent"}
            })));
            send(&update(json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "t1",
                "title": "Edit src/main.rs",
                "status": "pending"
            })));
            send(
                &acp::request(
                    90,
                    "session/request_permission",
                    options(&["allow_once", "reject_once"]),
                )
                .replace("\"id\":90", "\"id\":\"perm-1\""),
            );
            send(&acp::request(
                91,
                "fs/read_text_file",
                json!({"path": "/etc/passwd"}),
            ));
            Some(json!({
                "stopReason": "end_turn",
                "usage": {"inputTokens": 1200, "outputTokens": 340}
            }))
        }
        _ => None,
    });
    let mut c = client(&orch);
    let turn = c
        .turn(Path::new("/wt/7/1"), "Build the intent.")
        .expect("turn");
    assert_eq!(
        turn,
        Turn {
            stop: StopReason("end_turn".into()),
            usage: Some(Usage {
                tokens_in: 1200,
                tokens_out: 340
            })
        }
    );
    assert!(turn.stop.is_end_turn());
    drop(c);
    orch.shutdown(std::net::Shutdown::Both).expect("shutdown");
    let seen = agent.join().expect("agent");
    let methods: Vec<&str> = seen
        .iter()
        .filter_map(|m| m.get("method").and_then(Value::as_str))
        .collect();
    assert_eq!(methods, ["initialize", "session/new", "session/prompt"]);
    assert_eq!(seen[2]["params"]["sessionId"], json!("s1"));
    assert_eq!(
        seen[2]["params"]["prompt"][0]["text"],
        json!("Build the intent.")
    );
    // The permission answer, then the refusal of the unoffered fs call,
    // were sent between the prompt and its answer.
    let answers: Vec<&Value> = seen.iter().filter(|m| m.get("method").is_none()).collect();
    assert_eq!(answers[0]["id"], json!("perm-1"));
    assert_eq!(
        answers[0]["result"]["outcome"]["optionId"],
        json!("id-allow_once")
    );
    assert_eq!(answers[1]["id"], json!(91));
    assert_eq!(answers[1]["error"]["code"], json!(-32601));
}

#[test]
fn the_log_renders_the_turn() {
    let (orch, agent) = UnixStream::pair().expect("pair");
    let agent = fake_agent(agent, |method, _params, send| match method {
        "initialize" => Some(json!({})),
        "session/new" => Some(json!({"sessionId": "s1"})),
        "session/prompt" => {
            send(&update(json!({
                "sessionUpdate": "plan",
                "entries": [
                    {"content": "Scan drives", "status": "completed"},
                    {"content": "Group duplicates", "status": "in_progress"},
                    {"content": "Quarantine", "status": "pending"}
                ]
            })));
            for chunk in ["I'll ", "start."] {
                send(&update(json!({
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": chunk}
                })));
            }
            send(&update(json!({
                "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Run cargo test"
            })));
            send(&update(json!({
                "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed"
            })));
            send(&update(
                json!({"sessionUpdate": "available_commands_update"}),
            ));
            send(&acp::request(
                5,
                "session/request_permission",
                options(&["reject_once"]),
            ));
            Some(json!({"stopReason": "max_tokens"}))
        }
        _ => None,
    });
    let mut c = client(&orch);
    let turn = c.turn(Path::new("/w"), "go").expect("turn");
    assert_eq!(turn.usage, None, "not reported is not zero");
    assert_eq!(turn.tokens(), (0, 0));
    let log = String::from_utf8(log_of(c)).expect("utf8");
    assert_eq!(
        log,
        "[plan] [x] Scan drives\n\
         [plan] [~] Group duplicates\n\
         [plan] [ ] Quarantine\n  I'll start.\n\
         [tool] Run cargo test (pending)\n\
         [tool] t1 completed\n\
         [permission] Edit src/main.rs: cancelled (no allow option)\n\
         [usage] not reported\n\
         [stop] max_tokens\n"
    );
    orch.shutdown(std::net::Shutdown::Both).expect("shutdown");
    agent.join().expect("agent");
}

fn log_of(c: Client<BufReader<UnixStream>, UnixStream, Vec<u8>>) -> Vec<u8> {
    c.into_log()
}

#[test]
fn a_closed_socket_fails_the_turn_instead_of_hanging() {
    let (orch, agent) = UnixStream::pair().expect("pair");
    // The agent answers initialize, then dies mid-turn.
    let agent = fake_agent(agent, |method, _, _| match method {
        "initialize" => Some(json!({})),
        _ => None,
    });
    let mut c = client(&orch);
    let err = c.turn(Path::new("/w"), "go").expect_err("closed");
    assert_eq!(err, TurnError::Closed);
    agent.join().expect("agent");
}

#[test]
fn a_shutdown_from_another_thread_ends_a_waiting_turn() {
    let (orch, agent) = UnixStream::pair().expect("pair");
    // The agent never answers the prompt: the wall clock must end it.
    let agent = fake_agent(agent, |method, _, _| match method {
        "initialize" => Some(json!({})),
        "session/new" => Some(json!({"sessionId": "s1"})),
        _ => {
            std::thread::sleep(std::time::Duration::from_secs(30));
            None
        }
    });
    let killer = orch.try_clone().expect("clone");
    let wall = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        killer.shutdown(std::net::Shutdown::Both).expect("shutdown");
    });
    let mut c = client(&orch);
    assert_eq!(c.turn(Path::new("/w"), "go"), Err(TurnError::Closed));
    wall.join().expect("wall");
    drop(agent);
}

#[test]
fn a_malformed_line_or_an_error_answer_fails_the_turn() {
    let (orch, mut agent) = UnixStream::pair().expect("pair");
    writeln!(agent, "this is not json").expect("write");
    let mut c = client(&orch);
    assert!(matches!(
        c.turn(Path::new("/w"), "go"),
        Err(TurnError::Malformed(_))
    ));

    let (orch, agent) = UnixStream::pair().expect("pair");
    let agent = std::thread::spawn(move || {
        let mut lines = BufReader::new(agent.try_clone().expect("clone")).lines();
        let mut w = agent;
        let _init = lines.next();
        writeln!(
            w,
            r#"{{"jsonrpc":"2.0","id":1,"error":{{"code":-32000,"message":"auth required"}}}}"#
        )
        .expect("write");
    });
    let mut c = client(&orch);
    assert_eq!(
        c.turn(Path::new("/w"), "go"),
        Err(TurnError::Protocol(
            "initialize: -32000 auth required".into()
        ))
    );
    agent.join().expect("agent");
    // LEL `lel:1318:acp-log-records-turn-error`: the error that ended the
    // turn is in the log.
    let log = String::from_utf8(log_of(c)).expect("utf-8");
    assert_eq!(
        log,
        "[error] ACP protocol error: initialize: -32000 auth required\n"
    );
}

#[test]
fn a_prompt_error_is_logged_as_one_escaped_orch_line() {
    // The #1318 paid run: the prompt failed before any update, and the log
    // stayed empty. Agent text in the error can't forge a second line.
    let (orch, agent) = UnixStream::pair().expect("pair");
    let agent = std::thread::spawn(move || {
        let mut lines = BufReader::new(agent.try_clone().expect("clone")).lines();
        let mut w = agent;
        for (id, result) in [(1, r#"{}"#), (2, r#"{"sessionId":"s1"}"#)] {
            let _ = lines.next();
            writeln!(w, r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#).expect("write");
        }
        let _ = lines.next();
        writeln!(
            w,
            r#"{{"jsonrpc":"2.0","id":3,"error":{{"code":-32603,"message":"Unable to connect (EAI_AGAIN)\n[stop] end_turn"}}}}"#
        )
        .expect("write");
    });
    let mut c = client(&orch);
    assert!(matches!(
        c.turn(Path::new("/w"), "go"),
        Err(TurnError::Protocol(_))
    ));
    agent.join().expect("agent");
    let log = String::from_utf8(log_of(c)).expect("utf-8");
    assert_eq!(log.lines().count(), 1, "{log:?}");
    assert!(
        log.starts_with("[error] ACP protocol error: session/prompt: -32603"),
        "{log:?}"
    );
    assert!(log.contains("EAI_AGAIN"), "{log:?}");
}

#[test]
fn the_renderer_breaks_agent_text_before_other_events() {
    let mut r = Render::default();
    let chunk = |t: &str| json!({"sessionUpdate": "agent_message_chunk", "content": {"text": t}});
    assert_eq!(r.update(&chunk("half")), "  half");
    assert_eq!(
        r.update(&json!({"sessionUpdate": "tool_call", "title": "ls", "status": "in_progress"})),
        "\n[tool] ls (in_progress)\n"
    );
    assert_eq!(r.update(&chunk("whole line\n")), "  whole line\n");
    assert_eq!(
        r.end(&Turn {
            stop: StopReason("end_turn".into()),
            usage: Some(Usage {
                tokens_in: 1,
                tokens_out: 2
            })
        }),
        "[usage] in 1 out 2\n[stop] end_turn\n"
    );
    // An update with no status says nothing.
    assert_eq!(
        r.update(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "t"})),
        ""
    );
}

#[test]
fn a_line_past_the_cap_fails_without_growing_further() {
    let mut long = std::io::Cursor::new(vec![b'x'; 64]);
    assert!(matches!(
        acp::read_line(&mut long, 16),
        Err(TurnError::Malformed(e)) if e.contains("16 bytes")
    ));
    let mut ok = std::io::Cursor::new(b"0123456789abcdef\nnext\n".to_vec());
    assert_eq!(
        acp::read_line(&mut ok, 16).unwrap(),
        Some(b"0123456789abcdef".to_vec())
    );
    assert_eq!(acp::read_line(&mut ok, 16).unwrap(), Some(b"next".to_vec()));
    assert_eq!(acp::read_line(&mut ok, 16).unwrap(), None);
    // A last line with no newline still counts.
    let mut tail = std::io::Cursor::new(b"end".to_vec());
    assert_eq!(
        acp::read_line(&mut tail, 16).unwrap(),
        Some(b"end".to_vec())
    );
}

#[test]
fn agent_text_cannot_drive_the_terminal_or_forge_a_line() {
    let mut r = Render::default();
    let chunk = update(json!({"sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": "a\u{1b}[2Jb\nc\u{9b}d"}}));
    let text = r.update(&Value::parse(&chunk).unwrap()["params"]["update"]);
    assert!(
        !text.contains('\u{1b}') && !text.contains('\u{9b}'),
        "{text:?}"
    );
    assert!(
        text.contains("\\u{1b}[2J") && text.contains("b\n  c"),
        "{text:?}"
    );
    let tool = r.update(&json!({"sessionUpdate": "tool_call",
        "title": "ls\n[stop] end_turn", "status": "pending"}));
    assert_eq!(
        tool.matches('\n').count(),
        2,
        "one line after the break: {tool:?}"
    );
    assert!(tool.contains("ls\\n[stop] end_turn"));
}

#[test]
fn an_empty_chunk_keeps_the_break_before_the_next_event() {
    let mut r = Render::default();
    let chunk = |t: &str| {
        json!({"sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": t}})
    };
    assert_eq!(r.update(&chunk("abc")), "  abc");
    assert_eq!(r.update(&chunk("")), "");
    let tool = r.update(&json!({"sessionUpdate": "tool_call", "title": "t"}));
    assert_eq!(tool, "\n[tool] t (pending)\n");
}

#[test]
fn agent_text_is_indented_so_it_cannot_pass_for_an_orch_line() {
    let mut r = Render::default();
    let chunk = |t: &str| json!({"sessionUpdate": "agent_message_chunk", "content": {"text": t}});
    let forged = "hi\n[permission] rm -rf /: answered allow_once\n[stop] end_turn\n";
    let text = r.update(&chunk(forged));
    assert_eq!(
        text,
        "  hi\n  [permission] rm -rf /: answered allow_once\n  [stop] end_turn\n"
    );
    assert!(text.lines().all(|l| !l.starts_with('[')), "{text:?}");
    // A line split across chunks is indented once; blank lines stay blank.
    assert_eq!(r.update(&chunk("a")), "  a");
    assert_eq!(r.update(&chunk("b\n\nc")), "b\n\n  c");
}

#[test]
fn bidi_controls_are_escaped() {
    let text = acp::clean("a\u{202e}b\u{2066}c\u{200f}", true);
    assert_eq!(text, "a\\u{202e}b\\u{2066}c\\u{200f}");
}

#[test]
fn line_separators_and_zero_width_characters_are_escaped() {
    let text = acp::clean("ls\u{2028}[stop]\u{2029}x\u{200b}\u{2060}\u{feff}", false);
    assert_eq!(
        text,
        "ls\\u{2028}[stop]\\u{2029}x\\u{200b}\\u{2060}\\u{feff}"
    );
}

#[test]
fn usage_counts_all_input_and_refuses_a_bad_count() {
    let usage = |u: Value| acp::usage_of(&json!({"stopReason": "end_turn", "usage": u}));
    let both = |tokens_in, tokens_out| {
        Some(Usage {
            tokens_in,
            tokens_out,
        })
    };
    // claude-agent-acp's shape: cached input counts as input.
    assert_eq!(
        usage(
            json!({"inputTokens": 10, "outputTokens": 7, "cachedReadTokens": 900,
                     "cachedWriteTokens": 90, "totalTokens": 1007})
        ),
        both(1000, 7)
    );
    // No cache counts, or null ones: input alone.
    assert_eq!(
        usage(json!({"inputTokens": 11, "outputTokens": 7})),
        both(11, 7)
    );
    assert_eq!(
        usage(json!({"inputTokens": 11, "outputTokens": 7, "cachedReadTokens": null})),
        both(11, 7)
    );
    // Not reported, not zero.
    assert_eq!(acp::usage_of(&json!({"stopReason": "end_turn"})), None);
    assert_eq!(usage(json!({"outputTokens": 7})), None, "no inputTokens");
    assert_eq!(
        usage(json!({"inputTokens": 1, "outputTokens": 7, "cachedReadTokens": -3})),
        None,
        "a cache count that is not a count"
    );
    assert_eq!(
        usage(json!({"inputTokens": u64::MAX, "outputTokens": 7, "cachedWriteTokens": 1})),
        None,
        "overflow"
    );
}

/// A `Write` the test can read back after the client owns it.
#[derive(Clone, Default)]
struct Shared(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Broken;

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("full"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn tool_turn(sink: Box<dyn Write + Send>) -> Result<Turn, TurnError> {
    let (orch, agent) = UnixStream::pair().expect("pair");
    let agent = fake_agent(agent, |method, _params, send| match method {
        "initialize" => Some(json!({"protocolVersion": 1, "agentCapabilities": {}})),
        "session/new" => Some(json!({"sessionId": "s1"})),
        "session/prompt" => {
            send(&update(json!({
                "sessionUpdate": "tool_call", "toolCallId": "t1",
                "title": "mcp__gw__read", "kind": "other", "status": "pending"
            })));
            send(&update(
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed"}),
            ));
            Some(json!({"stopReason": "end_turn"}))
        }
        _ => None,
    });
    let mut c = client(&orch).with_tools(sink);
    let turn = c.turn(Path::new("/w"), "go");
    drop(c);
    orch.shutdown(std::net::Shutdown::Both).expect("shutdown");
    agent.join().expect("agent");
    turn
}

#[test]
fn tool_calls_are_captured_as_ordinal_and_kind_only() {
    let sink = Shared::default();
    tool_turn(Box::new(sink.clone())).expect("turn");
    let got = String::from_utf8(sink.0.lock().expect("lock").clone()).expect("utf8");
    let lines: Vec<&str> = got.lines().collect();
    assert_eq!(lines.len(), 2, "one tool_call and the seal: {got}");
    assert_eq!(
        Value::parse(lines[0]).expect("json"),
        json!({"n": 0, "kind": "other"})
    );
    assert_eq!(
        Value::parse(lines[1]).expect("json"),
        json!({"end": true, "records": 1})
    );
    assert_eq!(tools_capture_count(&got), Some(1));
}

#[test]
fn only_a_sealed_matching_capture_counts() {
    let rec = |n: u32| format!("{{\"n\":{n},\"kind\":\"read\"}}\n");
    let seal = |n: u32| format!("{{\"end\":true,\"records\":{n}}}\n");
    assert_eq!(tools_capture_count(&seal(0)), Some(0));
    assert_eq!(tools_capture_count(&(rec(0) + &rec(1) + &seal(2))), Some(2));
    // Unsealed prefix, truncated seal, count mismatch, seal not last, junk.
    assert_eq!(tools_capture_count(&(rec(0) + &rec(1))), None);
    assert_eq!(tools_capture_count(&(rec(0) + "{\"end\":tr")), None);
    assert_eq!(tools_capture_count(&(rec(0) + &seal(2))), None);
    assert_eq!(tools_capture_count(&(rec(0) + &seal(0) + &rec(1))), None);
    assert_eq!(tools_capture_count(&(rec(1) + &seal(1))), None);
    assert_eq!(tools_capture_count(&(rec(0) + "junk\n" + &seal(2))), None);
    assert_eq!(tools_capture_count(""), None);
    // A line that is both a record and a seal, or a seal with extra fields.
    let both = "{\"end\":true,\"records\":0,\"n\":0,\"kind\":\"read\"}\n";
    assert_eq!(tools_capture_count(both), None);
    assert_eq!(tools_capture_count(&(both.to_owned() + &seal(1))), None);
    assert_eq!(
        tools_capture_count("{\"n\":0,\"kind\":\"read\",\"x\":1}\n{\"end\":true,\"records\":1}\n"),
        None
    );
}

#[test]
fn no_agent_text_is_persisted() {
    let sink = Shared::default();
    let (orch, agent) = UnixStream::pair().expect("pair");
    let agent = fake_agent(agent, |method, _p, send| match method {
        "initialize" => Some(json!({"protocolVersion": 1, "agentCapabilities": {}})),
        "session/new" => Some(json!({"sessionId": "s1"})),
        "session/prompt" => {
            for (title, kind, id) in [
                ("mcp__gw__read", "read", "t-1"),
                ("Read /home/u/.ssh/id_rsa", "weird", "sk-secret"),
                ("mcp__gw__read {\"token\":\"sk-1\"}", "execute", "x y"),
            ] {
                send(&update(json!({
                    "sessionUpdate": "tool_call", "toolCallId": id, "title": title, "kind": kind
                })));
            }
            Some(json!({"stopReason": "end_turn"}))
        }
        _ => None,
    });
    let mut c = client(&orch).with_tools(Box::new(sink.clone()));
    c.turn(Path::new("/w"), "go").expect("turn");
    drop(c);
    orch.shutdown(std::net::Shutdown::Both).expect("shutdown");
    agent.join().expect("agent");
    let got = String::from_utf8(sink.0.lock().expect("lock").clone()).expect("utf8");
    let rows: Vec<Value> = got
        .lines()
        .map(|l| Value::parse(l).expect("json"))
        .collect();
    assert_eq!(
        rows,
        [
            json!({"n": 0, "kind": "read"}),
            json!({"n": 1, "kind": "unrecognized"}),
            json!({"n": 2, "kind": "execute"}),
            json!({"end": true, "records": 3}),
        ]
    );
    assert!(!got.contains("ssh") && !got.contains("sk-") && !got.contains("mcp__"));
}

#[test]
fn the_sink_stops_at_the_record_cap() {
    let sink = Shared::default();
    let (orch, agent) = UnixStream::pair().expect("pair");
    let agent = fake_agent(agent, |method, _p, send| match method {
        "initialize" => Some(json!({"protocolVersion": 1, "agentCapabilities": {}})),
        "session/new" => Some(json!({"sessionId": "s1"})),
        "session/prompt" => {
            for n in 0..4200 {
                send(&update(
                    json!({"sessionUpdate": "tool_call", "toolCallId": format!("t{n}")}),
                ));
            }
            Some(json!({"stopReason": "end_turn"}))
        }
        _ => None,
    });
    let mut c = client(&orch).with_tools(Box::new(sink.clone()));
    c.turn(Path::new("/w"), "go").expect("turn");
    drop(c);
    orch.shutdown(std::net::Shutdown::Both).expect("shutdown");
    agent.join().expect("agent");
    assert_eq!(
        sink.0
            .lock()
            .expect("lock")
            .iter()
            .filter(|b| **b == b'\n')
            .count(),
        4096,
        "past the cap the sink is dropped and never sealed"
    );
}

#[test]
fn a_failing_tools_sink_never_fails_the_turn() {
    assert!(tool_turn(Box::new(Broken)).is_ok());
}
