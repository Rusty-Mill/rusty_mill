//! A blocking JSON-over-HTTP helper on `rusty_request`, for adapters that run
//! on plain threads (GitHub sync, the runner's board client).
//!
//! The async client runs on a private current-thread runtime, so call it from
//! a plain thread, never from inside another runtime. One connection per
//! request: calls are seconds or minutes apart, so a pooled connection would
//! be stale (closed by the server) by the next one, and a request landing on
//! it fails.

use std::time::Duration;

use rusty_request::Client;
use rusty_tokio::{Builder, Runtime};

/// A blocking HTTP client.
pub struct Http {
    client: Client,
    rt: Runtime,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Http {
    /// A client with a per-request timeout.
    ///
    /// # Errors
    /// If the private runtime cannot start.
    pub fn new(timeout: Duration) -> Result<Self, String> {
        Self::with(timeout, false, None)
    }

    /// Like [`Http::new`], but reads a response body of up to `max_body` bytes, for an API
    /// whose pages outgrow the client's default of 1 MiB.
    ///
    /// # Errors
    /// If the private runtime cannot start.
    pub(crate) fn with_max_body(timeout: Duration, max_body: u64) -> Result<Self, String> {
        Self::with(timeout, false, Some(max_body))
    }

    /// Like [`Http::new`], but a 3xx comes back as the response and is never
    /// followed: for calls that carry a credential that must stay on one origin.
    ///
    /// # Errors
    /// If the private runtime cannot start.
    pub fn without_redirects(timeout: Duration) -> Result<Self, String> {
        Self::with(timeout, true, None)
    }

    fn with(timeout: Duration, no_redirects: bool, max_body: Option<u64>) -> Result<Self, String> {
        let rt = Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(text)?;
        let mut client = Client::builder().timeout(timeout).no_pool();
        if no_redirects {
            client = client.no_redirects();
        }
        if let Some(max) = max_body {
            client = client.max_response_body_len(max);
        }
        Ok(Self {
            client: client.build(),
            rt,
        })
    }

    /// One request; returns `(status, body)` whatever the status.
    ///
    /// # Errors
    /// On a transport failure or an invalid header.
    pub fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<String>,
    ) -> Result<(u16, String), String> {
        self.rt.block_on(async {
            let mut req = match method {
                "POST" => self.client.post(url),
                "PATCH" => self.client.patch(url),
                "PUT" => self.client.put(url),
                _ => self.client.get(url),
            }
            .map_err(text)?;
            for (k, v) in headers {
                req = req.header(k, v).map_err(text)?;
            }
            if let Some(b) = body {
                req = req
                    .header("Content-Type", "application/json")
                    .map_err(text)?
                    .body(b);
            }
            let response = req.send().await.map_err(text)?;
            let status = response.status().as_u16();
            Ok((status, response.text().map_err(text)?))
        })
    }
}
