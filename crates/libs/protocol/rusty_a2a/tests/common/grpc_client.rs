//! A typed `A2AService` client for tests, over the first-party gRPC stack (`rusty_tonic`). It keeps
//! the shape the server tests were written against (a request that carries metadata, a response with
//! `into_inner`, an interceptor that runs first), so they drive the server with raw `pb` messages
//! and read its `Status` without a third-party client. The tests run on `tokio`; the channel runs
//! on `rusty_tokio`'s fallback runtime, which [`Channel::connect`] installs.
#![allow(dead_code, clippy::unwrap_used, missing_docs)]

pub use rusty_a2a::pb::*;
#[allow(unused_imports)]
pub use rusty_tonic::{Code, Status};

use std::convert::Infallible;
use std::str::FromStr;
use std::time::Duration;

use rusty_tonic::client::{ChannelOptions, Request as Wire};
use rusty_tonic::MetadataMap;

/// The service's name in a request path.
const SERVICE: &str = "lf.a2a.v1.A2AService";

/// A request: the message and the metadata to send with it.
pub struct Request<T> {
    pub message: T,
    metadata: Meta,
    timeout: Option<Duration>,
}

impl<T> Request<T> {
    pub fn new(message: T) -> Self {
        Request {
            message,
            metadata: Meta(MetadataMap::new()),
            timeout: None,
        }
    }

    pub fn metadata_mut(&mut self) -> &mut Meta {
        &mut self.metadata
    }

    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = Some(timeout);
    }
}

/// A request, or a bare message to send as one.
pub trait IntoRequest<T> {
    fn into_request(self) -> Request<T>;
}

impl<T> IntoRequest<T> for Request<T> {
    fn into_request(self) -> Request<T> {
        self
    }
}

macro_rules! bare_messages {
    ($($t:ty),*) => {$(
        impl IntoRequest<$t> for $t {
            fn into_request(self) -> Request<$t> {
                Request::new(self)
            }
        }
    )*};
}

bare_messages!(
    SendMessageRequest,
    GetTaskRequest,
    ListTasksRequest,
    CancelTaskRequest,
    TaskPushNotificationConfig,
    GetTaskPushNotificationConfigRequest,
    ListTaskPushNotificationConfigsRequest,
    GetExtendedAgentCardRequest,
    DeleteTaskPushNotificationConfigRequest,
    SubscribeToTaskRequest
);

/// The replies of a streaming call.
pub struct Streaming<T>(rusty_tonic::client::Streaming<T>);

impl<T> std::fmt::Debug for Streaming<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Streaming")
    }
}

impl<T: rusty_prost::Message> Streaming<T> {
    /// The next reply, or `None` once the server has finished the call cleanly.
    pub async fn next(&mut self) -> Option<Result<T, Status>> {
        self.0.message().await.transpose()
    }

    pub async fn message(&mut self) -> Result<Option<T>, Status> {
        self.0.message().await
    }
}

/// The metadata of a [`Request`].
pub struct Meta(MetadataMap);

/// One ASCII metadata value, parsed from a `&str` as `tonic`'s was.
pub struct Value(String);

impl FromStr for Value {
    type Err = Infallible;

    fn from_str(s: &str) -> Result<Self, Infallible> {
        Ok(Value(s.to_string()))
    }
}

impl Meta {
    pub fn insert(&mut self, key: &str, value: Value) {
        self.0.insert(key, &value.0).unwrap();
    }
}

/// A reply and its metadata.
#[derive(Debug)]
pub struct Response<T>(rusty_tonic::client::Response<T>);

impl<T> Response<T> {
    pub fn into_inner(self) -> T {
        self.0.message
    }

    pub fn metadata(&self) -> &MetadataMap {
        &self.0.metadata
    }
}

/// Where to connect: `Channel::from_shared(url)?.connect().await?`.
pub struct Channel(rusty_tonic::client::Channel);

pub struct Endpoint(String);

impl Channel {
    pub fn from_shared(url: String) -> Result<Endpoint, Status> {
        Ok(Endpoint(url))
    }
}

impl Endpoint {
    /// A channel to the server. Calls from `tokio` need `rusty_tokio`'s fallback runtime.
    pub async fn connect(self) -> Result<Channel, Status> {
        let _ = rusty_tokio::runtime::install_fallback();
        let channel = rusty_tonic::client::Channel::new(&self.0, ChannelOptions::default())?;
        Ok(Channel(channel))
    }
}

/// Runs before each call and may add metadata, as a `tonic` interceptor did.
pub type Interceptor = fn(Request<()>) -> Result<Request<()>, Status>;

pub mod a2a_service_client {
    use super::*;

    /// Calls `A2AService`.
    #[derive(Clone)]
    pub struct A2aServiceClient {
        channel: rusty_tonic::client::Channel,
        interceptor: Option<Interceptor>,
    }

    impl A2aServiceClient {
        pub fn new(channel: Channel) -> Self {
            A2aServiceClient {
                channel: channel.0,
                interceptor: None,
            }
        }

        pub fn with_interceptor(channel: Channel, interceptor: Interceptor) -> Self {
            A2aServiceClient {
                channel: channel.0,
                interceptor: Some(interceptor),
            }
        }

        fn prepare<Rq>(&self, request: Request<Rq>) -> Result<Wire<Rq>, Status> {
            let Request {
                message,
                metadata,
                timeout,
            } = request;
            let metadata = match self.interceptor {
                None => metadata,
                Some(f) => {
                    f(Request {
                        message: (),
                        metadata,
                        timeout: None,
                    })?
                    .metadata
                }
            };
            let mut wire = Wire::new(message);
            wire.metadata = metadata.0;
            wire.timeout = timeout;
            Ok(wire)
        }

        async fn unary<Rq: rusty_prost::Message, Rs: rusty_prost::Message>(
            &mut self,
            method: &str,
            request: Request<Rq>,
        ) -> Result<Response<Rs>, Status> {
            let wire = self.prepare(request)?;
            let path = format!("/{SERVICE}/{method}");
            self.channel.unary(&path, wire).await.map(Response)
        }

        async fn streaming<Rq: rusty_prost::Message, Rs: rusty_prost::Message>(
            &mut self,
            method: &str,
            request: Request<Rq>,
        ) -> Result<Response<Streaming<Rs>>, Status> {
            let wire = self.prepare(request)?;
            let path = format!("/{SERVICE}/{method}");
            let stream = self.channel.server_streaming(&path, wire).await?;
            Ok(Response(rusty_tonic::client::Response {
                message: Streaming(stream),
                metadata: MetadataMap::new(),
                trailers: MetadataMap::new(),
            }))
        }
    }

    /// The RPCs. Each is `name(request) -> Response<reply>` (or a stream of replies).
    macro_rules! rpcs {
        ($($name:ident, $method:literal, $rq:ty => $rs:ty;)*) => {
            impl A2aServiceClient {
                $(
                    #[doc = concat!("`", $method, "`.")]
                    pub async fn $name(
                        &mut self,
                        request: impl IntoRequest<$rq>,
                    ) -> Result<Response<$rs>, Status> {
                        self.unary($method, request.into_request()).await
                    }
                )*
            }
        };
    }

    rpcs! {
        send_message, "SendMessage", SendMessageRequest => SendMessageResponse;
        get_task, "GetTask", GetTaskRequest => Task;
        list_tasks, "ListTasks", ListTasksRequest => ListTasksResponse;
        cancel_task, "CancelTask", CancelTaskRequest => Task;
        create_task_push_notification_config, "CreateTaskPushNotificationConfig",
            TaskPushNotificationConfig => TaskPushNotificationConfig;
        get_task_push_notification_config, "GetTaskPushNotificationConfig",
            GetTaskPushNotificationConfigRequest => TaskPushNotificationConfig;
        list_task_push_notification_configs, "ListTaskPushNotificationConfigs",
            ListTaskPushNotificationConfigsRequest => ListTaskPushNotificationConfigsResponse;
        get_extended_agent_card, "GetExtendedAgentCard", GetExtendedAgentCardRequest => AgentCard;
        delete_task_push_notification_config, "DeleteTaskPushNotificationConfig",
            DeleteTaskPushNotificationConfigRequest => Empty;
    }

    impl A2aServiceClient {
        /// `SendStreamingMessage`.
        pub async fn send_streaming_message(
            &mut self,
            request: impl IntoRequest<SendMessageRequest>,
        ) -> Result<Response<Streaming<StreamResponse>>, Status> {
            self.streaming("SendStreamingMessage", request.into_request())
                .await
        }

        /// `SubscribeToTask`.
        pub async fn subscribe_to_task(
            &mut self,
            request: impl IntoRequest<SubscribeToTaskRequest>,
        ) -> Result<Response<Streaming<StreamResponse>>, Status> {
            self.streaming("SubscribeToTask", request.into_request()).await
        }
    }
}
