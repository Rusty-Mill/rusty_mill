//! The live connectors against a canned local server (no network, no tokio).

use adk_models::anthropic::AnthropicModel;
use adk_models::gemini::GeminiModel;
use adk_models::{LlmRequest, Model};
use rusty_wiremock::canned::{spawn, MockResponse};

#[rusty_tokio::test]
async fn anthropic_posts_and_parses_the_reply() {
    let url = spawn(vec![MockResponse::ok(
        r#"{"content":[{"type":"text","text":"Paris"}],"stop_reason":"end_turn"}"#,
    )]);
    let model = AnthropicModel::new("claude", "key").with_endpoint(url);
    let reply = model
        .generate_content(LlmRequest::new("claude"))
        .await
        .unwrap();
    assert_eq!(reply.text_content(), "Paris");
}

#[rusty_tokio::test]
async fn gemini_posts_and_parses_the_reply() {
    let url = spawn(vec![MockResponse::ok(
        r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Paris"}]},"finishReason":"STOP"}]}"#,
    )]);
    let model = GeminiModel::new("gemini", "key").with_base_url(url);
    let reply = model
        .generate_content(LlmRequest::new("gemini"))
        .await
        .unwrap();
    assert_eq!(reply.text_content(), "Paris");
}

#[rusty_tokio::test]
async fn an_http_error_carries_the_provider_message() {
    let url = spawn(vec![MockResponse::status(
        401,
        "Unauthorized",
        r#"{"error":{"message":"bad key"}}"#,
    )]);
    let model = AnthropicModel::new("claude", "key").with_endpoint(url);
    let err = model
        .generate_content(LlmRequest::new("claude"))
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("401") && text.contains("bad key"), "{text}");
}

#[rusty_tokio::test]
async fn a_non_json_body_is_a_malformed_response_error() {
    let url = spawn(vec![MockResponse::ok("not json")]);
    let model = AnthropicModel::new("claude", "key").with_endpoint(url);
    let err = model
        .generate_content(LlmRequest::new("claude"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("malformed response"), "{err}");
}

#[rusty_tokio::test]
async fn a_reply_over_one_mebibyte_is_not_cut_off() {
    let text = "x".repeat(2 * 1024 * 1024);
    let url = spawn(vec![MockResponse::ok(format!(
        r#"{{"content":[{{"type":"text","text":"{text}"}}],"stop_reason":"end_turn"}}"#
    ))]);
    let model = AnthropicModel::new("claude", "key").with_endpoint(url);
    let reply = model
        .generate_content(LlmRequest::new("claude"))
        .await
        .unwrap();
    assert_eq!(reply.text_content().len(), text.len());
}
