//! An async client for calling A2A agents over the gRPC protocol binding
//! (spec Section 10).
//!
//! Mirrors [`super::A2aClient`]'s API one-for-one (same method names and
//! signatures) but speaks gRPC instead of JSON-RPC, with the same [`crate::types`] conversions
//! the server uses (in the opposite direction).
//!
//! The transport is first-party (`rusty_tonic` over `rusty_hyper`), run on its own two-thread
//! `rusty_tokio` runtime that starts on first use; the caller stays on `tokio`. `https://`
//! endpoints are verified against the operating system's trust anchors, or the policy given to
//! [`GrpcClient::with_channel_options`]. Dropping a call, or a stream, cancels it on the wire.
//!
//! ```no_run
//! # async fn run() -> rusty_a2a::client::Result<()> {
//! use rusty_a2a::client::GrpcClient;
//! use rusty_a2a::types::Message;
//!
//! let (client, _card) = GrpcClient::discover("https://agent.example.com").await?;
//! let result = client.send_message(Message::user_text("hello!"), None).await?;
//! println!("{result:?}");
//! # Ok(())
//! # }
//! ```

use futures_util::StreamExt;
use rusty_prost::Message as ProtoMessage;
use rusty_stream::Compat;
use rusty_tonic::client::{Channel, ChannelOptions, Request};
use rusty_tonic::{Code, Status};

use crate::error::A2aError;
use crate::grpc_bridge;
use crate::pb::{self, path};

use crate::grpc_convert::{
    our_cancel_task_request_to_pb, our_delete_push_notification_config_request_to_pb,
    our_get_extended_agent_card_request_to_pb, our_get_push_notification_config_request_to_pb,
    our_get_task_request_to_pb, our_list_push_notification_configs_request_to_pb,
    our_list_tasks_request_to_pb, our_push_config_to_pb, our_send_message_request_to_pb,
    our_subscribe_to_task_request_to_pb, pb_agent_card_to_ours,
    pb_list_push_notification_configs_response_to_ours, pb_list_tasks_response_to_ours,
    pb_push_config_to_ours, pb_send_message_response_to_ours, pb_stream_response_to_ours, pb_task_to_ours,
};
use crate::types::{
    AgentCard, AgentInterface, CancelTaskRequest, DeleteTaskPushNotificationConfigRequest,
    GetExtendedAgentCardRequest, GetTaskPushNotificationConfigRequest, GetTaskRequest,
    ListTaskPushNotificationConfigsRequest, ListTaskPushNotificationConfigsResponse, ListTasksRequest,
    ListTasksResponse, Message, SendMessageConfiguration, SendMessageRequest, SendMessageResult,
    SubscribeToTaskRequest, Task, TaskPushNotificationConfig,
};

use super::{A2aClient, ClientError, Result};

/// Maps a gRPC status back to an [`A2aError`], mirroring
/// `jsonrpc_error_to_a2a`/`rest::rest_error_to_a2a` for the gRPC binding.
/// This crate's own gRPC server attaches a `google.rpc.ErrorInfo` detail
/// (spec Section 10.6) with the exact same `reason` string JSON-RPC/REST
/// send, so - like `rest::rest_error_to_a2a` - the `reason` is tried first
/// and reconstructs the precise variant. A peer that sends no such detail
/// (an older version of this crate, or a different SDK) falls back to a
/// best-effort guess from the bare [`Code`] alone: several distinct
/// `A2aError` variants share the same gRPC code (spec Section 5.4's "gRPC
/// Status" column), so this can only pick one representative variant per
/// code. Codes with no A2A-specific meaning pass through as
/// [`ClientError::Grpc`] instead of guessing either way.
fn status_to_client_error(status: Status) -> ClientError {
    let message = status.message().to_string();
    if let Some(info) = status.error_info() {
        let err = match info.reason.as_str() {
            "TASK_NOT_FOUND" => Some(A2aError::TaskNotFound(message.clone())),
            "TASK_NOT_CANCELABLE" => Some(A2aError::TaskNotCancelable(message.clone())),
            "PUSH_NOTIFICATION_NOT_SUPPORTED" => Some(A2aError::PushNotificationNotSupported),
            "UNSUPPORTED_OPERATION" => Some(A2aError::UnsupportedOperation(message.clone())),
            "CONTENT_TYPE_NOT_SUPPORTED" => Some(A2aError::ContentTypeNotSupported(message.clone())),
            "INVALID_AGENT_RESPONSE" => Some(A2aError::InvalidAgentResponse(message.clone())),
            "EXTENDED_AGENT_CARD_NOT_CONFIGURED" => Some(A2aError::ExtendedAgentCardNotConfigured),
            "EXTENSION_SUPPORT_REQUIRED" => Some(A2aError::ExtensionSupportRequired(message.clone())),
            "VERSION_NOT_SUPPORTED" => Some(A2aError::VersionNotSupported(message.clone())),
            _ => None,
        };
        if let Some(err) = err {
            return ClientError::Protocol(err);
        }
    }
    let err = match status.code() {
        Code::NotFound => A2aError::TaskNotFound(message),
        Code::FailedPrecondition => A2aError::TaskNotCancelable(message),
        Code::InvalidArgument => A2aError::InvalidParams(message),
        Code::Unauthenticated => A2aError::Unauthenticated(message),
        Code::PermissionDenied => A2aError::PermissionDenied(message),
        Code::Unimplemented => A2aError::MethodNotFound(message),
        Code::Internal => A2aError::Internal(message),
        _ => return ClientError::Grpc(status),
    };
    ClientError::Protocol(err)
}

/// The updates a streaming call yields, in order; dropping it cancels the call.
pub use super::EventStream;

/// A client for one A2A agent interface, speaking the gRPC protocol
/// binding. Cheap to clone (the underlying [`Channel`] shares its
/// connection pool across clones).
#[derive(Clone)]
pub struct GrpcClient {
    channel: Channel,
    tenant: Option<String>,
    bearer_token: Option<String>,
    protocol_version: String,
    extensions: Vec<String>,
}

/// `endpoint` with a scheme: an address with none (`host:port`, the form the A2A spec gives for a
/// gRPC interface) is read as `https://`, so a request is never sent in the clear unless the
/// caller wrote `http://`.
fn with_scheme(endpoint: &str) -> String {
    if endpoint.contains("://") {
        endpoint.to_string()
    } else {
        format!("https://{endpoint}")
    }
}

impl GrpcClient {
    /// Builds a client targeting the given gRPC endpoint directly: `"https://agent.example.com"`,
    /// `"http://127.0.0.1:50051"` for plaintext, or, as the A2A spec writes a gRPC interface,
    /// `"agent.example.com:443"` with no scheme, which is TLS like `https://`. Prefer [`GrpcClient::discover`]
    /// or [`GrpcClient::from_agent_card`] when you have (or can fetch) the
    /// agent's `AgentCard`.
    ///
    /// The underlying [`Channel`] connects lazily (on the first RPC), so
    /// this never blocks and never fails for a merely-unreachable
    /// endpoint - only for a malformed URI.
    pub fn new(endpoint: impl Into<String>) -> Result<Self> {
        Self::with_channel_options(endpoint, ChannelOptions::default())
    }

    /// Like [`GrpcClient::new`], with the channel configured by `options`: the trust policy and
    /// client identity for TLS (an `https://` endpoint verifies the agent against the operating
    /// system's trust anchors unless `options.connect.trust` says otherwise), a deadline for every
    /// call, message size limits, and so on.
    pub fn with_channel_options(endpoint: impl Into<String>, options: ChannelOptions) -> Result<Self> {
        let endpoint = endpoint.into();
        if endpoint.trim().is_empty() {
            return Err(ClientError::GrpcConfig(format!(
                "invalid gRPC endpoint {endpoint:?}: it is empty"
            )));
        }
        let channel = Channel::new(&with_scheme(endpoint.trim()), options).map_err(|e| {
            ClientError::GrpcConfig(format!("invalid gRPC endpoint {endpoint:?}: {}", e.message()))
        })?;
        Ok(GrpcClient {
            channel,
            tenant: None,
            bearer_token: None,
            protocol_version: crate::PROTOCOL_VERSION.to_string(),
            extensions: Vec::new(),
        })
    }

    /// Builds a client for the first `GRPC` interface declared in
    /// `card.supportedInterfaces` (spec Section 8.3.2).
    pub fn from_agent_card(card: &AgentCard) -> Result<Self> {
        let interface = card
            .interface_for_binding(AgentInterface::GRPC)
            .ok_or(ClientError::NoGrpcInterface)?;
        let mut client = GrpcClient::new(interface.url.clone())?;
        client.tenant = interface.tenant.clone();
        Ok(client)
    }

    /// Fetches `{base_url}/.well-known/agent-card.json` (spec Section 8.2)
    /// over HTTP and builds a client from it. `base_url` should be the
    /// agent's origin, e.g. `https://agent.example.com` (no trailing
    /// slash required).
    pub async fn discover(base_url: &str) -> Result<(Self, AgentCard)> {
        let card = A2aClient::fetch_agent_card(base_url).await?;
        let client = Self::from_agent_card(&card)?;
        Ok((client, card))
    }

    /// Like [`GrpcClient::discover`], but additionally verifies the fetched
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

    /// Sets the `A2A-Extensions` service parameter sent with every
    /// request (spec Section 3.2.6), as the `a2a-extensions` gRPC metadata
    /// entry.
    pub fn with_extensions(mut self, extensions: Vec<String>) -> Self {
        self.extensions = extensions;
        self
    }

    /// Overrides the `A2A-Version` service parameter (defaults to
    /// [`crate::PROTOCOL_VERSION`]), sent as the `a2a-version` gRPC
    /// metadata entry.
    pub fn with_protocol_version(mut self, version: impl Into<String>) -> Self {
        self.protocol_version = version.into();
        self
    }

    /// Wraps `message` in a [`Request`] with this client's service
    /// parameters attached as gRPC metadata - which, per gRPC convention
    /// (and unlike ordinary HTTP headers), only allows ASCII-lowercase
    /// keys (see `server::grpc::GrpcService::credentials`).
    fn request<T>(&self, message: T) -> Result<Request<T>> {
        let mut req = Request::new(message);
        let metadata = &mut req.metadata;
        metadata
            .insert("a2a-version", &self.protocol_version)
            .map_err(|_| ClientError::GrpcConfig("invalid A2A-Version".to_string()))?;
        if !self.extensions.is_empty() {
            metadata
                .insert("a2a-extensions", &self.extensions.join(","))
                .map_err(|_| ClientError::GrpcConfig("invalid A2A-Extensions".to_string()))?;
        }
        if let Some(token) = &self.bearer_token {
            metadata
                .insert("authorization", &format!("Bearer {token}"))
                .map_err(|_| ClientError::GrpcConfig("invalid bearer token".to_string()))?;
        }
        Ok(req)
    }

    /// One unary call to `path`.
    async fn unary<Req, Resp>(&self, path: &'static str, message: Req) -> Result<Resp>
    where
        Req: ProtoMessage + Send + 'static,
        Resp: ProtoMessage + Send + 'static,
    {
        let request = self.request(message)?;
        grpc_bridge::unary(&self.channel, path, request)
            .await
            .map_err(status_to_client_error)
    }

    /// One server-streaming call to `path`, its replies converted as they arrive.
    async fn events<Req>(&self, path: &'static str, message: Req) -> Result<EventStream>
    where
        Req: ProtoMessage + Send + 'static,
    {
        let request = self.request(message)?;
        let replies = grpc_bridge::server_streaming::<Req, pb::StreamResponse>(&self.channel, path, request)
            .await
            .map_err(status_to_client_error)?;
        // `grpc_bridge` speaks `futures`; `Compat` hands it over as this crate's `Stream`.
        let events = Box::pin(replies.map(|item| match item {
            Ok(reply) => pb_stream_response_to_ours(reply).map_err(ClientError::from),
            Err(status) => Err(status_to_client_error(status)),
        }));
        Ok(Box::pin(Compat::new(events)))
    }

    /// `SendMessage` (spec Section 3.1.1). Blocks until the task reaches a
    /// terminal/interrupted state, unless `configuration.returnImmediately`
    /// is set.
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
        let response = self
            .unary(path::SEND_MESSAGE, our_send_message_request_to_pb(req))
            .await?;
        pb_send_message_response_to_ours(response).map_err(ClientError::from)
    }

    /// `SendStreamingMessage` (spec Section 3.1.2): sends a message and
    /// streams `Task`/`Message`/status/artifact updates as the agent
    /// produces them.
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
        self.events(path::SEND_STREAMING_MESSAGE, our_send_message_request_to_pb(req))
            .await
    }

    /// `GetTask` (spec Section 3.1.3).
    pub async fn get_task(&self, id: impl Into<String>, history_length: Option<i32>) -> Result<Task> {
        let req = GetTaskRequest {
            tenant: self.tenant.clone(),
            id: id.into(),
            history_length,
        };
        let task = self
            .unary(path::GET_TASK, our_get_task_request_to_pb(req))
            .await?;
        pb_task_to_ours(task).map_err(ClientError::from)
    }

    /// `ListTasks` (spec Section 3.1.4).
    pub async fn list_tasks(&self, mut req: ListTasksRequest) -> Result<ListTasksResponse> {
        req.tenant = self.tenant.clone();
        let res = self
            .unary(path::LIST_TASKS, our_list_tasks_request_to_pb(req))
            .await?;
        pb_list_tasks_response_to_ours(res).map_err(ClientError::from)
    }

    /// `CancelTask` (spec Section 3.1.5).
    pub async fn cancel_task(&self, id: impl Into<String>) -> Result<Task> {
        let req = CancelTaskRequest {
            tenant: self.tenant.clone(),
            id: id.into(),
            metadata: None,
        };
        let task = self
            .unary(path::CANCEL_TASK, our_cancel_task_request_to_pb(req))
            .await?;
        pb_task_to_ours(task).map_err(ClientError::from)
    }

    /// `SubscribeToTask` (spec Section 3.1.6): streams updates for a task
    /// that is not (yet) in a terminal state. The canonical
    /// `SubscribeToTaskRequest` has no resume-point field (unlike SSE's
    /// `Last-Event-ID`, which the JSON-RPC/REST bindings support), so a
    /// gRPC (re)subscribe always replays this task's whole buffered event
    /// log, then continues live - see `server::engine::Engine::subscribe_to_task`.
    pub async fn subscribe_to_task(&self, id: impl Into<String>) -> Result<EventStream> {
        let req = SubscribeToTaskRequest {
            tenant: self.tenant.clone(),
            id: id.into(),
        };
        self.events(path::SUBSCRIBE_TO_TASK, our_subscribe_to_task_request_to_pb(req))
            .await
    }

    /// `CreateTaskPushNotificationConfig` (spec Section 3.1.7).
    pub async fn create_push_notification_config(
        &self,
        mut config: TaskPushNotificationConfig,
    ) -> Result<TaskPushNotificationConfig> {
        config.tenant = self.tenant.clone();
        let created = self
            .unary(
                path::CREATE_TASK_PUSH_NOTIFICATION_CONFIG,
                our_push_config_to_pb(config),
            )
            .await?;
        Ok(pb_push_config_to_ours(created))
    }

    /// `GetTaskPushNotificationConfig` (spec Section 3.1.8).
    pub async fn get_push_notification_config(
        &self,
        task_id: impl Into<String>,
        id: impl Into<String>,
    ) -> Result<TaskPushNotificationConfig> {
        let req = GetTaskPushNotificationConfigRequest {
            tenant: self.tenant.clone(),
            task_id: task_id.into(),
            id: id.into(),
        };
        let config = self
            .unary(
                path::GET_TASK_PUSH_NOTIFICATION_CONFIG,
                our_get_push_notification_config_request_to_pb(req),
            )
            .await?;
        Ok(pb_push_config_to_ours(config))
    }

    /// `ListTaskPushNotificationConfigs` (spec Section 3.1.9).
    pub async fn list_push_notification_configs(
        &self,
        task_id: impl Into<String>,
    ) -> Result<ListTaskPushNotificationConfigsResponse> {
        let req = ListTaskPushNotificationConfigsRequest {
            tenant: self.tenant.clone(),
            task_id: task_id.into(),
            page_size: None,
            page_token: None,
        };
        let res = self
            .unary(
                path::LIST_TASK_PUSH_NOTIFICATION_CONFIGS,
                our_list_push_notification_configs_request_to_pb(req),
            )
            .await?;
        Ok(pb_list_push_notification_configs_response_to_ours(res))
    }

    /// `DeleteTaskPushNotificationConfig` (spec Section 3.1.10).
    pub async fn delete_push_notification_config(
        &self,
        task_id: impl Into<String>,
        id: impl Into<String>,
    ) -> Result<()> {
        let req = DeleteTaskPushNotificationConfigRequest {
            tenant: self.tenant.clone(),
            task_id: task_id.into(),
            id: id.into(),
        };
        let _: rusty_prost::wkt::Empty = self
            .unary(
                path::DELETE_TASK_PUSH_NOTIFICATION_CONFIG,
                our_delete_push_notification_config_request_to_pb(req),
            )
            .await?;
        Ok(())
    }

    /// `GetExtendedAgentCard` (spec Section 3.1.11).
    pub async fn get_extended_agent_card(&self) -> Result<AgentCard> {
        let req = GetExtendedAgentCardRequest {
            tenant: self.tenant.clone(),
        };
        let card = self
            .unary(
                path::GET_EXTENDED_AGENT_CARD,
                our_get_extended_agent_card_request_to_pb(req),
            )
            .await?;
        pb_agent_card_to_ours(card).map_err(ClientError::from)
    }
}
