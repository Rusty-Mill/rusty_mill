//! The LLM gateway: an OpenAI-compatible front end over several providers.
//!
//! An `ai` backend terminates the OpenAI chat-completions API and speaks
//! whatever the configured provider speaks, so a client switches provider by
//! editing the gateway's configuration rather than its own code.
//!
//! # What is and is not translated
//!
//! For an OpenAI-compatible provider the body is forwarded essentially
//! unchanged — only `model` is overridden and credentials swapped — so tool
//! definitions, `response_format` and anything else this crate has never heard
//! of survive intact. Anthropic and Gemini get real translations, in
//! [`translate`] and [`stream`], because the shapes genuinely differ.
//!
//! Gemini differs in one more way worth knowing up front: it names the model
//! and the method in the URL rather than the body, so its address is built per
//! request from what the caller asked for. See [`translate::gemini`].
//!
//! # Requests are buffered, responses are not
//!
//! The request body has to be read to translate it, and chat requests are
//! small JSON. Responses stream: an LLM response is the one thing a client
//! most wants incrementally, and collecting it would turn a token-by-token
//! answer into a long silence followed by a wall of text.

pub mod guard;
mod keyfile;
mod provider;
mod shape;
pub mod stream;
pub mod tools;
pub mod translate;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentgateway_config::{AiBackend, BackendAuth, Policies, RateLimitKind};
use agentgateway_core::{Headers, RateLimiter, Retry, RetryAfter, Rewrite};
use bytes::{Bytes, BytesMut};
use http::{HeaderMap, HeaderName, HeaderValue, Request, Response, StatusCode, Uri, header};
use http_body::Frame;
use http_body_util::{BodyExt, StreamBody};
use serde_json::Value;

use guard::{Decision, Guard, webhook::Context as GuardContext};
pub use provider::{Provider, ProviderError};
use shape::{Shape, caching::Caching};
use stream::EventParser;
use translate::Usage;

/// Largest request body accepted on an `ai` route.
///
/// A chat request is small JSON. The bound exists because the body must be
/// buffered to be translated, and an unbounded buffer on a public endpoint is
/// a memory limit waiting to be found.
pub const MAX_REQUEST_BYTES: u64 = 4 * 1024 * 1024;

/// Largest upstream response body this gateway buffers before giving up.
///
/// Larger than [`MAX_REQUEST_BYTES`]: an answer legitimately runs longer than
/// the request that produced it, and refusing an ordinary long completion the
/// way an oversized inbound body is refused would be treating a normal
/// response as abuse. It is still bounded for the same reason the request is
/// -- see [`read_capped`], which enforces it chunk by chunk.
pub const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;

/// Failure to build an LLM backend.
#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    /// The provider is not served by this build.
    #[error(transparent)]
    Provider(#[from] ProviderError),
    /// A route's `requestHeaderModifier` named something HTTP cannot represent.
    #[error(transparent)]
    HeaderModifier(#[from] agentgateway_core::HeaderError),
    /// A route's `urlRewrite` named an authority HTTP cannot represent.
    #[error(transparent)]
    Rewrite(#[from] agentgateway_core::RewriteError),
    /// A route's `localRateLimit` describes a bucket that cannot work.
    #[error(transparent)]
    RateLimit(#[from] agentgateway_core::RateLimitError),
    /// A route's `promptGuard` holds a pattern that will not compile.
    #[error(transparent)]
    Guard(#[from] guard::GuardError),
    /// A `urlRewrite` was asked to act on an endpoint that is not a URL.
    #[error(
        "{at}.urlRewrite: `{endpoint}` is not an absolute URL, so there is nothing to rewrite; \
         check `hostOverride`"
    )]
    Endpoint {
        /// Where in the configuration it came from.
        at: String,
        /// The endpoint that would have been dialled.
        endpoint: String,
    },
    /// A route's `backendAuth.keyFile` gives no key.
    #[error(transparent)]
    KeyFile(#[from] keyfile::KeyFileError),
    /// The environment's proxy settings name a proxy this gateway cannot
    /// use. Failing here keeps traffic that must go through a proxy from
    /// silently going direct.
    #[error("the environment's proxy settings cannot be used: {0}")]
    Proxy(#[from] rusty_request::Error),
}

/// The body an LLM response carries.
pub type LlmBody = http_body_util::combinators::BoxBody<Bytes, std::convert::Infallible>;

/// An `ai` backend.
pub struct LlmBackend {
    provider: Provider,
    /// Model forced by configuration, overriding whatever the caller asked for.
    model: Option<String>,
    /// Credential presented to the provider.
    key: Option<Key>,
    /// The route's `requestHeaderModifier`, applied to the provider request.
    ///
    /// The request that leaves here is built by this crate rather than
    /// forwarded, so nothing else would ever apply it: an `ai` route's
    /// modifier used to parse and do nothing.
    request_headers: Option<Headers>,
    /// The provider's endpoint, with the route's `urlRewrite` applied.
    ///
    /// Resolved once, because a rewrite of a fixed address is itself fixed.
    /// For OpenAI and Anthropic this is the whole URL a request goes to. For
    /// Gemini it is the base, and the model and method are appended per
    /// request — see [`Provider::request_url`].
    endpoint: String,
    /// The route's `retry`, applied to the provider request.
    ///
    /// Consumed only by the `host` proxy before: an `ai` route asking for
    /// three attempts got exactly one. See [`LlmBackend::send`].
    retry: Option<Retry>,
    /// The route's `ai` policy, applied to the request body.
    ///
    /// Runs on the OpenAI-shaped body before translation, which is the only
    /// place a rule written once means the same thing for every provider.
    shape: Option<Shape>,
    /// The route's `ai.promptCaching`, applied after translation.
    ///
    /// A cache breakpoint is a provider-specific annotation on a
    /// provider-specific shape, so unlike the rest of the policy it cannot run
    /// on the OpenAI body. See [`shape::caching`].
    caching: Option<Caching>,
    /// The route's `ai.promptGuard`, applied to the prompt and the answer.
    ///
    /// A response rule makes a streamed answer buffer; see [`guard`] for why
    /// that is the only honest option.
    guard: Option<Guard>,
    /// The route's `localRateLimit` entries of `type: tokens`.
    ///
    /// Shared rather than borrowed because a streamed response reports its
    /// usage from inside a `'static` stream, long after `handle` has returned
    /// the body.
    tokens: Option<Arc<RateLimiter>>,
    /// How long one attempt may take, its body included.
    timeout: Duration,
    client: rusty_request::Client,
}

impl std::fmt::Debug for LlmBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LlmBackend")
            .field("provider", &self.provider.name())
            .field("model", &self.model)
            // Never the key.
            .finish_non_exhaustive()
    }
}

impl LlmBackend {
    /// Build a backend for a route's `ai` configuration.
    ///
    /// `matched_prefix` is the route's sole `pathPrefix` match, when it has
    /// exactly one; it is what a `urlRewrite.path.prefix` anchors on. See
    /// [`resolve_endpoint`].
    pub fn new(
        backend: &AiBackend,
        policies: &Policies,
        matched_prefix: Option<&str>,
        at: &str,
    ) -> Result<Self, LlmError> {
        let provider = Provider::new(&backend.provider, at)?;
        let model = provider.forced_model().map(str::to_string);
        let endpoint = resolve_endpoint(&provider, policies, matched_prefix, at)?;

        let request_headers = match policies.request_header_modifier.as_ref() {
            Some(modifier) => Some(Headers::new(
                modifier,
                &format!("{at}.requestHeaderModifier"),
            )?),
            None => None,
        };

        // `passthrough` is meaningless here: a provider API key is not the
        // caller's bearer token, and forwarding one as the other would send a
        // user's credential to OpenAI.
        let key = match policies.backend_auth.as_ref() {
            Some(BackendAuth::Key(key)) => Some(Key::Fixed(key.clone())),
            Some(BackendAuth::KeyFile(file)) => Some(Key::File(keyfile::FileKey::load(file, at)?)),
            Some(BackendAuth::Passthrough(_)) | None => None,
        };
        if key.is_none() {
            rusty_log::warn!(
                route = %at,
                "no `backendAuth.key` on an `ai` route; the provider will almost certainly \
                 reject every request"
            );
        }

        let timeout = policies
            .timeout
            .as_ref()
            .and_then(|t| t.backend_request_timeout)
            .map(Duration::from)
            // LLM calls are slow by nature. No timeout would let a hung
            // provider hold a connection forever, and 30s would cut off a long
            // completion that was working fine.
            .unwrap_or(Duration::from_secs(300));

        // Only `type: tokens` here. Request limits are charged before dispatch,
        // where they apply to every backend kind; these need a token count that
        // only exists once the provider has answered.
        let tokens = RateLimiter::for_kind(&policies.local_rate_limit, RateLimitKind::Tokens, at)?
            .map(Arc::new);

        // OpenAI caches long prefixes by itself and takes no configuration for
        // it, so a breakpoint there would be a field nobody reads.
        let caching = Caching::new(
            policies
                .ai
                .as_ref()
                .and_then(|ai| ai.prompt_caching.as_ref())
                .filter(|_| provider.caches_explicitly()),
        );

        // What a moderation rule may borrow: an `openAI` route's own URL and
        // key. A route on anything else lends nothing, because its key is not
        // an OpenAI credential -- see `guard::moderation`.
        let moderation_endpoint = provider.moderation_endpoint();
        let borrowable =
            moderation_endpoint
                .as_deref()
                .map(|endpoint| guard::moderation::Borrowable {
                    endpoint,
                    key: match &key {
                        Some(Key::Fixed(key)) => guard::moderation::Lent::Key(key),
                        Some(Key::File(_)) => guard::moderation::Lent::KeyFile,
                        None => guard::moderation::Lent::Nothing,
                    },
                });

        let guard = Guard::new(
            policies.ai.as_ref().and_then(|ai| ai.prompt_guard.as_ref()),
            borrowable,
            provider.name(),
            &format!("{at}.ai.promptGuard"),
        )?;
        if guard.as_ref().is_some_and(Guard::guards_response) {
            rusty_log::info!(
                route = %at,
                "a `promptGuard` response rule buffers streamed answers on this route: a \
                 pattern can straddle a chunk boundary, and text already sent cannot be recalled"
            );
        }

        Ok(LlmBackend {
            provider,
            model,
            key,
            request_headers,
            endpoint,
            retry: policies.retry.as_ref().and_then(Retry::new),
            shape: Shape::new(policies.ai.as_ref()),
            caching,
            guard,
            tokens,
            timeout,
            client: client(timeout)?,
        })
    }

    /// The provider this backend routes to.
    pub fn provider(&self) -> &Provider {
        &self.provider
    }

    /// The URL this backend will POST to.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Send the translated request, retrying if the route asked for it.
    ///
    /// An `ai` request is replayable by construction: the body was already
    /// read and translated before anything could be sent, so `attempts`
    /// always means what it says.
    ///
    /// What is retried is the same on both paths, from the same policy: a
    /// listed status, or a connect failure. Not a timeout and not any other
    /// transport error — those may have reached the provider and been billed,
    /// with only the response lost, and replaying would pay for the tokens
    /// twice.
    ///
    /// Streaming is unaffected: the decision is made on the response head,
    /// which arrives before the first token, so a retried stream has not
    /// started coming back yet.
    ///
    /// `Err` carries the response to return when no attempt produced one.
    #[allow(
        clippy::result_large_err,
        reason = "the `Err` is the response `handle` returns verbatim -- \
                  `Response<LlmBody>` is this crate's response type everywhere \
                  else too, and boxing it here would buy an allocation on the \
                  failure path only to unbox it again at the single call site"
    )]
    async fn send(
        &self,
        url: &str,
        headers: HeaderMap,
        payload: Bytes,
    ) -> Result<Upstream, Response<LlmBody>> {
        let attempts = self.retry.as_ref().map_or(1, Retry::max_attempts);
        let mut last = None;

        for attempt in 0..attempts {
            if attempt > 0
                && let Some(retry) = &self.retry
                && let Some(wait) = retry.backoff(attempt)
            {
                rusty_tokio::time::sleep(wait).await;
            }

            let sending = match with_headers(self.client.post(url), &headers) {
                Ok(sending) => sending.body(payload.to_vec()),
                Err(err) => {
                    rusty_log::warn!(provider = self.provider.name(), %err, "provider request could not be built");
                    return Err(error(
                        StatusCode::BAD_GATEWAY,
                        "the model provider could not be reached",
                    ));
                }
            };

            let retryable_left = attempt + 1 < attempts;
            let deadline = rusty_tokio::time::Instant::now() + self.timeout;
            match sending.send_streaming().await {
                Ok(response) => {
                    let response = Upstream { response, deadline };
                    let status = response.status().as_u16();
                    let retry_this = retryable_left
                        && self
                            .retry
                            .as_ref()
                            .is_some_and(|retry| retry.retries_status(status));
                    if !retry_this {
                        return Ok(response);
                    }
                    rusty_log::debug!(
                        provider = self.provider.name(),
                        status,
                        attempt = attempt + 1,
                        "retrying a provider response"
                    );
                    last = Some(response);
                }
                Err(err) => {
                    rusty_log::warn!(
                        provider = self.provider.name(),
                        %err,
                        "provider request failed"
                    );
                    if !(retryable_left && err.is_connect()) {
                        return Err(error(
                            StatusCode::BAD_GATEWAY,
                            "the model provider could not be reached",
                        ));
                    }
                }
            }
        }

        // Every attempt was retryable and none broke the pattern. The last
        // response is the provider's own answer, and passing it through beats
        // inventing a gateway error that hides what the provider said.
        last.ok_or_else(|| {
            error(
                StatusCode::BAD_GATEWAY,
                "the model provider could not be reached",
            )
        })
    }

    /// Serve one OpenAI-compatible request.
    ///
    /// Generic over the body because the gateway may have buffered it already
    /// — `extAuthz.includeBody` reads it before dispatch — and a signature
    /// naming hyper's stream would force it back into one it cannot be.
    pub async fn handle<B>(&self, request: Request<B>) -> Response<LlmBody>
    where
        B: http_body::Body<Data = Bytes> + Send + 'static,
        B::Error: std::error::Error + Send + Sync + 'static,
    {
        // Snapshotted before the body is taken, because that is the only
        // moment the caller's headers and the claims `jwtAuth` verified both
        // still exist. A `promptGuard` webhook's header expressions read them.
        let context = self.guard_context(&request);
        // The only client header that can reach the provider, and only on a
        // route that sets it itself: see [`merge_anthropic_beta`].
        let client_beta = anthropic_beta(request.headers());

        let collected =
            match http_body_util::Limited::new(request.into_body(), MAX_REQUEST_BYTES as usize)
                .collect()
                .await
            {
                Ok(body) => body.to_bytes(),
                Err(_) => {
                    return error(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "the request body is too large to translate",
                    );
                }
            };

        let mut body: Value = match serde_json::from_slice(&collected) {
            Ok(body) => body,
            Err(err) => {
                return error(
                    StatusCode::BAD_REQUEST,
                    &format!("the request body is not valid JSON: {err}"),
                );
            }
        };

        // `llmRequest.*` is the request as the caller wrote it, which only
        // exists once the body is parsed -- so the context is completed here
        // rather than built complete. Cloning costs an allocation, and only a
        // route with a webhook rule pays it.
        let context = match self.guard.as_ref().is_some_and(Guard::needs_context) {
            true => context.with_llm_request(body.clone()),
            false => context,
        };

        // Before shaping, so a rule scans what the *caller* sent rather than
        // what the operator's own `prompts` added. An operator refusing their
        // own system prompt would be a strange thing to arrange.
        if let Some(guard) = &self.guard {
            match guard.check_request(&mut body, &context).await {
                Decision::Rejected(rejection) => {
                    rusty_log::info!(
                        provider = self.provider.name(),
                        status = rejection.status,
                        "refusing a request: a `promptGuard` rule matched"
                    );
                    return refuse(&rejection);
                }
                Decision::Masked => rusty_log::debug!("masked the prompt"),
                Decision::Allowed => {}
            }
        }

        // The route's `ai` policy first: it resolves the name the caller used
        // and fills in what they left out, so everything below sees a request
        // as the operator meant it to arrive.
        if let Some(shape) = &self.shape {
            shape.apply(&mut body);
        }

        // Then the backend's own model, which wins over all of it: it is
        // backend configuration rather than route policy, which makes it the
        // most specific statement about where this traffic goes.
        if let Some(model) = &self.model {
            translate::set_model(&mut body, model);
        }
        let model = translate::requested_model(&body)
            .unwrap_or_default()
            .to_string();
        let streaming = translate::is_streaming(&body);

        let upstream_body = match self.provider.translate_request(&body) {
            Ok(mut body) => {
                if let Some(caching) = &self.caching {
                    caching.apply(&mut body);
                }
                body
            }
            Err(err) => {
                return error(
                    StatusCode::BAD_REQUEST,
                    &format!("the request could not be translated: {err}"),
                );
            }
        };

        // Only Gemini's URL depends on the request, and only after the model
        // has been resolved: the caller's name, the route's aliases and the
        // backend's own override have all had their say by here. Checked
        // rather than interpolated, because it is a client-controlled string
        // going into a URL this gateway signs with its own key.
        let url = match self.provider.needs_model_in_path() {
            false => self.endpoint.clone(),
            true => match translate::gemini::model_path(&model) {
                Ok(path) => self.provider.request_url(&self.endpoint, &path, streaming),
                Err(err) => return error(StatusCode::BAD_REQUEST, &err.to_string()),
            },
        };

        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        let key = self.key.as_ref().map(Key::current);
        for (name, value) in self.provider.auth_headers(key.as_deref()) {
            if let (Ok(name), Ok(value)) = (
                HeaderName::try_from(name),
                HeaderValue::try_from(value.as_str()),
            ) {
                headers.insert(name, value);
            }
        }
        // After the provider's own headers, matching the `host` proxy: a route
        // that names a header means it, even one the provider set. Removing
        // `authorization` here is how you stop a key reaching the provider,
        // which is worth being able to say.
        if let Some(modifier) = &self.request_headers {
            modifier.apply(&mut headers);
        }
        merge_anthropic_beta(&mut headers, client_beta.as_deref());

        // Checked here rather than before dispatch, because what it counts is
        // a number only this backend ever sees. Nothing is charged yet: the
        // cost of a call is not knowable until the provider reports it.
        if let Some(limiter) = &self.tokens
            && let Err(wait) = limiter.admit()
        {
            rusty_log::info!(
                provider = self.provider.name(),
                retry_after_s = wait.seconds(),
                "refusing a request: the token budget is spent"
            );
            return limited(wait);
        }

        // Serialized once rather than per attempt: the body does not change
        // between them, and a retry should cost a request, not a re-encode.
        let payload = match serde_json::to_vec(&upstream_body) {
            Ok(payload) => Bytes::from(payload),
            Err(err) => {
                return error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("the translated request could not be serialized: {err}"),
                );
            }
        };

        let response = match self.send(&url, headers, payload).await {
            Ok(response) => response,
            Err(unreachable) => return unreachable,
        };

        let status =
            StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);

        // An error from the provider is passed through as-is rather than
        // reshaped: the message is the useful part, and a gateway that
        // rewrites "invalid api key" into "bad gateway" costs an afternoon.
        if !status.is_success() {
            let body = match read_capped(response, MAX_RESPONSE_BYTES).await {
                Ok(body) => body,
                Err(err) => {
                    rusty_log::warn!(%err, "reading the provider's error response failed");
                    return error(
                        StatusCode::BAD_GATEWAY,
                        "the provider response was too large or truncated",
                    );
                }
            };
            rusty_log::warn!(
                provider = self.provider.name(),
                %status,
                "provider returned an error"
            );
            return raw(status, body);
        }

        // A response rule buffers a streamed answer. See `guard` for why a
        // sliding window would be a silent leak rather than a smaller cost.
        let guards_response = self.guard.as_ref().is_some_and(Guard::guards_response);
        match (streaming, guards_response) {
            (true, false) => self.stream(response, status, &model),
            (true, true) => {
                self.guarded_stream(response, status, &model, &context)
                    .await
            }
            (false, _) => self.buffered(response, status, &model, &context).await,
        }
    }

    async fn buffered(
        &self,
        response: Upstream,
        status: StatusCode,
        model: &str,
        context: &GuardContext,
    ) -> Response<LlmBody> {
        let bytes = match read_capped(response, MAX_RESPONSE_BYTES).await {
            Ok(bytes) => bytes,
            Err(err) => {
                rusty_log::warn!(%err, "reading the provider response failed");
                return error(
                    StatusCode::BAD_GATEWAY,
                    "the provider response was too large or truncated",
                );
            }
        };

        let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let translated = self.provider.translate_response(&parsed, now());

        if let Some(usage) = self.provider.usage(&parsed) {
            settle(&self.tokens, self.provider.name(), model, usage, false);
        }

        let mut body = match translated {
            Some(value) => value,
            // OpenAI-compatible: hand back exactly what arrived rather than
            // re-serializing a parse of it, so nothing is lost in the round
            // trip.
            None if !self.guards_response() => return raw(status, bytes),
            None => parsed,
        };

        // Rewriting means re-serializing, so a guarded route gives up the
        // byte-for-byte passthrough. That is the cost of asking for the answer
        // to be inspected, and it only applies where a rule was configured.
        if let Some(guard) = &self.guard {
            let mut text = answer_text(&body).unwrap_or_default();
            match guard.check_text(&mut text, context).await {
                Decision::Rejected(rejection) => {
                    rusty_log::info!(
                        provider = self.provider.name(),
                        status = rejection.status,
                        "refusing an answer: a `promptGuard` rule matched"
                    );
                    return refuse(&rejection);
                }
                Decision::Masked => set_answer_text(&mut body, text),
                Decision::Allowed => {}
            }
        }

        raw(status, Bytes::from(body.to_string()))
    }

    /// Whether a response rule exists on this route.
    fn guards_response(&self) -> bool {
        self.guard.as_ref().is_some_and(Guard::guards_response)
    }

    /// Serve a streamed answer that has to be inspected before it goes out.
    ///
    /// The whole thing is collected, translated into the chunks a client would
    /// have seen, checked, and then sent. The text is emitted as **one**
    /// content chunk, because after masking it is no longer the text the
    /// provider chunked and pretending otherwise would mean inventing
    /// boundaries.
    ///
    /// A refusal here is an ordinary JSON error rather than an event stream:
    /// nothing has been sent yet, so the client can still be told plainly.
    async fn guarded_stream(
        &self,
        response: Upstream,
        status: StatusCode,
        model: &str,
        context: &GuardContext,
    ) -> Response<LlmBody> {
        let bytes = match read_capped(response, MAX_RESPONSE_BYTES).await {
            Ok(bytes) => bytes,
            Err(err) => {
                rusty_log::warn!(%err, "reading the provider response failed");
                return error(
                    StatusCode::BAD_GATEWAY,
                    "the provider response was too large or truncated",
                );
            }
        };

        let mut parser = EventParser::default();
        let mut translator = self.provider.stream_translator(now());
        let mut chunks: Vec<Value> = Vec::new();
        let mut usage = Usage::default();

        let events = match parser.push(&bytes) {
            Ok(events) => events,
            Err(err) => {
                rusty_log::warn!(%err, "reading the provider response failed");
                return error(
                    StatusCode::BAD_GATEWAY,
                    "the provider response was too large or truncated",
                );
            }
        };
        for (event, data) in events {
            match &mut translator {
                Some(translator) => chunks.extend(translator.event(&event, &data)),
                None => {
                    // `data: [DONE]` is not JSON and parses to null. It is the
                    // sentinel rather than a chunk, and re-emitting it here
                    // would hand a client `data: null` before the real one.
                    if !data.is_object() {
                        continue;
                    }
                    if let Some(seen) = translate::openai_usage(&data) {
                        usage = seen;
                    }
                    chunks.push(data);
                }
            }
        }
        if let Some(translator) = &translator {
            usage = translator.usage();
        }

        let mut text: String = chunks.iter().filter_map(chunk_text).collect();
        if let Some(guard) = &self.guard {
            match guard.check_text(&mut text, context).await {
                Decision::Rejected(rejection) => {
                    rusty_log::info!(
                        provider = self.provider.name(),
                        status = rejection.status,
                        "refusing a streamed answer: a `promptGuard` rule matched"
                    );
                    return refuse(&rejection);
                }
                Decision::Masked | Decision::Allowed => {}
            }
        }

        if usage.total() > 0 {
            settle(&self.tokens, self.provider.name(), model, usage, true);
        }

        let mut body = String::new();
        let mut text = Some(text);
        for mut chunk in chunks {
            if chunk_text(&chunk).is_some() {
                match text.take() {
                    // The first content chunk carries all of it.
                    Some(whole) => set_chunk_text(&mut chunk, whole),
                    // The rest carried text that is now in that one.
                    None => continue,
                }
            }
            body.push_str(&stream::frame(&chunk));
        }
        body.push_str(stream::DONE);

        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(full(Bytes::from(body)))
            .unwrap_or_else(|_| error(StatusCode::INTERNAL_SERVER_ERROR, ""))
    }

    fn stream(&self, mut response: Upstream, status: StatusCode, model: &str) -> Response<LlmBody> {
        let provider = self.provider.name();
        let model = model.to_string();
        // The stream outlives this call, and the usage it will report is what
        // the bucket has to be charged, so the limiter goes in with it.
        let tokens = self.tokens.clone();

        let mut parser = EventParser::default();
        let mut translator = self.provider.stream_translator(now());
        let mut reported = false;

        let stream = rusty_stream::stream! {
            loop {
                let chunk = match response.chunk().await {
                    Ok(Some(chunk)) => chunk,
                    Ok(None) => break,
                    Err(err) => {
                        rusty_log::warn!(provider, %err, "provider stream failed");
                        break;
                    }
                };

                let Some(translator) = &mut translator else {
                    // OpenAI-compatible: the frames are already what the
                    // client expects, so they go straight through and usage is
                    // read from the trailing chunk if the provider sends one.
                    let events = match parser.push(&chunk) {
                        Ok(events) => events,
                        Err(err) => {
                            rusty_log::warn!(provider, %err, "provider stream buffer overflowed");
                            break;
                        }
                    };
                    for (_, data) in events {
                        if let Some(usage) = translate::openai_usage(&data)
                            && !reported
                        {
                            reported = true;
                            settle(&tokens, provider, &model, usage, true);
                        }
                    }
                    yield Ok(Frame::data(chunk));
                    continue;
                };

                let events = match parser.push(&chunk) {
                    Ok(events) => events,
                    Err(err) => {
                        rusty_log::warn!(provider, %err, "provider stream buffer overflowed");
                        break;
                    }
                };
                for (event, data) in events {
                    for chunk in translator.event(&event, &data) {
                        yield Ok(Frame::data(Bytes::from(stream::frame(&chunk))));
                    }
                }
            }

            if let Some(translator) = &translator {
                // The sentinel is not a chunk, so the translator does not emit
                // it; without it an OpenAI client waits for a stream that has
                // already ended.
                yield Ok(Frame::data(Bytes::from_static(stream::DONE.as_bytes())));
                let usage = translator.usage();
                if usage.total() > 0 {
                    settle(&tokens, provider, &model, usage, true);
                }
            }
        };

        let body = BodyExt::boxed(StreamBody::new(rusty_stream::Compat::new(stream)));
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(body)
            .unwrap_or_else(|_| error(StatusCode::INTERNAL_SERVER_ERROR, ""))
    }
}

/// An `ai` backend's provider credential.
enum Key {
    /// `backendAuth.key`, fixed for the gateway's life.
    Fixed(String),
    /// `backendAuth.keyFile`, read again whenever its file changes.
    File(keyfile::FileKey),
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Key::Fixed(_) => f.write_str("Fixed([redacted])"),
            Key::File(file) => f.debug_tuple("File").field(file).finish(),
        }
    }
}

impl Key {
    /// The key to send now.
    fn current(&self) -> String {
        match self {
            Key::Fixed(key) => key.clone(),
            Key::File(file) => file.current(),
        }
    }
}

/// The `anthropic-beta` header Anthropic's API reads its feature opt-ins from.
const ANTHROPIC_BETA: &str = "anthropic-beta";

/// The caller's `anthropic-beta` values, joined as one comma list.
fn anthropic_beta(headers: &HeaderMap) -> Option<String> {
    let values: Vec<&str> = headers
        .get_all(ANTHROPIC_BETA)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    (!values.is_empty()).then(|| values.join(","))
}

/// Adds the caller's `anthropic-beta` features to the ones the route sets.
///
/// An `ai` request is built here, not forwarded, so no caller header reaches
/// the provider. A route that sets `anthropic-beta` (an Anthropic login
/// needs `oauth-2025-04-20`) would otherwise replace the Claude CLI's own
/// features, and the API then refuses the fields that need them. So when,
/// and only when, the route sets the header, the caller's comma-separated
/// features are appended after the route's, each once. The route's are
/// always kept, every value of them when `set` and `add` both name the
/// header. No other caller header passes, and a route that doesn't set
/// `anthropic-beta` sends none of the caller's. A route value that isn't
/// text leaves the header as the route made it.
fn merge_anthropic_beta(headers: &mut HeaderMap, client: Option<&str>) {
    let Some(client) = client else {
        return;
    };
    let route: Option<Vec<&str>> = headers
        .get_all(ANTHROPIC_BETA)
        .iter()
        .map(|value| value.to_str().ok())
        .collect();
    let Some(route) = route.filter(|values| !values.is_empty()) else {
        return;
    };
    let mut features: Vec<&str> = Vec::new();
    let route_features = route.iter().flat_map(|value| value.split(','));
    for feature in route_features.chain(client.split(',')) {
        let feature = feature.trim();
        if !feature.is_empty() && !features.contains(&feature) {
            features.push(feature);
        }
    }
    let merged = features.join(",");
    if let Ok(value) = HeaderValue::try_from(merged) {
        headers.insert(ANTHROPIC_BETA, value);
    }
}

/// The URL an `ai` route dials, with `urlRewrite` applied.
///
/// `urlRewrite` names parts of the one address the gateway dials. On an `ai`
/// route that address is the provider's endpoint, and it is *built* rather
/// than forwarded — so the policy used to parse and do nothing here, the same
/// way `requestHeaderModifier` did.
///
/// # `authority` replaces the host, `hostOverride` sets the base
///
/// The two compose rather than competing, because they are not the same
/// operation: `hostOverride` is a base URL and carries the scheme, while
/// `authority` replaces only the host and port. Setting both means "this route
/// talks to a self-hosted compatible endpoint, and its egress goes through
/// that address" — which is the `host` proxy's arrangement of a backend
/// address plus a rewrite, in the shape an `ai` backend has.
///
/// That is deliberately not the rule `mcp` follows for `via` versus
/// `urlRewrite.authority`, where one wins. Those two *are* the same operation
/// spelled twice, so one had to.
///
/// # `path` acts on the provider's path, not the client's
///
/// A client's request path never reaches the provider — the endpoint's path is
/// the provider's API, `/v1/chat/completions` or `/v1/messages`. So `full`
/// replaces that, which is how an Azure-style or gateway-mounted deployment is
/// reached, and `prefix` transforms it against the route's own matched prefix,
/// exactly as an `mcp` target's configured path is transformed.
///
/// On a Gemini route the endpoint is only the base, `/v1beta`, since the model
/// and method are appended per request. A rewrite therefore acts on that base
/// and the request's own suffix still follows it, which is what makes pointing
/// a Gemini route at a proxy work.
fn resolve_endpoint(
    provider: &Provider,
    policies: &Policies,
    matched_prefix: Option<&str>,
    at: &str,
) -> Result<String, LlmError> {
    let endpoint = provider.endpoint();
    let Some(rewrite) = policies.url_rewrite.as_ref() else {
        return Ok(endpoint);
    };
    let rewrite = Rewrite::new(rewrite, &format!("{at}.urlRewrite"))?;

    let unrewritable = || LlmError::Endpoint {
        at: at.to_string(),
        endpoint: endpoint.clone(),
    };
    // A rewrite that cannot be applied is a startup failure rather than a
    // silent no-op: the config says the gateway should be dialling somewhere
    // else, and serving traffic to the original address instead is the
    // outcome nobody asked for.
    let uri = Uri::try_from(endpoint.as_str()).map_err(|_| unrewritable())?;
    let scheme = uri.scheme().ok_or_else(unrewritable)?.clone();
    let authority = match rewrite.authority() {
        Some(authority) => authority.clone(),
        None => uri.authority().ok_or_else(unrewritable)?.clone(),
    };

    // A replacement may carry its own query, which is how Azure's mandatory
    // `?api-version=` is set. The provider endpoints have none of their own,
    // so there is nothing to merge with.
    let path_and_query = match rewrite.path(uri.path(), matched_prefix) {
        Some(path) => path,
        None => uri
            .path_and_query()
            .map(|pq| pq.as_str().to_string())
            .unwrap_or_else(|| "/".into()),
    };

    Uri::builder()
        .scheme(scheme)
        .authority(authority)
        .path_and_query(path_and_query)
        .build()
        .map(|uri| uri.to_string())
        .map_err(|_| unrewritable())
}

/// Record what a call cost, and charge it to the route's token budget.
///
/// One place for both, because they read the same number and a path that
/// logged usage without charging it would be a limit that quietly does not
/// apply to streamed responses — which is most of the traffic worth limiting.
fn settle(
    limiter: &Option<Arc<RateLimiter>>,
    provider: &str,
    model: &str,
    usage: Usage,
    streamed: bool,
) {
    record_usage(provider, model, usage, streamed);
    if let Some(limiter) = limiter {
        limiter.charge(usage.total());
    }
}

impl LlmBackend {
    /// What a `promptGuard` webhook's header expressions may read.
    ///
    /// Only built when a route has a webhook rule: snapshotting headers costs
    /// an allocation per request, and most routes have nothing to read them.
    fn guard_context<B>(&self, request: &Request<B>) -> GuardContext {
        if !self.guard.as_ref().is_some_and(Guard::needs_context) {
            return GuardContext::default();
        }
        let headers = request
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                Some((name.as_str().to_string(), value.to_str().ok()?.to_string()))
            })
            .collect();
        // The claims `jwtAuth` verified, which the gateway put here. A caller
        // cannot forge them by sending a header.
        let claims = request
            .extensions()
            .get::<TokenClaims>()
            .map(|c| c.0.clone());
        GuardContext::new(headers, claims)
    }
}

/// The claims a verified token carried, as the gateway stores them.
///
/// Declared here rather than depended on, so this crate does not take the MCP
/// crate for one type it only reads.
#[derive(Debug, Clone)]
pub struct TokenClaims(pub Value);

/// The assistant's own text in an OpenAI-shaped response.
fn answer_text(body: &Value) -> Option<String> {
    body.get("choices")?
        .get(0)?
        .get("message")?
        .get("content")?
        .as_str()
        .map(str::to_string)
}

/// Put rewritten text back where [`answer_text`] found it.
fn set_answer_text(body: &mut Value, text: String) {
    if let Some(content) = body
        .get_mut("choices")
        .and_then(|choices| choices.get_mut(0))
        .and_then(|choice| choice.get_mut("message"))
        .and_then(|message| message.get_mut("content"))
    {
        *content = Value::String(text);
    }
}

/// The text a streamed chunk carries, if it carries any.
fn chunk_text(chunk: &Value) -> Option<&str> {
    chunk
        .get("choices")?
        .get(0)?
        .get("delta")?
        .get("content")?
        .as_str()
}

/// Put rewritten text back where [`chunk_text`] found it.
fn set_chunk_text(chunk: &mut Value, text: String) {
    if let Some(content) = chunk
        .get_mut("choices")
        .and_then(|choices| choices.get_mut(0))
        .and_then(|choice| choice.get_mut("delta"))
        .and_then(|delta| delta.get_mut("content"))
    {
        *content = Value::String(text);
    }
}

/// Answer with what a `promptGuard` rule said to answer with.
///
/// A rule with no body of its own gets this crate's OpenAI error envelope, so
/// a client's existing error handling still works rather than seeing an empty
/// response it has to guess about.
fn refuse(rejection: &guard::Rejection) -> Response<LlmBody> {
    let status = StatusCode::from_u16(rejection.status).unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
    let mut response = match &rejection.body {
        Some(body) => raw(status, Bytes::from(body.clone())),
        None => error(status, "this request was refused by a content rule"),
    };
    if let Some(modifier) = &rejection.headers
        && let Ok(headers) = Headers::new(modifier, "promptGuard.rejection.headers")
    {
        headers.apply(response.headers_mut());
    }
    response
}

/// Refuse a request whose route has spent its token budget.
fn limited(wait: RetryAfter) -> Response<LlmBody> {
    let mut response = error(
        StatusCode::TOO_MANY_REQUESTS,
        "this route's token budget is spent",
    );
    if let Ok(value) = HeaderValue::try_from(wait.seconds().to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

/// Report token usage.
///
/// A structured log line rather than a metric: token counts are per-request
/// and a request's model is unbounded cardinality for a metric label, so this
/// is the shape a log pipeline can aggregate without a metrics backend being
/// taken down by a client inventing model names.
fn record_usage(provider: &str, model: &str, usage: Usage, streamed: bool) {
    rusty_log::info!(
        provider,
        model,
        streamed,
        prompt_tokens = usage.prompt,
        completion_tokens = usage.completion,
        total_tokens = usage.total(),
        "llm request completed"
    );
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn raw(status: StatusCode, body: Bytes) -> Response<LlmBody> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(full(body))
        .unwrap_or_else(|_| {
            let mut fallback = Response::new(full(Bytes::new()));
            *fallback.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
            fallback
        })
}

fn error(status: StatusCode, message: &str) -> Response<LlmBody> {
    // OpenAI's error envelope, so a client's existing error handling works.
    let body = serde_json::json!({
        "error": {"message": message, "type": "gateway_error"}
    });
    let mut response = Response::new(full(Bytes::from(body.to_string())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

fn full(bytes: Bytes) -> LlmBody {
    // `BodyExt::boxed` and `Either`'s inherent one both apply here, so name
    // the trait method explicitly.
    BodyExt::boxed(http_body_util::Full::new(bytes).map_err(|never| match never {}))
}

/// A client for the calls this crate makes, bounded by `timeout`.
///
/// No cookie store: a provider's cookies are no business of the next
/// caller's request. The environment's proxy (`HTTPS_PROXY` and kin, as
/// reqwest read them) applies, and one it cannot use is an error rather
/// than a direct connection.
pub(crate) fn client(timeout: Duration) -> rusty_request::Result<rusty_request::Client> {
    Ok(rusty_request::Client::builder()
        .timeout(timeout)
        .no_cookie_store()
        .proxy_from_env()?
        .build())
}

/// A `POST` of `body` as JSON.
pub(crate) fn post_json(
    client: &rusty_request::Client,
    url: &str,
    body: &Value,
) -> rusty_request::Result<rusty_request::RequestBuilder> {
    Ok(client
        .post(url)?
        .header("content-type", "application/json")?
        .body(body.to_string()))
}

/// `request` carrying `headers`: the first value of each field replaces any
/// default the client would add, and later values of a repeated one follow
/// it. A value that is not text cannot be sent and is left out.
fn with_headers(
    request: rusty_request::Result<rusty_request::RequestBuilder>,
    headers: &HeaderMap,
) -> rusty_request::Result<rusty_request::RequestBuilder> {
    let mut request = request?;
    for name in headers.keys() {
        let mut replaced = false;
        for value in headers.get_all(name) {
            let Ok(value) = value.to_str() else {
                rusty_log::debug!(header = %name, "not sending a header that is not text");
                continue;
            };
            request = match replaced {
                true => request.header_append(name.as_str(), value)?,
                false => request.header(name.as_str(), value)?,
            };
            replaced = true;
        }
    }
    Ok(request)
}

/// A provider response whose body is still to be read.
///
/// The deadline is the attempt's: `rusty_request` bounds only the wait for
/// a streamed response's head, so the rest of the route's timeout is kept
/// here and applies to every chunk after it.
struct Upstream {
    response: rusty_request::StreamingResponse,
    deadline: rusty_tokio::time::Instant,
}

impl Upstream {
    fn status(&self) -> rusty_request::StatusCode {
        self.response.status()
    }

    /// The next chunk of the body, `None` at its end.
    async fn chunk(&mut self) -> Result<Option<Bytes>, ResponseReadError> {
        // `timeout_at` polls the read first, so a passed deadline alone
        // would not stop a provider whose bytes keep arriving.
        if rusty_tokio::time::Instant::now() >= self.deadline {
            return Err(ResponseReadError::TimedOut);
        }
        match rusty_tokio::time::timeout_at(self.deadline, self.response.chunk()).await {
            Ok(chunk) => Ok(chunk?.map(Bytes::from)),
            Err(_) => Err(ResponseReadError::TimedOut),
        }
    }
}

/// Failure to read a provider response within [`MAX_RESPONSE_BYTES`].
#[derive(Debug, thiserror::Error)]
enum ResponseReadError {
    /// The response exceeded the cap before it finished arriving.
    #[error("the provider response exceeded {0} bytes")]
    TooLarge(u64),
    /// The connection failed while a response already in flight was read.
    #[error(transparent)]
    Transport(#[from] rusty_request::Error),
    /// The route's timeout passed before the body finished arriving.
    #[error("the provider response did not finish within the route's timeout")]
    TimedOut,
}

/// Read a provider response's body, refusing to buffer past `cap` bytes.
///
/// The body is read chunk by chunk and abandoned the moment the running
/// total would exceed `cap`, rather than collected whole and checked after
/// the fact -- the same bound the `http_body_util::Limited` wrap puts around
/// an inbound request.
async fn read_capped(mut response: Upstream, cap: u64) -> Result<Bytes, ResponseReadError> {
    let mut buf = BytesMut::new();
    while let Some(chunk) = response.chunk().await? {
        if buf.len() as u64 + chunk.len() as u64 > cap {
            return Err(ResponseReadError::TooLarge(cap));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf.freeze())
}

#[cfg(test)]
mod tests {
    mod anthropic_beta_merge {
        use super::super::{ANTHROPIC_BETA, merge_anthropic_beta};
        use http::{HeaderMap, HeaderValue};

        fn route(value: Option<&'static str>) -> HeaderMap {
            let mut headers = HeaderMap::new();
            if let Some(value) = value {
                headers.insert(ANTHROPIC_BETA, HeaderValue::from_static(value));
            }
            headers
        }

        fn beta(headers: &HeaderMap) -> Option<&str> {
            headers.get(ANTHROPIC_BETA).and_then(|v| v.to_str().ok())
        }

        #[test]
        fn the_callers_features_follow_the_routes_once_each() {
            let mut headers = route(Some("oauth-2025-04-20"));
            merge_anthropic_beta(&mut headers, Some(" a-1 ,oauth-2025-04-20,,b-2,a-1"));
            assert_eq!(beta(&headers), Some("oauth-2025-04-20,a-1,b-2"));
        }

        #[test]
        fn a_route_without_the_header_gets_none_of_the_callers() {
            let mut headers = route(None);
            merge_anthropic_beta(&mut headers, Some("a-1"));
            assert_eq!(beta(&headers), None);
        }

        #[test]
        fn every_route_value_is_kept_when_set_and_add_both_name_it() {
            let mut headers = route(Some("oauth-2025-04-20"));
            headers.append(ANTHROPIC_BETA, HeaderValue::from_static("route-added-1"));
            merge_anthropic_beta(&mut headers, Some("a-1,route-added-1"));
            assert_eq!(beta(&headers), Some("oauth-2025-04-20,route-added-1,a-1"));
            assert_eq!(headers.get_all(ANTHROPIC_BETA).iter().count(), 1);
        }

        #[test]
        fn a_route_value_that_is_not_text_is_left_alone() {
            let mut headers = route(Some("oauth-2025-04-20"));
            let raw = HeaderValue::from_bytes(b"caf\xe9").expect("an opaque value");
            headers.append(ANTHROPIC_BETA, raw);
            merge_anthropic_beta(&mut headers, Some("a-1"));
            assert_eq!(headers.get_all(ANTHROPIC_BETA).iter().count(), 2);
        }

        #[test]
        fn no_caller_header_leaves_the_route_value_alone() {
            let mut headers = route(Some("oauth-2025-04-20"));
            merge_anthropic_beta(&mut headers, None);
            assert_eq!(beta(&headers), Some("oauth-2025-04-20"));
        }
    }

    /// The proxy environment is process-wide, so the check runs in a child
    /// of this test binary, with the variables set only there: a usable
    /// `HTTP_PROXY` beside an `HTTPS_PROXY` this gateway cannot use.
    #[test]
    fn a_proxy_setting_that_cannot_be_used_fails_the_client_closed() {
        const CHILD: &str = "AGENTGATEWAY_PROXY_ENV_CHILD";
        const NAME: &str = "tests::a_proxy_setting_that_cannot_be_used_fails_the_client_closed";
        if std::env::var_os(CHILD).is_some() {
            let Err(err) = client(Duration::from_secs(1)) else {
                panic!("an unusable proxy must not leave a direct client");
            };
            assert!(!err.to_string().contains("s3cr3t"), "leaked: {err}");
            return;
        }
        let mut child =
            std::process::Command::new(std::env::current_exe().expect("the test binary"));
        child.args(["--exact", NAME]).env(CHILD, "1");
        for name in [
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
            "NO_PROXY",
            "no_proxy",
            "REQUEST_METHOD",
        ] {
            child.env_remove(name);
        }
        child
            .env("HTTP_PROXY", "http://plain.example:3128")
            .env("HTTPS_PROXY", "https://user:s3cr3t@tls.example");
        let output = child.output().expect("the child test runs");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}"
        );
    }
    use agentgateway_config::{AiProvider, AiProviderParams, PathRewrite, UrlRewrite};

    use super::*;

    fn provider(kind: &str, host: Option<&str>) -> Provider {
        let params = AiProviderParams {
            model: None,
            host_override: host.map(str::to_string),
        };
        let provider = match kind {
            "openai" => AiProvider::OpenAi(params),
            _ => AiProvider::Anthropic(params),
        };
        Provider::new(&provider, "route[0]").expect("should resolve")
    }

    fn policies(authority: Option<&str>, path: Option<PathRewrite>) -> Policies {
        Policies {
            url_rewrite: Some(UrlRewrite {
                authority: authority.map(str::to_string),
                path,
            }),
            ..Default::default()
        }
    }

    fn endpoint(
        provider: &Provider,
        policies: &Policies,
        matched_prefix: Option<&str>,
    ) -> Result<String, LlmError> {
        resolve_endpoint(provider, policies, matched_prefix, "route[0]")
    }

    #[test]
    fn no_rewrite_leaves_the_provider_endpoint_alone() {
        let provider = provider("openai", None);
        assert_eq!(
            endpoint(&provider, &Policies::default(), None).expect("should resolve"),
            "https://api.openai.com/v1/chat/completions"
        );
    }

    #[test]
    fn an_authority_replaces_the_host_and_keeps_the_scheme_and_path() {
        // The scheme stays because `authority` names a host and port and
        // nothing else; `hostOverride` is where a scheme is chosen.
        let provider = provider("openai", None);
        assert_eq!(
            endpoint(&provider, &policies(Some("llm.internal:8443"), None), None)
                .expect("should resolve"),
            "https://llm.internal:8443/v1/chat/completions"
        );
    }

    #[test]
    fn an_authority_composes_with_a_host_override_rather_than_losing_to_it() {
        // They are not the same operation: `hostOverride` is a base URL and
        // carries the scheme, `authority` replaces only host and port. A route
        // reaching a self-hosted endpoint over http through an egress address
        // needs both to mean something.
        let provider = provider("openai", Some("http://vllm.internal:8000"));
        assert_eq!(
            endpoint(&provider, &policies(Some("egress:15001"), None), None)
                .expect("should resolve"),
            "http://egress:15001/v1/chat/completions"
        );
    }

    #[test]
    fn a_full_path_rewrite_replaces_the_providers_api_path() {
        // The shape an Azure-style or gateway-mounted deployment needs.
        let provider = provider("openai", Some("https://acme.openai.azure.com"));
        let rewrite = policies(
            None,
            Some(PathRewrite::Full(
                "/openai/deployments/gpt4o/chat/completions".into(),
            )),
        );
        assert_eq!(
            endpoint(&provider, &rewrite, None).expect("should resolve"),
            "https://acme.openai.azure.com/openai/deployments/gpt4o/chat/completions"
        );
    }

    #[test]
    fn a_prefix_rewrite_transforms_the_providers_path_against_the_matched_prefix() {
        // `/v1/chat/completions` with `/v1` matched and replaced by `/openai/v1`.
        let provider = provider("openai", Some("http://compat.internal:8080"));
        let rewrite = policies(None, Some(PathRewrite::Prefix("/openai/v1".into())));
        assert_eq!(
            endpoint(&provider, &rewrite, Some("/v1")).expect("should resolve"),
            "http://compat.internal:8080/openai/v1/chat/completions"
        );
    }

    #[test]
    fn a_prefix_rewrite_with_no_prefix_to_anchor_on_leaves_the_path_alone() {
        // A route matching on zero or several prefixes cannot say which one a
        // request replaced. Leaving the path beats anchoring on a guess.
        let provider = provider("openai", None);
        let rewrite = policies(None, Some(PathRewrite::Prefix("/openai".into())));
        assert_eq!(
            endpoint(&provider, &rewrite, None).expect("should resolve"),
            "https://api.openai.com/v1/chat/completions"
        );
    }

    #[test]
    fn anthropics_own_path_is_what_gets_rewritten() {
        // Not OpenAI's: the path being rewritten is the provider's API, and
        // the two providers do not share one.
        let provider = provider("anthropic", None);
        let rewrite = policies(None, Some(PathRewrite::Prefix("/proxy/v1".into())));
        assert_eq!(
            endpoint(&provider, &rewrite, Some("/v1")).expect("should resolve"),
            "https://api.anthropic.com/proxy/v1/messages"
        );
    }

    #[test]
    fn a_full_rewrite_may_carry_a_query() {
        // Azure rejects a request without `api-version`, and the endpoint has
        // nowhere else to put one.
        let provider = provider("openai", Some("https://acme.openai.azure.com"));
        let rewrite = policies(
            None,
            Some(PathRewrite::Full(
                "/openai/deployments/gpt4o/chat/completions?api-version=2024-02-01".into(),
            )),
        );
        assert_eq!(
            endpoint(&provider, &rewrite, None).expect("should resolve"),
            "https://acme.openai.azure.com/openai/deployments/gpt4o/chat/completions\
             ?api-version=2024-02-01"
        );
    }

    #[test]
    fn an_authority_and_a_path_rewrite_both_apply_together() {
        let provider = provider("openai", None);
        let rewrite = policies(
            Some("egress:15001"),
            Some(PathRewrite::Full("/upstream/chat".into())),
        );
        assert_eq!(
            endpoint(&provider, &rewrite, None).expect("should resolve"),
            "https://egress:15001/upstream/chat"
        );
    }

    #[test]
    fn a_rewrite_on_an_endpoint_that_is_not_a_url_fails_at_startup() {
        // Serving traffic to the original address, when the config says to
        // dial somewhere else, is the outcome nobody asked for.
        let provider = provider("openai", Some("not a url"));
        let err = endpoint(&provider, &policies(Some("other:443"), None), None)
            .expect_err("should not resolve");
        assert!(err.to_string().contains("hostOverride"), "got: {err}");
    }

    #[test]
    fn an_authority_carrying_a_credential_fails_at_startup() {
        let provider = provider("openai", None);
        let err = endpoint(&provider, &policies(Some("user:secret@host"), None), None)
            .expect_err("should not resolve");
        assert!(err.to_string().contains("backendAuth"), "got: {err}");
    }

    #[rusty_tokio::test]
    async fn a_provider_that_stalls_mid_body_is_cut_off_at_the_deadline() {
        // The head and a first chunk arrive, then nothing: what reqwest's
        // whole-request timeout used to end, and the deadline now does.
        let listener = rusty_tokio::io::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        rusty_tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n")
                .await;
            rusty_tokio::time::sleep(Duration::from_secs(30)).await;
        });

        let timeout = Duration::from_millis(200);
        let response = client(timeout)
            .expect("a usable proxy environment")
            .get(&format!("http://{addr}/"))
            .expect("a valid URL")
            .send_streaming()
            .await
            .expect("the head arrives");
        let response = Upstream {
            response,
            deadline: rusty_tokio::time::Instant::now() + timeout,
        };

        let started = std::time::Instant::now();
        let read = read_capped(response, MAX_RESPONSE_BYTES).await;
        assert!(
            matches!(read, Err(ResponseReadError::TimedOut)),
            "got: {read:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[rusty_tokio::test]
    async fn a_passed_deadline_ends_the_read_even_with_bytes_waiting() {
        let listener = rusty_tokio::io::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        rusty_tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc")
                .await;
            rusty_tokio::time::sleep(Duration::from_secs(30)).await;
        });

        let response = client(Duration::from_secs(5))
            .expect("a usable proxy environment")
            .get(&format!("http://{addr}/"))
            .expect("a valid URL")
            .send_streaming()
            .await
            .expect("the head arrives");
        // Let the body land, so the read itself would be ready at once.
        rusty_tokio::time::sleep(Duration::from_millis(50)).await;
        let response = Upstream {
            response,
            deadline: rusty_tokio::time::Instant::now(),
        };

        let read = read_capped(response, MAX_RESPONSE_BYTES).await;
        assert!(
            matches!(read, Err(ResponseReadError::TimedOut)),
            "got: {read:?}"
        );
    }

    #[rusty_tokio::test]
    async fn a_response_larger_than_the_cap_is_rejected_rather_than_buffered_whole() {
        // One byte past the cap: a body this size must never be buffered
        // whole, which is exactly what `response.bytes().await` used to do
        // before `read_capped` existed.
        let listener = rusty_tokio::io::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        rusty_tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            let oversized = vec![b'a'; (MAX_RESPONSE_BYTES + 1) as usize];
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                oversized.len()
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(&oversized).await;
        });

        let timeout = Duration::from_secs(60);
        let response = client(timeout)
            .expect("a usable proxy environment")
            .get(&format!("http://{addr}/"))
            .expect("a valid URL")
            .send_streaming()
            .await
            .expect("mock server should answer");
        let response = Upstream {
            response,
            deadline: rusty_tokio::time::Instant::now() + timeout,
        };

        let backend = LlmBackend {
            provider: provider("openai", None),
            model: None,
            key: None,
            request_headers: None,
            endpoint: String::new(),
            retry: None,
            shape: None,
            caching: None,
            guard: None,
            tokens: None,
            timeout,
            client: client(timeout).expect("a usable proxy environment"),
        };

        let result = backend
            .buffered(
                response,
                StatusCode::OK,
                "gpt-4o-mini",
                &GuardContext::default(),
            )
            .await;

        assert_eq!(
            result.status(),
            StatusCode::BAD_GATEWAY,
            "an oversized provider response must be rejected, not buffered whole"
        );
    }
}
