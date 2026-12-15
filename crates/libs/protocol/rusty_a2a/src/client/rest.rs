//! An async client for calling A2A agents over the HTTP+JSON/REST protocol
//! binding (spec Section 11), including SSE streaming.
//!
//! Mirrors [`super::A2aClient`]'s API one-for-one (same method names and
//! signatures) but speaks REST instead of JSON-RPC: real HTTP status codes,
//! the `google.rpc.Status` JSON error shape, and raw (non-enveloped)
//! `StreamResponse` SSE events.
//!
//! ```no_run
//! # async fn run() -> rusty_a2a::client::Result<()> {
//! use rusty_a2a::client::RestClient;
//! use rusty_a2a::types::Message;
//!
//! let (client, _card) = RestClient::discover("https://agent.example.com").await?;
//! let result = client.send_message(Message::user_text("hello!"), None).await?;
//! println!("{result:?}");
//! # Ok(())
//! # }
//! ```
use rusty_request::{Client, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::A2aError;
use crate::types::{
    AgentCard, AgentInterface, ListTaskPushNotificationConfigsResponse, ListTasksRequest, ListTasksResponse,
    Message, SendMessageConfiguration, SendMessageRequest, SendMessageResult, Task,
    TaskPushNotificationConfig,
};

use super::transport::{
    decode, default_client, ensure_runtime, is_event_stream, json_post, read_all, Deadline, EventStream,
};
use super::{A2aClient, ClientError, Result};

/// A client for one A2A agent interface, speaking the HTTP+JSON/REST
/// protocol binding.
pub struct RestClient {
    http: rusty_request::Client,
    /// The interface's base URL (its origin), with no trailing slash -
    /// every route in spec Section 11.3 is resolved relative to it.
    base_url: String,
    tenant: Option<String>,
    bearer_token: Option<String>,
    protocol_version: String,
    extensions: Vec<String>,
    timeout: Option<std::time::Duration>,
}

/// The `google.rpc.Status` JSON error shape a REST agent responds with
/// (spec Section 11.6).
#[derive(Debug, Deserialize)]
struct RestErrorBody {
    error: RestErrorInner,
}

#[derive(Debug, Deserialize)]
struct RestErrorInner {
    message: String,
    #[serde(default)]
    details: Vec<RestErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct RestErrorDetail {
    #[serde(default)]
    reason: Option<String>,
}

/// Best-effort mapping from the `google.rpc.Status` error shape back to an
/// [`A2aError`], mirroring
/// [`jsonrpc_error_to_a2a`](crate::types::jsonrpc::jsonrpc_error_to_a2a) for
/// the REST binding: the nine A2A-specific errors round-trip exactly via
/// `details[].reason` (spec Section 11.6); the remaining generic
/// categories fall back to the HTTP status code.
fn rest_error_to_a2a(status: StatusCode, body: RestErrorBody) -> A2aError {
    let reason = body.error.details.first().and_then(|d| d.reason.as_deref());
    let message = body.error.message;
    match reason {
        Some("TASK_NOT_FOUND") => A2aError::TaskNotFound(message),
        Some("TASK_NOT_CANCELABLE") => A2aError::TaskNotCancelable(message),
        Some("PUSH_NOTIFICATION_NOT_SUPPORTED") => A2aError::PushNotificationNotSupported,
        Some("UNSUPPORTED_OPERATION") => A2aError::UnsupportedOperation(message),
        Some("CONTENT_TYPE_NOT_SUPPORTED") => A2aError::ContentTypeNotSupported(message),
        Some("INVALID_AGENT_RESPONSE") => A2aError::InvalidAgentResponse(message),
        Some("EXTENDED_AGENT_CARD_NOT_CONFIGURED") => A2aError::ExtendedAgentCardNotConfigured,
        Some("EXTENSION_SUPPORT_REQUIRED") => A2aError::ExtensionSupportRequired(message),
        Some("VERSION_NOT_SUPPORTED") => A2aError::VersionNotSupported(message),
        _ => match status {
            StatusCode::UNAUTHORIZED => A2aError::Unauthenticated(message),
            StatusCode::FORBIDDEN => A2aError::PermissionDenied(message),
            StatusCode::NOT_FOUND => A2aError::MethodNotFound(message),
            StatusCode::BAD_REQUEST => A2aError::InvalidRequest(message),
            _ => A2aError::Internal(message),
        },
    }
}

impl RestClient {
    /// Builds a client targeting the given REST interface base URL (its
    /// origin) directly. Prefer [`RestClient::discover`] or
    /// [`RestClient::from_agent_card`] when you have (or can fetch) the
    /// agent's `AgentCard`.
    pub fn new(base_url: impl Into<String>) -> Self {
        RestClient {
            http: default_client(),
            base_url: base_url.into(),
            tenant: None,
            bearer_token: None,
            protocol_version: crate::PROTOCOL_VERSION.to_string(),
            extensions: Vec::new(),
            timeout: None,
        }
    }

    /// Like [`RestClient::new`], using a caller-provided [`rusty_request::Client`]
    /// (e.g. to share connection pools, or configure timeouts/proxies).
    pub fn with_http_client(base_url: impl Into<String>, http: rusty_request::Client) -> Self {
        RestClient {
            http,
            ..RestClient::new(base_url)
        }
    }

    /// Builds a client for the first `HTTP+JSON` interface declared in
    /// `card.supportedInterfaces` (spec Section 8.3.2).
    pub fn from_agent_card(card: &AgentCard) -> Result<Self> {
        let interface = card
            .interface_for_binding(AgentInterface::HTTP_JSON)
            .ok_or(ClientError::NoRestInterface)?;
        let mut client = RestClient::new(interface.url.clone());
        client.tenant = interface.tenant.clone();
        Ok(client)
    }

    /// Fetches `{base_url}/.well-known/agent-card.json` (spec Section 8.2)
    /// and builds a client from it. `base_url` should be the agent's
    /// origin, e.g. `https://agent.example.com` (no trailing slash
    /// required).
    pub async fn discover(base_url: &str) -> Result<(Self, AgentCard)> {
        let card = A2aClient::fetch_agent_card(base_url).await?;
        let client = Self::from_agent_card(&card)?;
        Ok((client, card))
    }

    /// Like [`RestClient::discover`], but additionally verifies the fetched
    /// `AgentCard` against `trusted_keys` (spec Section 8.4) before
    /// returning it, failing closed - an unsigned card, a card signed only
    /// by an untrusted key, or a tampered card are all rejected with
    /// [`ClientError::AgentCardSignatureInvalid`].
    #[cfg(feature = "signing")]
    pub async fn discover_and_verify<'a>(
        base_url: &str,
        trusted_keys: impl IntoIterator<Item = &'a crate::signing::VerifyingKey>,
    ) -> Result<(Self, AgentCard)> {
        let card = A2aClient::fetch_agent_card(base_url).await?;
        super::verify_any_signature(&card, trusted_keys)?;
        let client = Self::from_agent_card(&card)?;
        Ok((client, card))
    }

    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        self.bearer_token = Some(token.into());
        self
    }

    pub fn with_tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }

    /// Bounds every call, including the whole of a stream, to `timeout` from its start. It
    /// overrides the timeout of a client given to `with_http_client`, which bounds a call the same
    /// way. With neither, nothing does: a stream stays open as long as the agent keeps it so.
    pub fn with_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Sets the `A2A-Extensions` service parameter sent with every
    /// request (spec Section 3.2.6).
    pub fn with_extensions(mut self, extensions: Vec<String>) -> Self {
        self.extensions = extensions;
        self
    }

    /// Overrides the `A2A-Version` service parameter (defaults to
    /// [`crate::PROTOCOL_VERSION`]).
    pub fn with_protocol_version(mut self, version: impl Into<String>) -> Self {
        self.protocol_version = version.into();
        self
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url.trim_end_matches('/'))
    }

    fn apply_headers(&self, mut builder: RequestBuilder) -> Result<RequestBuilder> {
        ensure_runtime()?;
        if let Some(timeout) = self.timeout {
            builder = builder.timeout(timeout);
        }
        builder = builder.header("A2A-Version", &self.protocol_version)?;
        if !self.extensions.is_empty() {
            builder = builder.header("A2A-Extensions", &self.extensions.join(","))?;
        }
        if let Some(token) = &self.bearer_token {
            builder = builder.bearer_auth(token)?;
        }
        Ok(builder)
    }

    /// A request to `path` with the service parameters and `query` applied.
    fn request<K: AsRef<str>, V: AsRef<str>>(
        &self,
        builder: impl FnOnce(&rusty_request::Client, &str) -> rusty_request::Result<RequestBuilder>,
        path: &str,
        query: impl IntoIterator<Item = (K, V)>,
    ) -> Result<RequestBuilder> {
        Ok(self
            .apply_headers(builder(&self.http, &self.url(path))?)?
            .query(query))
    }

    /// Parses a non-streaming REST response: `T` on any 2xx status, or the
    /// `google.rpc.Status` error shape mapped to a [`ClientError::Protocol`]
    /// otherwise.
    fn parse_response<T: DeserializeOwned>(status: StatusCode, bytes: &[u8]) -> Result<T> {
        if !status.is_success() {
            return Err(Self::error_from(status, bytes));
        }
        Ok(serde_json::from_slice(bytes)?)
    }

    /// The error a non-2xx response stands for.
    fn error_from(status: StatusCode, bytes: &[u8]) -> ClientError {
        match serde_json::from_slice::<RestErrorBody>(bytes) {
            Ok(body) => ClientError::Protocol(rest_error_to_a2a(status, body)),
            Err(_) => ClientError::UnexpectedResponse {
                status: status.as_u16(),
                body: String::from_utf8_lossy(bytes).into_owned(),
            },
        }
    }

    /// Like [`RestClient::parse_response`], but for endpoints with no
    /// response body on success (`DELETE .../pushNotificationConfigs/{id}`,
    /// which returns `204 No Content`).
    fn parse_empty_response(status: StatusCode, bytes: &[u8]) -> Result<()> {
        if status.is_success() {
            return Ok(());
        }
        Err(Self::error_from(status, bytes))
    }

    /// Sends `builder` and parses the response as `R`.
    async fn send<R: DeserializeOwned>(builder: RequestBuilder) -> Result<R> {
        let resp = builder.send().await?;
        Self::parse_response(resp.status(), resp.bytes())
    }

    /// Sends `builder`, expecting no body on success.
    async fn send_empty(builder: RequestBuilder) -> Result<()> {
        let resp = builder.send().await?;
        Self::parse_empty_response(resp.status(), resp.bytes())
    }

    /// Issues a request with a JSON body and no query parameters, parsing
    /// the response as `R`.
    async fn post<P: Serialize, R: DeserializeOwned>(&self, path: &str, body: &P) -> Result<R> {
        Self::send(self.apply_headers(json_post(&self.http, &self.url(path), body)?)?).await
    }

    /// Sends `builder`, whose response should begin an SSE stream of raw
    /// (non-enveloped) `StreamResponse` events (spec Section 11.7); on
    /// anything else, the error it is.
    async fn open_stream(&self, builder: RequestBuilder) -> Result<EventStream> {
        let deadline = Deadline::after(builder.configured_timeout());
        let resp = builder.send_streaming().await?;
        let status = resp.status();
        if !is_event_stream(&resp) {
            let bytes = read_all(resp, deadline).await?;
            Self::parse_response::<serde_json::Value>(status, &bytes)?;
            return Err(ClientError::UnexpectedResponse {
                status: 200,
                body: "expected an SSE stream but got a non-streaming success response".to_string(),
            });
        }
        Ok(decode(resp, deadline, |data| Ok(serde_json::from_str(data)?)))
    }

    /// Like [`RestClient::post`], but the request begins an SSE stream.
    async fn post_streaming<P: Serialize>(&self, path: &str, body: &P) -> Result<EventStream> {
        self.open_stream(self.apply_headers(json_post(&self.http, &self.url(path), body)?)?)
            .await
    }

    fn tenant_query(&self) -> Vec<(&'static str, &str)> {
        match &self.tenant {
            Some(t) => vec![("tenant", t.as_str())],
            None => Vec::new(),
        }
    }

    /// `SendMessage` (spec Section 3.1.1 / `POST /message:send`). Blocks
    /// until the task reaches a terminal/interrupted state, unless
    /// `configuration.returnImmediately` is set.
    pub async fn send_message(
        &self,
        message: Message,
        configuration: Option<SendMessageConfiguration>,
    ) -> Result<SendMessageResult> {
        let req = SendMessageRequest {
            tenant: self.tenant.clone(),
            message,
            configuration,
            metadata: None,
        };
        self.post("/message:send", &req).await
    }

    /// `SendStreamingMessage` (spec Section 3.1.2 / `POST /message:stream`):
    /// sends a message and streams `Task`/`Message`/status/artifact
    /// updates via SSE as the agent produces them.
    pub async fn send_streaming_message(
        &self,
        message: Message,
        configuration: Option<SendMessageConfiguration>,
    ) -> Result<EventStream> {
        let req = SendMessageRequest {
            tenant: self.tenant.clone(),
            message,
            configuration,
            metadata: None,
        };
        self.post_streaming("/message:stream", &req).await
    }

    /// `GetTask` (spec Section 3.1.3 / `GET /tasks/{id}`).
    pub async fn get_task(&self, id: impl Into<String>, history_length: Option<i32>) -> Result<Task> {
        let id = id.into();
        let mut query = self.tenant_query();
        let history_length_str = history_length.map(|n| n.to_string());
        if let Some(v) = &history_length_str {
            query.push(("historyLength", v));
        }
        Self::send(self.request(Client::get, &format!("/tasks/{id}"), query)?).await
    }

    /// `ListTasks` (spec Section 3.1.4 / `GET /tasks`).
    pub async fn list_tasks(&self, mut req: ListTasksRequest) -> Result<ListTasksResponse> {
        req.tenant = self.tenant.clone();
        Self::send(self.request(Client::get, "/tasks", query_pairs(&req)?)?).await
    }

    /// `CancelTask` (spec Section 3.1.5 / `POST /tasks/{id}:cancel`).
    pub async fn cancel_task(&self, id: impl Into<String>) -> Result<Task> {
        let id = id.into();
        Self::send(self.request(Client::post, &format!("/tasks/{id}:cancel"), self.tenant_query())?).await
    }

    /// `SubscribeToTask` (spec Section 3.1.6 / `GET /tasks/{id}:subscribe`):
    /// streams updates for a task that is not (yet) in a terminal state.
    ///
    /// Uses the spec-literal `GET` binding. This crate's own server also
    /// accepts `POST` on the same path, which is what this client used to
    /// send — but another SDK's server has no reason to, so `GET` is the only
    /// method that can be relied on across implementations.
    pub async fn subscribe_to_task(&self, id: impl Into<String>) -> Result<EventStream> {
        let id = id.into();
        self.open_stream(self.request(
            Client::get,
            &format!("/tasks/{id}:subscribe"),
            self.tenant_query(),
        )?)
        .await
    }

    /// `CreateTaskPushNotificationConfig` (spec Section 3.1.7 / `POST
    /// /tasks/{taskId}/pushNotificationConfigs`). `config.taskId` selects
    /// the URL path and must be set.
    pub async fn create_push_notification_config(
        &self,
        mut config: TaskPushNotificationConfig,
    ) -> Result<TaskPushNotificationConfig> {
        let task_id = config.task_id.clone().ok_or_else(|| {
            ClientError::Protocol(A2aError::InvalidParams(
                "task_id is required to create a push notification config over REST".to_string(),
            ))
        })?;
        config.tenant = self.tenant.clone();
        self.post(&format!("/tasks/{task_id}/pushNotificationConfigs"), &config)
            .await
    }

    /// `GetTaskPushNotificationConfig` (spec Section 3.1.8 / `GET
    /// /tasks/{taskId}/pushNotificationConfigs/{id}`).
    pub async fn get_push_notification_config(
        &self,
        task_id: impl Into<String>,
        id: impl Into<String>,
    ) -> Result<TaskPushNotificationConfig> {
        let (task_id, id) = (task_id.into(), id.into());
        Self::send(self.request(
            Client::get,
            &format!("/tasks/{task_id}/pushNotificationConfigs/{id}"),
            self.tenant_query(),
        )?)
        .await
    }

    /// `ListTaskPushNotificationConfigs` (spec Section 3.1.9 / `GET
    /// /tasks/{taskId}/pushNotificationConfigs`).
    pub async fn list_push_notification_configs(
        &self,
        task_id: impl Into<String>,
    ) -> Result<ListTaskPushNotificationConfigsResponse> {
        let task_id = task_id.into();
        Self::send(self.request(
            Client::get,
            &format!("/tasks/{task_id}/pushNotificationConfigs"),
            self.tenant_query(),
        )?)
        .await
    }

    /// `DeleteTaskPushNotificationConfig` (spec Section 3.1.10 / `DELETE
    /// /tasks/{taskId}/pushNotificationConfigs/{id}`).
    pub async fn delete_push_notification_config(
        &self,
        task_id: impl Into<String>,
        id: impl Into<String>,
    ) -> Result<()> {
        let (task_id, id) = (task_id.into(), id.into());
        Self::send_empty(self.request(
            Client::delete,
            &format!("/tasks/{task_id}/pushNotificationConfigs/{id}"),
            self.tenant_query(),
        )?)
        .await
    }

    /// `GetExtendedAgentCard` (spec Section 3.1.11 / `GET
    /// /extendedAgentCard`).
    pub async fn get_extended_agent_card(&self) -> Result<AgentCard> {
        Self::send(self.request(Client::get, "/extendedAgentCard", self.tenant_query())?).await
    }
}

/// A request's serializable fields as query parameters (scalars only).
fn query_pairs(req: &impl Serialize) -> Result<Vec<(String, String)>> {
    let serde_json::Value::Object(fields) = serde_json::to_value(req)? else {
        return Ok(Vec::new());
    };
    Ok(fields
        .into_iter()
        .filter_map(|(k, v)| match v {
            serde_json::Value::String(s) => Some((k, s)),
            serde_json::Value::Number(n) => Some((k, n.to_string())),
            serde_json::Value::Bool(b) => Some((k, b.to_string())),
            _ => None,
        })
        .collect())
}
