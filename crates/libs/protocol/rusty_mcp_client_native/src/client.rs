//! A blocking MCP client over any [`Transport`]: the handshake, calls that
//! wait for their answer while handling whatever else arrives, and typed
//! helpers for the calls consumers make, including driving multi-round-trip
//! input and tasks to a final result.
//!
//! One call is in flight at a time (the client is `&mut`); concurrency is the
//! async facade's job.

use crate::error::ClientError;
use crate::session::{ClientConfig, ClientSession, Incoming};
use crate::transport::{HeaderOverride, Recv, Transport};
use rusty_json::Value;
use rusty_mcp_proto::skill;
use rusty_mcp_proto::task::{method as task_method, TaskPayload};
use rusty_mcp_proto::{
    header_params, CallToolResponse, CallToolResult, CompleteParams, CompleteResult, ElicitAction,
    ElicitParams, ElicitResult, ErrorCode, ErrorData, GetPromptParams, GetPromptResult,
    GetSkillParams, GetSkillResult, HeaderParam, HeaderParamError, InputRequest, ListPromptsResult,
    ListResourceTemplatesResult, ListResourcesResult, ListSkillsResult, ListToolsResult, Message,
    PaginatedParams, Prompt, ReadResourceParams, ReadResourceResult, Resource, ResourceTemplate,
    Skill, Tool, Wire,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Most times one call may be sent back for input.
pub const MAX_ROUNDS: u32 = 8;

/// What the application does with what the server sends unprompted.
pub trait Handler {
    /// A notification (progress, list changes, resource updates, ...).
    fn notification(&mut self, _method: &str, _params: Option<&Value>) {}

    /// A request from the server. The default refuses everything.
    ///
    /// # Errors
    /// Whatever should be sent back as the JSON-RPC error.
    fn request(&mut self, method: &str, _params: Option<&Value>) -> Result<Value, ErrorData> {
        Err(ErrorData::new(
            ErrorCode::METHOD_NOT_FOUND,
            format!("this client does not handle {method:?}"),
        ))
    }

    /// The user's answer to an elicitation, whether it arrives as a
    /// multi-round-trip `inputRequests` entry or inside a task. The default
    /// declines.
    fn elicit(&mut self, _params: &ElicitParams) -> ElicitResult {
        ElicitResult {
            action: ElicitAction::Decline,
            content: None,
            meta: None,
        }
    }
}

/// A handler that ignores everything and declines every question.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHandler;

impl Handler for NoHandler {}

/// A connected client.
pub struct Client<T: Transport, H: Handler = NoHandler> {
    session: ClientSession,
    transport: T,
    handler: H,
    timeout: Duration,
    /// The `x-mcp-header` annotations of each tool last listed.
    header_params: HashMap<String, Vec<HeaderParam>>,
    /// Tools the last listing dropped for invalid annotations, and why.
    rejected_tools: Vec<(String, HeaderParamError)>,
}

/// The `Mcp-Param-*` headers for a call with `arguments` to a tool annotated
/// with `params`. Encoding needs the `http` feature; without it there is no
/// transport that sends them. A proxy that forwards raw `tools/call`
/// requests uses this to mirror the arguments as the client would.
pub fn param_headers(params: &[HeaderParam], arguments: Option<&Value>) -> HeaderOverride {
    #[cfg(feature = "http")]
    let set = params
        .iter()
        .filter_map(|p| {
            let value = p.value_in(arguments)?;
            Some((p.header_name(), crate::http::header_safe(&value)))
        })
        .collect();
    #[cfg(not(feature = "http"))]
    let set = {
        let _ = (params, arguments);
        Vec::new()
    };
    HeaderOverride {
        set,
        remove: Vec::new(),
    }
}

fn rpc(e: ErrorData) -> ClientError {
    ClientError::Rpc(e)
}

impl<T: Transport, H: Handler> Client<T, H> {
    /// Shake hands with the server: `server/discover` first when the config
    /// allows a stateless revision, falling back to `initialize` when the
    /// server turns out to be classic. `timeout` bounds the whole handshake, both
    /// steps together; afterwards calls wait up to `ClientConfig::call_timeout`.
    ///
    /// # Errors
    /// The transport failed, the server did not answer within `timeout`, or
    /// no revision is shared.
    pub fn connect(
        transport: T,
        config: ClientConfig,
        handler: H,
        timeout: Duration,
    ) -> Result<Self, ClientError> {
        let mut client = Self {
            session: ClientSession::new(config),
            transport,
            handler,
            timeout,
            header_params: HashMap::new(),
            rejected_tools: Vec::new(),
        };
        client.handshake()?;
        client.timeout = client.session.call_timeout();
        Ok(client)
    }

    /// The whole handshake, discovery and `initialize` together, gets the
    /// timeout `connect` was given: one deadline, not one per step.
    fn handshake(&mut self) -> Result<(), ClientError> {
        let deadline = Instant::now() + self.timeout;
        if self.session.prefers_stateless() && self.discover(deadline)? {
            return Ok(());
        }
        self.within(deadline)?;
        let (id, message) = self.session.initialize_request()?;
        let result = self.exchange(id, &message, &HeaderOverride::default())?;
        self.session.on_initialize(&result)?;
        self.announce_version();
        let initialized = self.session.initialized_notification();
        self.transport.send(&initialized)?;
        Ok(())
    }

    /// `server/discover`, carrying `_meta` like every stateless request (a
    /// server may refuse a bare one, and a stdio server may then hang up).
    /// Whether it settled a stateless revision; `false` leaves the transport
    /// as it was, for `initialize`.
    fn discover(&mut self, deadline: Instant) -> Result<bool, ClientError> {
        let Some(tried) = self.session.discovery_version() else {
            return Ok(false);
        };
        self.within(deadline)?;
        // An HTTP server checks the revision header against `_meta`.
        self.transport.set_protocol_version(&tried);
        let (id, message) = self.session.discover_request_with_meta(&tried);
        let outcome = match self.exchange(id, &message, &HeaderOverride::default()) {
            Ok(result) => self.session.on_discover(&result),
            Err(e) => Err(e),
        };
        match outcome {
            Ok(true) => {
                self.announce_version();
                Ok(true)
            }
            Ok(false) => {
                self.transport.clear_protocol_version();
                Ok(false)
            }
            Err(ClientError::Rpc(e)) if self.session.falls_back_to_initialize(&e) => {
                self.transport.clear_protocol_version();
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// Let the next exchange take what is left of `deadline`, or fail if
    /// nothing is.
    fn within(&mut self, deadline: Instant) -> Result<(), ClientError> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ClientError::Timeout);
        }
        self.timeout = left;
        Ok(())
    }

    fn announce_version(&mut self) {
        if let Some(version) = self.session.negotiated().cloned() {
            self.transport.set_protocol_version(&version);
        }
    }

    /// Wait up to `wait` for something from the server and handle it
    /// (notifications go to the handler, server requests are answered).
    /// Returns whether anything arrived. Use it to receive notifications
    /// between calls, for example resource updates on a classic HTTP session.
    ///
    /// # Errors
    /// Transport failure, or the server closed the connection.
    pub fn pump(&mut self, wait: Duration) -> Result<bool, ClientError> {
        match self.transport.recv(wait)? {
            Recv::Timeout => Ok(false),
            Recv::Closed => Err(ClientError::Closed),
            Recv::Message(m) => {
                match self.session.accept(m) {
                    Incoming::Notification { method, params } => {
                        self.handler.notification(&method, params.as_ref());
                    }
                    Incoming::Request { id, method, params } => {
                        let answer = match self.handler.request(&method, params.as_ref()) {
                            Ok(result) => Message::Response { id, result },
                            Err(error) => Message::error(Some(id), error),
                        };
                        self.transport.send(&answer)?;
                    }
                    Incoming::Response { .. } | Incoming::Stray(_) => {}
                }
                Ok(true)
            }
        }
    }

    /// The protocol state: negotiated revision, what the server said about
    /// itself.
    pub fn session(&self) -> &ClientSession {
        &self.session
    }

    /// The handler, to read what it collected.
    pub fn handler(&self) -> &H {
        &self.handler
    }

    /// Send `message` (a request already registered with the session) and
    /// wait for its answer.
    fn exchange(
        &mut self,
        id: rusty_mcp_proto::RequestId,
        message: &Message,
        overrides: &HeaderOverride,
    ) -> Result<Value, ClientError> {
        self.transport.send_with(message, overrides)?;
        let deadline = Instant::now() + self.timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let cancel = self.session.cancel(&id, Some("timed out"));
                let _ = self.transport.send(&cancel);
                self.session.forget(&id);
                return Err(ClientError::Timeout);
            }
            match self.transport.recv(left)? {
                Recv::Timeout => continue,
                Recv::Closed => return Err(ClientError::Closed),
                Recv::Message(m) => match self.session.accept(m) {
                    Incoming::Response { id: got, result } if got == id => {
                        return result.map_err(rpc);
                    }
                    Incoming::Response { .. } | Incoming::Stray(_) => {}
                    Incoming::Notification { method, params } => {
                        self.handler.notification(&method, params.as_ref());
                    }
                    Incoming::Request { id, method, params } => {
                        let answer = match self.handler.request(&method, params.as_ref()) {
                            Ok(result) => Message::Response { id, result },
                            Err(error) => Message::error(Some(id), error),
                        };
                        self.transport.send(&answer)?;
                    }
                },
            }
        }
    }

    /// How long each later call may wait for its answer, replacing what the
    /// config said. For a caller that budgets a whole operation and gives
    /// each call what is left of it.
    pub fn set_call_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// Any request, answered with its raw result.
    ///
    /// # Errors
    /// Transport failure, timeout, or the server's error.
    pub fn call(&mut self, method: &str, params: Option<Value>) -> Result<Value, ClientError> {
        self.call_with(method, params, &HeaderOverride::default())
    }

    /// [`Client::call`] with `overrides` applied to the HTTP request that
    /// carries it (ignored over stdio).
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn call_with(
        &mut self,
        method: &str,
        params: Option<Value>,
        overrides: &HeaderOverride,
    ) -> Result<Value, ClientError> {
        let (id, message) = self.session.request(method, params);
        self.exchange(id, &message, overrides)
    }

    /// Any notification.
    ///
    /// # Errors
    /// Transport failure.
    pub fn notify(&mut self, method: &str, params: Option<Value>) -> Result<(), ClientError> {
        let message = self.session.notification(method, params);
        self.transport.send(&message)?;
        Ok(())
    }

    /// `ping`.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn ping(&mut self) -> Result<(), ClientError> {
        self.call("ping", None).map(|_| ())
    }

    fn typed<R: Wire>(&mut self, method: &str, params: &impl Wire) -> Result<R, ClientError> {
        let result = self.call(method, Some(params.to_value()))?;
        Ok(R::from_value(&result)?)
    }

    /// Whether `x-mcp-header` applies: a transport that mirrors arguments
    /// into headers, at a revision that defines them.
    fn mirrors_params(&self) -> bool {
        self.transport.mirrors_tool_params() && self.session.is_stateless()
    }

    /// `tools/call` with `params`, its `Mcp-Param-*` headers derived from the
    /// tool's annotations. A server that answers `HeaderMismatch` may have
    /// changed the tool since it was listed: list again and retry once.
    fn call_tool_raw(
        &mut self,
        params: &rusty_mcp_proto::tool::CallToolParams,
    ) -> Result<CallToolResponse, ClientError> {
        let send = |c: &mut Self| {
            let annotated = c
                .header_params
                .get(&params.name)
                .map_or(&[][..], Vec::as_slice);
            let headers = param_headers(annotated, params.arguments.as_ref());
            c.call_with("tools/call", Some(params.to_value()), &headers)
        };
        let result = match send(self) {
            Err(ClientError::Rpc(e))
                if e.code == ErrorCode::HEADER_MISMATCH && self.mirrors_params() =>
            {
                self.list_tools()?;
                send(self)?
            }
            other => other?,
        };
        Ok(CallToolResponse::from_value(&result)?)
    }

    /// Tools the last [`Client::list_tools`] left out because their
    /// `x-mcp-header` annotations break the spec's constraints, each with the
    /// reason. Only over a transport that mirrors them (HTTP), at 2026-07-28.
    pub fn rejected_tools(&self) -> &[(String, HeaderParamError)] {
        &self.rejected_tools
    }

    fn pages<P, R>(
        &mut self,
        method: &str,
        mut next: impl FnMut(R) -> (Vec<P>, Option<String>),
    ) -> Result<Vec<P>, ClientError>
    where
        R: Wire,
    {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = PaginatedParams {
                cursor: cursor.take(),
                meta: None,
            };
            let page: R = self.typed(method, &params)?;
            let (items, following) = next(page);
            all.extend(items);
            match following {
                Some(c) => cursor = Some(c),
                None => return Ok(all),
            }
        }
    }

    /// Every tool, following the pages.
    ///
    /// # Errors
    /// As [`Client::call`].
    /// Over HTTP at 2026-07-28 a tool with invalid `x-mcp-header`
    /// annotations is left out, as the spec requires; see
    /// [`Client::rejected_tools`].
    pub fn list_tools(&mut self) -> Result<Vec<Tool>, ClientError> {
        let tools = self.pages("tools/list", |r: ListToolsResult| {
            (r.tools, r.paging.next_cursor)
        })?;
        self.header_params.clear();
        self.rejected_tools.clear();
        if !self.mirrors_params() {
            return Ok(tools);
        }
        let mut kept = Vec::with_capacity(tools.len());
        for tool in tools {
            match header_params(&tool.input_schema) {
                Ok(params) => {
                    if !params.is_empty() {
                        self.header_params.insert(tool.name.clone(), params);
                    }
                    kept.push(tool);
                }
                Err(why) => self.rejected_tools.push((tool.name, why)),
            }
        }
        Ok(kept)
    }

    /// Every prompt.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn list_prompts(&mut self) -> Result<Vec<Prompt>, ClientError> {
        self.pages("prompts/list", |r: ListPromptsResult| {
            (r.prompts, r.paging.next_cursor)
        })
    }

    /// Every resource.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn list_resources(&mut self) -> Result<Vec<Resource>, ClientError> {
        self.pages("resources/list", |r: ListResourcesResult| {
            (r.resources, r.paging.next_cursor)
        })
    }

    /// Every resource template.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn list_resource_templates(&mut self) -> Result<Vec<ResourceTemplate>, ClientError> {
        self.pages(
            "resources/templates/list",
            |r: ListResourceTemplatesResult| (r.resource_templates, r.paging.next_cursor),
        )
    }

    /// Every skill (extension `io.modelcontextprotocol/skills`), following
    /// the pages. Call it only when the server declares the extension; a
    /// listing may be partial, and [`Client::get_skill`] still answers for a
    /// skill it leaves out.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn list_skills(&mut self) -> Result<Vec<Skill>, ClientError> {
        self.pages(skill::method::LIST, |r: ListSkillsResult| {
            (r.skills, r.paging.next_cursor)
        })
    }

    /// `skills/get`: the entry for the skill whose `SKILL.md` is at `uri`.
    ///
    /// # Errors
    /// As [`Client::call`]; the server answers `-32602` when `uri` names no
    /// skill it serves.
    pub fn get_skill(&mut self, uri: &str) -> Result<Skill, ClientError> {
        let got: GetSkillResult = self.typed(skill::method::GET, &GetSkillParams::new(uri))?;
        Ok(got.skill)
    }

    /// `prompts/get`.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn get_prompt(
        &mut self,
        name: &str,
        arguments: Option<Value>,
    ) -> Result<GetPromptResult, ClientError> {
        let mut params = GetPromptParams::new(name);
        params.arguments = arguments;
        self.typed("prompts/get", &params)
    }

    /// `resources/read`.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn read_resource(&mut self, uri: &str) -> Result<ReadResourceResult, ClientError> {
        self.typed("resources/read", &ReadResourceParams::new(uri))
    }

    /// `completion/complete`.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn complete(&mut self, params: &CompleteParams) -> Result<CompleteResult, ClientError> {
        self.typed("completion/complete", params)
    }

    /// One `tools/call`, answered as the server answered: a result, a request
    /// for input, or a task.
    ///
    /// # Errors
    /// As [`Client::call`].
    pub fn call_tool_once(
        &mut self,
        name: &str,
        arguments: Option<Value>,
    ) -> Result<CallToolResponse, ClientError> {
        let mut params = rusty_mcp_proto::tool::CallToolParams::new(name);
        params.arguments = arguments;
        self.call_tool_raw(&params)
    }

    /// `tools/call` driven to its end: questions are put to the handler and
    /// the call retried with the answers, a task is polled until it finishes.
    ///
    /// # Errors
    /// As [`Client::call`]; [`ClientError::TooManyRounds`] when the server
    /// keeps asking; [`ClientError::TaskEnded`] when a task fails or is
    /// cancelled.
    pub fn call_tool(
        &mut self,
        name: &str,
        arguments: Option<Value>,
    ) -> Result<CallToolResult, ClientError> {
        let mut responses: Option<Value> = None;
        let mut state: Option<String> = None;
        for _ in 0..MAX_ROUNDS {
            let mut params = rusty_mcp_proto::tool::CallToolParams::new(name);
            params.arguments = arguments.clone();
            params.input_responses = responses.take();
            params.request_state = state.take();
            match self.call_tool_raw(&params)? {
                CallToolResponse::Complete(result) => return Ok(result),
                CallToolResponse::Task(created) => {
                    return self.finish_task(&created.task.task_id, created.task.poll_interval_ms)
                }
                CallToolResponse::InputRequired(more) => {
                    state = more.request_state;
                    let requests = more.input_requests.unwrap_or_default();
                    responses =
                        Some(self.answer_all(requests.iter().map(|(k, v)| (k.as_str(), v))));
                }
            }
        }
        Err(ClientError::TooManyRounds(MAX_ROUNDS))
    }

    /// The handler's answer to each question, keyed as asked.
    fn answer_all<'a>(
        &mut self,
        requests: impl Iterator<Item = (&'a str, &'a InputRequest)>,
    ) -> Value {
        let mut out = Value::object();
        for (key, request) in requests {
            let answer = match request
                .params
                .as_ref()
                .filter(|_| request.method == "elicitation/create")
                .and_then(|p| ElicitParams::from_value(p).ok())
            {
                Some(params) => self.handler.elicit(&params),
                // Sampling and roots are not offered by this client.
                None => ElicitResult {
                    action: ElicitAction::Decline,
                    content: None,
                    meta: None,
                },
            };
            out.insert(key, answer.to_value());
        }
        out
    }

    /// Poll a task until it ends, answering its questions.
    fn finish_task(
        &mut self,
        task_id: &str,
        poll_ms: Option<u64>,
    ) -> Result<CallToolResult, ClientError> {
        let pause = Duration::from_millis(poll_ms.unwrap_or(100).clamp(10, 1000));
        let deadline = Instant::now() + self.timeout.max(Duration::from_secs(60));
        loop {
            let mut params = Value::object();
            params.insert("taskId", task_id);
            let got = self.call(task_method::GET, Some(params))?;
            let task = rusty_mcp_proto::task::GetTaskResult::from_value(&got)?.task;
            match task.payload() {
                TaskPayload::Completed { result } => {
                    return Ok(CallToolResult::from_value(result)?);
                }
                TaskPayload::Failed { error } => {
                    return Err(ClientError::TaskEnded(error.to_json_string()));
                }
                TaskPayload::Cancelled => {
                    return Err(ClientError::TaskEnded("cancelled".to_owned()));
                }
                TaskPayload::InputRequired { input_requests } => {
                    let answers =
                        self.answer_all(input_requests.iter().map(|(k, v)| (k.as_str(), v)));
                    let mut update = Value::object();
                    update.insert("taskId", task_id);
                    update.insert("inputResponses", answers);
                    self.call(task_method::UPDATE, Some(update))?;
                }
                TaskPayload::Working => {}
            }
            if Instant::now() > deadline {
                return Err(ClientError::Timeout);
            }
            std::thread::sleep(pause);
        }
    }
}
