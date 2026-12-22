//! Golden wire fixtures. Each fixture below was checked once against `rmcp`
//! 3.1's serde model (the wire format the MCP crates spoke when this suite was
//! an `rmcp` differential test; ADR-0002 retires it as a dependency), so the
//! text is the recorded wire form: this crate must decode it and re-encode it
//! unchanged, and must refuse the recorded malformed inputs.

use rusty_mcp_proto::{
    AcknowledgedParams, CallToolParams, CallToolResponse, CallToolResult, CancelledParams,
    ClientCapabilities, CompleteParams, CompleteResult, ContentBlock, CreateTaskResult,
    DiscoverResult, ElicitParams, ElicitResult, ErrorData, GetPromptParams, GetPromptResult,
    GetTaskResult, Implementation, InitializeParams, InitializeResult, InputRequiredResult,
    ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    ListenParams, ListenResult, Outcome, PaginatedParams, ProgressParams, Prompt,
    ReadResourceParams, ReadResourceResult, RequestMeta, Resource, ResourceContents,
    ResourceTemplate, ResourceUpdatedParams, ServerCapabilities, SubscribeParams, TaskAckResult,
    TaskIdParams, TaskStatusParams, Tool, UpdateTaskParams, Wire,
};

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).expect("fixture is JSON")
}

/// `text` is a recorded wire form: it survives this crate unchanged.
fn agree<T: Wire>(text: &str) {
    let ours = T::from_json(text).unwrap_or_else(|e| panic!("decode {text}: {e}"));
    assert_eq!(
        json(&ours.to_json()),
        json(text),
        "re-encoding changed the fixture"
    );
}

/// `text` is a recorded malformed input: this crate refuses it.
fn both_refuse<T: Wire>(text: &str) {
    assert!(T::from_json(text).is_err(), "this crate accepted {text}");
}

// Annotation priorities use binary-exact values (0.5, 0.25, 1.0): `rmcp` kept
// `priority` as `f32`, so it re-encoded 0.2 as 0.20000000298. This crate keeps
// annotations as raw JSON and forwards 0.2 untouched, which is the safer side.

const SCHEMA: &str = r#"{"type":"object","properties":{"a":{"type":"integer"}},"required":["a"]}"#;

#[test]
fn tool_minimal_and_full() {
    agree::<Tool>(&format!(r#"{{"name":"add","inputSchema":{SCHEMA}}}"#));
    agree::<Tool>(&format!(
        r#"{{"name":"add","title":"Add","description":"Adds.","inputSchema":{SCHEMA},
        "outputSchema":{SCHEMA},"annotations":{{"readOnlyHint":true}},
        "icons":[{{"src":"https://x/i.png"}}],"_meta":{{"k":1}}}}"#
    ));
}

#[test]
fn tool_refusals() {
    both_refuse::<Tool>(r#"{"name":"add"}"#);
    both_refuse::<Tool>(&format!(r#"{{"inputSchema":{SCHEMA}}}"#));
}

#[test]
fn list_tools_with_paging_and_cache_hints() {
    let tool = format!(r#"{{"name":"add","inputSchema":{SCHEMA}}}"#);
    agree::<ListToolsResult>(&format!(r#"{{"tools":[{tool}]}}"#));
    agree::<ListToolsResult>(&format!(
        r#"{{"resultType":"complete","tools":[{tool}],"nextCursor":"abc","ttlMs":0,"cacheScope":"public","_meta":{{"a":1}}}}"#
    ));
    both_refuse::<ListToolsResult>(r#"{"nextCursor":"abc"}"#);
}

#[test]
fn negative_ttl_is_clamped() {
    let text = r#"{"tools":[],"ttlMs":-5}"#;
    let ours = ListToolsResult::from_json(text).expect("decodes");
    assert_eq!(ours.paging.ttl_ms, Some(0));
}

#[test]
fn call_tool_params() {
    agree::<CallToolParams>(r#"{"name":"add"}"#);
    agree::<CallToolParams>(
        r#"{"name":"add","arguments":{"a":1,"b":2},"inputResponses":{"q":{"action":"accept"}},
        "requestState":"opaque","_meta":{"progressToken":"t1"}}"#,
    );
    both_refuse::<CallToolParams>(r#"{"arguments":{}}"#);
    both_refuse::<CallToolParams>(r#"{"name":"add","arguments":[1]}"#);
}

#[test]
fn call_tool_result_variants() {
    agree::<CallToolResult>(r#"{"content":[{"type":"text","text":"3"}]}"#);
    agree::<CallToolResult>(
        r#"{"resultType":"complete","content":[{"type":"text","text":"3"}],
        "structuredContent":{"sum":3},"isError":false,"_meta":{"k":"v"}}"#,
    );
    agree::<CallToolResult>(r#"{"content":[{"type":"text","text":"boom"}],"isError":true}"#);
}

#[test]
fn content_blocks() {
    for text in [
        r#"{"type":"text","text":"hi"}"#,
        r#"{"type":"text","text":"hi","annotations":{"audience":["user"],"priority":0.5},"_meta":{"a":1}}"#,
        r#"{"type":"image","data":"aGk=","mimeType":"image/png"}"#,
        r#"{"type":"audio","data":"aGk=","mimeType":"audio/wav","annotations":{"priority":1.0}}"#,
        r#"{"type":"resource","resource":{"uri":"file:///a","mimeType":"text/plain","text":"x"}}"#,
        r#"{"type":"resource","resource":{"uri":"file:///a","blob":"aGk="},"_meta":{"a":1}}"#,
        r#"{"type":"resource_link","uri":"file:///a","name":"a","mimeType":"text/plain","size":3}"#,
    ] {
        agree::<ContentBlock>(text);
    }
    both_refuse::<ContentBlock>(r#"{"type":"video","data":"x"}"#);
    both_refuse::<ContentBlock>(r#"{"type":"text"}"#);
    both_refuse::<ContentBlock>(r#"{"type":"image","data":"x"}"#);
}

#[test]
fn resources() {
    agree::<Resource>(r#"{"uri":"file:///a","name":"a"}"#);
    agree::<Resource>(
        r#"{"uri":"file:///a","name":"a","title":"A","description":"d","mimeType":"text/plain",
        "size":10,"icons":[{"src":"x"}],"_meta":{"a":1},"annotations":{"priority":0.25}}"#,
    );
    agree::<ResourceContents>(r#"{"uri":"u","mimeType":"text/plain","text":"t"}"#);
    agree::<ResourceContents>(r#"{"uri":"u","blob":"aGk=","_meta":{"a":1}}"#);
    both_refuse::<ResourceContents>(r#"{"uri":"u"}"#);
    both_refuse::<Resource>(r#"{"uri":"u"}"#);
}

#[test]
fn error_data() {
    agree::<ErrorData>(r#"{"code":-32602,"message":"bad"}"#);
    agree::<ErrorData>(r#"{"code":-32002,"message":"gone","data":{"uri":"x"}}"#);
    both_refuse::<ErrorData>(r#"{"code":-32602}"#);
}

#[test]
fn implementation_and_pagination() {
    agree::<Implementation>(r#"{"name":"s","version":"1.0"}"#);
    agree::<Implementation>(
        r#"{"name":"s","title":"S","version":"1.0","description":"d","icons":[{"src":"x"}],"websiteUrl":"https://x"}"#,
    );
    both_refuse::<Implementation>(r#"{"name":"s"}"#);
    agree::<PaginatedParams>(r#"{}"#);
    agree::<PaginatedParams>(r#"{"cursor":"c","_meta":{"progressToken":1}}"#);
}

#[test]
fn prompts() {
    agree::<Prompt>(r#"{"name":"p"}"#);
    agree::<Prompt>(
        r#"{"name":"p","title":"P","description":"d","arguments":[{"name":"a"},
        {"name":"b","title":"B","description":"x","required":true}],"icons":[{"src":"x"}],"_meta":{"k":1}}"#,
    );
    both_refuse::<Prompt>(r#"{"title":"P"}"#);
    both_refuse::<Prompt>(r#"{"name":"p","arguments":[{"title":"no name"}]}"#);

    agree::<ListPromptsResult>(r#"{"prompts":[{"name":"p"}]}"#);
    agree::<ListPromptsResult>(
        r#"{"prompts":[],"nextCursor":"n","ttlMs":60000,"cacheScope":"private"}"#,
    );
    both_refuse::<ListPromptsResult>(r#"{}"#);
}

#[test]
fn get_prompt() {
    agree::<GetPromptParams>(r#"{"name":"p"}"#);
    agree::<GetPromptParams>(
        r#"{"name":"p","arguments":{"a":"1"},"inputResponses":{"q":{}},"requestState":"s","_meta":{"k":1}}"#,
    );
    both_refuse::<GetPromptParams>(r#"{"arguments":{}}"#);

    agree::<GetPromptResult>(
        r#"{"messages":[{"role":"user","content":{"type":"text","text":"hi"}}]}"#,
    );
    agree::<GetPromptResult>(
        r#"{"resultType":"complete","description":"d","messages":[
        {"role":"assistant","content":{"type":"image","data":"aGk=","mimeType":"image/png"}},
        {"role":"user","content":{"type":"resource","resource":{"uri":"u","text":"t"}}}],"_meta":{"k":1}}"#,
    );
    both_refuse::<GetPromptResult>(
        r#"{"messages":[{"role":"system","content":{"type":"text","text":"x"}}]}"#,
    );
    both_refuse::<GetPromptResult>(r#"{"description":"d"}"#);
}

#[test]
fn resource_methods() {
    agree::<ResourceTemplate>(r#"{"uriTemplate":"file:///{p}","name":"f"}"#);
    agree::<ResourceTemplate>(
        r#"{"uriTemplate":"file:///{p}","name":"f","title":"F","description":"d","mimeType":"text/plain",
        "icons":[{"src":"x"}],"_meta":{"k":1},"annotations":{"priority":0.5}}"#,
    );
    both_refuse::<ResourceTemplate>(r#"{"name":"f"}"#);

    agree::<ListResourcesResult>(
        r#"{"resources":[{"uri":"u","name":"n"}],"nextCursor":"c","ttlMs":0,"cacheScope":"public"}"#,
    );
    agree::<ListResourceTemplatesResult>(
        r#"{"resourceTemplates":[{"uriTemplate":"u/{a}","name":"n"}]}"#,
    );
    both_refuse::<ListResourcesResult>(r#"{"nextCursor":"c"}"#);
    both_refuse::<ListResourceTemplatesResult>(r#"{"resources":[]}"#);

    agree::<ReadResourceParams>(r#"{"uri":"u"}"#);
    agree::<ReadResourceParams>(
        r#"{"uri":"u","inputResponses":{"q":{}},"requestState":"s","_meta":{"k":1}}"#,
    );
    both_refuse::<ReadResourceParams>(r#"{}"#);

    agree::<ReadResourceResult>(r#"{"contents":[{"uri":"u","text":"t"}]}"#);
    agree::<ReadResourceResult>(
        r#"{"resultType":"complete","ttlMs":1000,"cacheScope":"private",
        "contents":[{"uri":"u","text":"t"},{"uri":"v","blob":"aGk=","mimeType":"image/png"}],"_meta":{"k":1}}"#,
    );
    both_refuse::<ReadResourceResult>(r#"{"ttlMs":1}"#);
}

#[test]
fn completion() {
    agree::<CompleteParams>(
        r#"{"ref":{"type":"ref/prompt","name":"p"},"argument":{"name":"a","value":"x"}}"#,
    );
    agree::<CompleteParams>(
        r#"{"ref":{"type":"ref/resource","uri":"file:///{p}"},"argument":{"name":"p","value":""},
        "context":{"arguments":{"q":"1"}},"_meta":{"k":1}}"#,
    );
    both_refuse::<CompleteParams>(
        r#"{"ref":{"type":"ref/other","name":"p"},"argument":{"name":"a","value":"x"}}"#,
    );
    both_refuse::<CompleteParams>(
        r#"{"ref":{"type":"ref/prompt","name":"p"},"argument":{"name":"a"}}"#,
    );

    agree::<CompleteResult>(r#"{"completion":{"values":[]}}"#);
    agree::<CompleteResult>(
        r#"{"resultType":"complete","completion":{"values":["a","b"],"total":10,"hasMore":true},"_meta":{"k":1}}"#,
    );
    both_refuse::<CompleteResult>(r#"{"completion":{"values":[1]}}"#);
    both_refuse::<CompleteResult>(r#"{}"#);
}

#[test]
fn cancel_and_progress() {
    agree::<CancelledParams>(r#"{}"#);
    agree::<CancelledParams>(r#"{"requestId":7,"reason":"user","_meta":{"k":1}}"#);
    agree::<CancelledParams>(r#"{"requestId":"abc"}"#);
    both_refuse::<CancelledParams>(r#"{"requestId":true}"#);

    agree::<ProgressParams>(r#"{"progressToken":"t","progress":0.5}"#);
    agree::<ProgressParams>(
        r#"{"progressToken":3,"progress":1.5,"total":4.5,"message":"m","_meta":{"k":1}}"#,
    );
    both_refuse::<ProgressParams>(r#"{"progress":0.5}"#);
    both_refuse::<ProgressParams>(r#"{"progressToken":"t"}"#);
    both_refuse::<ProgressParams>(r#"{"progressToken":"t","progress":"x"}"#);
}

const CLIENT_CAPS: &str =
    r#"{"roots":{"listChanged":true},"sampling":{},"elicitation":{"form":{}}}"#;

#[test]
fn capabilities() {
    agree::<ServerCapabilities>(r#"{}"#);
    agree::<ServerCapabilities>(
        r#"{"experimental":{"x":{"a":1}},"extensions":{"io.modelcontextprotocol/tasks":{}},
        "logging":{},"completions":{},"prompts":{"listChanged":true},
        "resources":{"subscribe":true,"listChanged":false},"tools":{"listChanged":true}}"#,
    );
    agree::<ServerCapabilities>(r#"{"tools":{},"prompts":{},"resources":{}}"#);
    both_refuse::<ServerCapabilities>(r#"{"tools":{"listChanged":"yes"}}"#);
    agree::<ClientCapabilities>(r#"{}"#);
    agree::<ClientCapabilities>(CLIENT_CAPS);
    agree::<ClientCapabilities>(
        r#"{"experimental":{"x":{}},"extensions":{"io.modelcontextprotocol/ui":{}}}"#,
    );
}

#[test]
fn initialize() {
    let info = r#"{"name":"c","version":"1"}"#;
    agree::<InitializeParams>(&format!(
        r#"{{"protocolVersion":"2025-06-18","capabilities":{{}},"clientInfo":{info}}}"#
    ));
    agree::<InitializeParams>(&format!(
        r#"{{"protocolVersion":"2025-11-25","capabilities":{CLIENT_CAPS},"clientInfo":{info},"_meta":{{"k":1}}}}"#
    ));
    both_refuse::<InitializeParams>(&format!(r#"{{"capabilities":{{}},"clientInfo":{info}}}"#));
    both_refuse::<InitializeParams>(r#"{"protocolVersion":"2025-06-18","capabilities":{}}"#);

    let server = r#"{"name":"s","version":"2"}"#;
    agree::<InitializeResult>(&format!(
        r#"{{"protocolVersion":"2025-06-18","capabilities":{{"tools":{{}}}},"serverInfo":{server}}}"#
    ));
    agree::<InitializeResult>(&format!(
        r#"{{"protocolVersion":"2024-11-05","capabilities":{{"tools":{{"listChanged":true}}}},
        "serverInfo":{server},"instructions":"use me","_meta":{{"k":1}}}}"#
    ));
    both_refuse::<InitializeResult>(r#"{"protocolVersion":"2025-06-18","capabilities":{}}"#);
}

#[test]
fn discover() {
    agree::<DiscoverResult>(
        r#"{"resultType":"complete","supportedVersions":["2025-11-25","2026-07-28"],
        "capabilities":{"tools":{}},"ttlMs":0,"cacheScope":"private"}"#,
    );
    agree::<DiscoverResult>(
        r#"{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{},
        "instructions":"hi","ttlMs":60000,"cacheScope":"public",
        "_meta":{"io.modelcontextprotocol/serverInfo":{"name":"s","version":"1"}}}"#,
    );
    both_refuse::<DiscoverResult>(
        r#"{"resultType":"complete","supportedVersions":[],"capabilities":{},"cacheScope":"private"}"#,
    );
    both_refuse::<DiscoverResult>(
        r#"{"resultType":"complete","supportedVersions":[],"capabilities":{},"ttlMs":0}"#,
    );
    let r = DiscoverResult::from_json(
        r#"{"resultType":"complete","supportedVersions":[],"capabilities":{},"ttlMs":0,"cacheScope":"private",
        "_meta":{"io.modelcontextprotocol/serverInfo":{"name":"s","version":"1"}}}"#,
    )
    .expect("decodes");
    assert_eq!(r.server_info().map(|i| i.name), Some("s".to_owned()));
}

/// `RequestMeta` reads the reserved members by name.
#[test]
fn request_meta_reads_reserved_members() {
    let text = format!(
        r#"{{"progressToken":"p1","io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientInfo":{{"name":"c","version":"1"}},
        "io.modelcontextprotocol/clientCapabilities":{CLIENT_CAPS},
        "io.modelcontextprotocol/logLevel":"info","traceparent":"00-abc-def-01","vendor/x":{{"a":1}}}}"#
    );
    let ours = RequestMeta::from_json(&text).expect("decodes");
    assert_eq!(
        ours.protocol_version.as_ref().map(|v| v.as_str()),
        Some("2026-07-28")
    );
    assert_eq!(
        ours.client_info.as_ref().map(|i| i.name.as_str()),
        Some("c")
    );
    assert_eq!(
        json(&ours.client_capabilities.as_ref().expect("caps").to_json()),
        json(CLIENT_CAPS)
    );
    // Trace context and vendor keys survive a round trip.
    assert_eq!(json(&ours.to_json()), json(&text));
    assert_eq!(
        ours.extra.get("traceparent").and_then(|v| v.as_str()),
        Some("00-abc-def-01")
    );
}

const ELICIT_SCHEMA: &str =
    r#"{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}"#;

#[test]
fn subscriptions() {
    agree::<rusty_mcp_proto::SubscriptionFilter>(r#"{}"#);
    agree::<rusty_mcp_proto::SubscriptionFilter>(
        r#"{"toolsListChanged":true,"promptsListChanged":false,"resourcesListChanged":true,
        "resourceSubscriptions":["file:///a","file:///b"]}"#,
    );
    both_refuse::<rusty_mcp_proto::SubscriptionFilter>(r#"{"resourceSubscriptions":"file:///a"}"#);
    agree::<ListenParams>(r#"{"notifications":{"toolsListChanged":true}}"#);
    agree::<ListenParams>(
        r#"{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"},"notifications":{}}"#,
    );
    both_refuse::<ListenParams>(r#"{"_meta":{}}"#);
    agree::<AcknowledgedParams>(r#"{"_meta":{"k":1},"notifications":{"toolsListChanged":true}}"#);
    agree::<ListenResult>(
        r#"{"resultType":"complete","_meta":{"io.modelcontextprotocol/subscriptionId":7}}"#,
    );
    agree::<ListenResult>(
        r#"{"resultType":"complete","_meta":{"io.modelcontextprotocol/subscriptionId":"s-1",
        "io.modelcontextprotocol/serverInfo":{"name":"s","version":"1"}}}"#,
    );
    both_refuse::<ListenResult>(r#"{"resultType":"complete","_meta":{}}"#);
    both_refuse::<ListenResult>(r#"{"resultType":"complete"}"#);
    agree::<ResourceUpdatedParams>(r#"{"uri":"file:///a"}"#);
    agree::<ResourceUpdatedParams>(r#"{"uri":"file:///a","_meta":{"k":1}}"#);
    both_refuse::<ResourceUpdatedParams>(r#"{}"#);
    agree::<SubscribeParams>(r#"{"uri":"file:///a","_meta":{"k":1}}"#);
    both_refuse::<SubscribeParams>(r#"{}"#);
}

const TASK: &str =
    r#""taskId":"t1","createdAt":"2026-07-28T10:00:00Z","lastUpdatedAt":"2026-07-28T10:00:01Z""#;

#[test]
fn tasks() {
    agree::<CreateTaskResult>(&format!(
        r#"{{"resultType":"task",{TASK},"status":"working","ttlMs":null}}"#
    ));
    agree::<CreateTaskResult>(&format!(
        r#"{{"resultType":"task",{TASK},"status":"working","statusMessage":"go","ttlMs":60000,
        "pollIntervalMs":500,"_meta":{{"k":1}}}}"#
    ));
    both_refuse::<CreateTaskResult>(&format!(
        r#"{{"resultType":"complete",{TASK},"status":"working","ttlMs":null}}"#
    ));
    both_refuse::<CreateTaskResult>(&format!(
        r#"{{"resultType":"task",{TASK},"status":"paused","ttlMs":null}}"#
    ));

    for (status, extra) in [
        ("working", ""),
        ("cancelled", ""),
        (
            "completed",
            r#","result":{"content":[{"type":"text","text":"ok"}]}"#,
        ),
        ("failed", r#","error":{"code":-32603,"message":"boom"}"#),
        (
            "input_required",
            r#","inputRequests":{"q":{"method":"elicitation/create","params":{"mode":"form","message":"?","requestedSchema":{"type":"object","properties":{}}}}}"#,
        ),
    ] {
        let text = format!(
            r#"{{"resultType":"complete",{TASK},"status":"{status}","ttlMs":null{extra}}}"#
        );
        agree::<GetTaskResult>(&text);
        // The same state as a notification (no resultType).
        let note =
            format!(r#"{{{TASK},"status":"{status}","ttlMs":null{extra},"_meta":{{"k":1}}}}"#);
        agree::<TaskStatusParams>(&note);
    }
    // A status without its payload member is refused by both.
    for status in ["completed", "failed", "input_required"] {
        both_refuse::<GetTaskResult>(&format!(
            r#"{{"resultType":"complete",{TASK},"status":"{status}","ttlMs":null}}"#
        ));
    }

    agree::<TaskIdParams>(r#"{"taskId":"t1"}"#);
    agree::<TaskIdParams>(r#"{"taskId":"t1","_meta":{"k":1}}"#);
    both_refuse::<TaskIdParams>(r#"{}"#);
    agree::<UpdateTaskParams>(
        r#"{"taskId":"t1","inputResponses":{"q":{"action":"accept","content":{"name":"x"}}}}"#,
    );
    both_refuse::<UpdateTaskParams>(r#"{"taskId":"t1"}"#);
    agree::<TaskAckResult>(r#"{"resultType":"complete"}"#);
    agree::<TaskAckResult>(r#"{"resultType":"complete","_meta":{"k":1}}"#);
    both_refuse::<TaskAckResult>(r#"{"resultType":"complete","extra":1}"#);
    both_refuse::<TaskAckResult>(r#"{"resultType":"task"}"#);
}

#[test]
fn multi_round_trip_input() {
    let request = format!(
        r#"{{"method":"elicitation/create","params":{{"mode":"form","message":"Name?","requestedSchema":{ELICIT_SCHEMA}}}}}"#
    );
    agree::<InputRequiredResult>(&format!(
        r#"{{"resultType":"input_required","inputRequests":{{"who":{request}}},"requestState":"opaque","_meta":{{"k":1}}}}"#
    ));
    agree::<InputRequiredResult>(r#"{"resultType":"input_required","requestState":"only-state"}"#);
    agree::<InputRequiredResult>(
        r#"{"resultType":"input_required","inputRequests":{"roots":{"method":"roots/list"}}}"#,
    );
    // Needs one of inputRequests or requestState; wrong resultType; unknown method.
    both_refuse::<InputRequiredResult>(r#"{"resultType":"input_required"}"#);
    both_refuse::<InputRequiredResult>(r#"{"resultType":"complete","requestState":"s"}"#);
    both_refuse::<InputRequiredResult>(
        r#"{"resultType":"input_required","inputRequests":{"x":{"method":"tools/call","params":{}}}}"#,
    );

    agree::<ElicitParams>(&format!(
        r#"{{"mode":"form","message":"Name?","requestedSchema":{ELICIT_SCHEMA},"_meta":{{"k":1}}}}"#
    ));
    agree::<ElicitParams>(
        r#"{"mode":"url","message":"Sign in","url":"https://x/auth","elicitationId":"e1"}"#,
    );
    both_refuse::<ElicitParams>(r#"{"mode":"form","message":"x"}"#);
    both_refuse::<ElicitParams>(r#"{"mode":"other","message":"x"}"#);
    agree::<ElicitResult>(r#"{"action":"accept","content":{"name":"x"}}"#);
    agree::<ElicitResult>(r#"{"action":"decline","_meta":{"k":1}}"#);
    both_refuse::<ElicitResult>(r#"{"action":"maybe"}"#);
}

/// A form without `mode` is how older peers send it; this crate reads it as a form.
#[test]
fn elicit_without_mode_is_a_form() {
    let text = format!(r#"{{"message":"Name?","requestedSchema":{ELICIT_SCHEMA}}}"#);
    assert!(matches!(
        ElicitParams::from_json(&text).expect("decodes"),
        ElicitParams::Form { .. }
    ));
}

/// The outcome enums pick their variant from `resultType`, as the wire format specifies.
#[test]
fn responses_dispatch_on_result_type() {
    let complete = r#"{"content":[{"type":"text","text":"ok"}]}"#;
    let input = r#"{"resultType":"input_required","requestState":"s"}"#;
    let task = format!(r#"{{"resultType":"task",{TASK},"status":"working","ttlMs":null}}"#);

    assert!(matches!(
        CallToolResponse::from_json(complete),
        Ok(CallToolResponse::Complete(_))
    ));
    assert!(matches!(
        CallToolResponse::from_json(input),
        Ok(CallToolResponse::InputRequired(_))
    ));
    assert!(matches!(
        CallToolResponse::from_json(&task),
        Ok(CallToolResponse::Task(_))
    ));
    for text in [complete, input, &task] {
        // Each form re-encodes to itself.
        let ours = CallToolResponse::from_json(text).expect("decodes");
        assert_eq!(json(&ours.to_json()), json(text));
    }

    type Prompt = Outcome<GetPromptResult>;
    type Read = Outcome<ReadResourceResult>;
    let prompt = r#"{"messages":[{"role":"user","content":{"type":"text","text":"hi"}}]}"#;
    assert!(matches!(
        Prompt::from_json(prompt),
        Ok(Outcome::Complete(_))
    ));
    assert!(matches!(
        Prompt::from_json(input),
        Ok(Outcome::InputRequired(_))
    ));
    assert!(matches!(
        Read::from_json(r#"{"contents":[]}"#),
        Ok(Outcome::Complete(_))
    ));
    assert!(matches!(
        Read::from_json(input),
        Ok(Outcome::InputRequired(_))
    ));
    // A task is not a valid answer to prompts/get: it is read as a (bad) prompt result.
    assert!(Prompt::from_json(&task).is_err());
}
