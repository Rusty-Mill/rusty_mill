//! `endpoint` (C68): which server this client reaches and how: where the
//! choice came from, the local socket it uses (for an ssh or TLS host, the
//! forward or relay in front of it), the addresses a named host would try,
//! and, from the server, who it takes the client to be and over which
//! transport.

use std::path::Path;

use rusty_json::Value;
use rusty_mux_client::reach::Known;

use crate::cli::Invocation;
use crate::render;
use crate::{Env, hosts};

/// What `endpoint` knows before it asks the server.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Endpoint {
    /// `--socket`, `$RUSTY_MUX_SOCKET`, `--host NAME`, `home NAME` or
    /// `default socket`.
    pub source: String,
    /// The socket this client connects to.
    pub socket: String,
    /// The named host's addresses, in the order they are tried.
    pub addresses: Vec<String>,
}

impl Endpoint {
    /// Where `invocation` got its server, in the order `socket` looks.
    pub(crate) fn of(invocation: &Invocation, env: &Env, socket: &Path) -> Self {
        let home = || hosts::home(env).ok().flatten();
        let (source, host) = match (&invocation.host, &invocation.socket, &env.socket) {
            (Some(name), ..) => (format!("--host {name}"), Some(name.clone())),
            (None, Some(_), _) => ("--socket".to_owned(), None),
            (None, None, Some(_)) => ("$RUSTY_MUX_SOCKET".to_owned(), None),
            (None, None, None) => match home() {
                Some(name) => (format!("home {name}"), Some(name)),
                None => ("default socket".to_owned(), None),
            },
        };
        Self {
            source,
            socket: socket.display().to_string(),
            addresses: host.map_or_else(Vec::new, |name| addresses(&name, env)),
        }
    }

    /// `key: value` lines, then the server's view of the caller.
    pub(crate) fn text(&self, server: Option<&str>) -> Vec<String> {
        let mut lines = vec![
            format!("source: {}", self.source),
            format!("socket: {}", self.socket),
        ];
        lines.extend(self.addresses.iter().map(|a| format!("address: {a}")));
        lines.extend(server.map(|s| format!("server: {s}")));
        lines
    }

    pub(crate) fn json(&self, server: Option<&str>) -> String {
        let addresses = self.addresses.iter().map(|a| Value::from(a.as_str()));
        let mut fields = vec![
            ("source", Value::from(self.source.as_str())),
            ("socket", Value::from(self.socket.as_str())),
            ("addresses", Value::Array(addresses.collect())),
        ];
        fields.extend(server.map(|s| ("server", Value::from(s))));
        render::object(fields)
    }
}

/// The addresses of host `name`, a declared one before a saved one.
fn addresses(name: &str, env: &Env) -> Vec<String> {
    let Ok(known) = Known::load(env.hosts.as_deref(), env.config.as_deref()) else {
        return Vec::new();
    };
    let host = known
        .declared
        .host(name)
        .or_else(|| known.saved.iter().find(|h| h.name == name));
    host.map_or_else(Vec::new, |h| {
        h.addresses.iter().map(|a| a.describe()).collect()
    })
}

impl<S: std::io::Read + std::io::Write> crate::Session<'_, S> {
    /// Prints `endpoint`, then asks the server who it takes this client to
    /// be (a server without `whoami` just leaves that line out).
    pub(crate) fn endpoint(&mut self, endpoint: &Endpoint) -> Result<crate::Exit, crate::Failure> {
        use rusty_mux_proto::{Entry, Features, Message};
        let (features, _) = self.hello(Features::IDENTITY, None)?;
        let mut server = None;
        if features.contains(Features::IDENTITY) {
            self.conn.send(&Message::Whoami { req: 1 })?;
            if let crate::Reply::Done { entries, .. } = self.reply(1, 1, "whoami")?
                && let Some(Entry::Client {
                    principal,
                    transport,
                    ..
                }) = entries.first()
            {
                let who = principal.as_ref().map_or("unknown", |p| p.id());
                server = Some(format!(
                    "{who} {}",
                    transport.map_or("unknown", |t| t.name())
                ));
            }
        }
        match self.json {
            true => self.line(&endpoint.json(server.as_deref()))?,
            false => endpoint
                .text(server.as_deref())
                .iter()
                .try_for_each(|l| self.line(l))?,
        }
        Ok(crate::Exit::Ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_lists_the_source_socket_addresses_and_the_servers_view() {
        let endpoint = Endpoint {
            source: "--host box".into(),
            socket: "/tmp/s".into(),
            addresses: vec![
                "ssh me@box /run/m.sock".into(),
                "tls box:7000 pin ab".into(),
            ],
        };
        assert_eq!(
            endpoint.text(Some("uid:1000 socket")),
            [
                "source: --host box",
                "socket: /tmp/s",
                "address: ssh me@box /run/m.sock",
                "address: tls box:7000 pin ab",
                "server: uid:1000 socket",
            ]
        );
        assert_eq!(endpoint.text(None).len(), 4);
    }

    #[test]
    fn the_json_is_one_object() {
        let endpoint = Endpoint {
            source: "--socket".into(),
            socket: "/tmp/s".into(),
            addresses: Vec::new(),
        };
        assert_eq!(
            endpoint.json(None),
            r#"{"addresses":[],"socket":"/tmp/s","source":"--socket"}"#
        );
    }
}
