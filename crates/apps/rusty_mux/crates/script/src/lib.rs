//! rusty_mux actions, key bindings and event rules (C19), from a JSON
//! config.
//!
//! An action is a named chain of catalog requests, run in order on one
//! connection the way `rusty-mux-ctl a + b` runs them. Its string values
//! may hold `${arg}` placeholders for the arguments it declares. A binding
//! maps a key chord sequence to an action or a catalog method. A rule (`on`)
//! runs one when an event happens, its values taking the event's fields,
//! such as `${block}` or `${pwd}`. The `server` section ([`Defaults`]) is
//! the server's own: what a new block runs and where. `hosts` and `home`
//! ([`hosts::Declared`]) are hosts declared by hand, which ctl's `--host`
//! reads before the saved ones.
//!
//! [`parse`] checks every method, parameter, placeholder and binding
//! against the catalog and reports every problem at once, so a config that
//! parses can only fail at run time on the server's answer. No I/O and no
//! language: logic beyond a chain belongs in a program driving
//! `rusty-mux-ctl` or `rusty-mux-mcp`.
//!
//! ```
//! let config = rusty_mux_script::parse(r#"{
//!   "actions": [{
//!     "name": "scratch",
//!     "args": ["name"],
//!     "run": [
//!       {"call": "create-window", "args": {"name": "${name}"}},
//!       {"call": "create-block", "args": {"window": "${name}", "cols": 80, "rows": 24}}
//!     ]
//!   }],
//!   "binds": [{"keys": "ctrl+b>c", "action": "scratch", "args": {"name": "new"}}]
//! }"#).expect("valid");
//! let calls = config.action("scratch").expect("defined").expand(&[("name".into(), "logs".into())]);
//! let calls = calls.expect("all arguments given");
//! assert!(calls[1].params.contains(&("window", "logs".to_owned())));
//! ```

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

pub mod hosts;
pub mod overlay;
pub mod pair;
pub mod pairing;
mod parse;
pub mod qr;
pub mod token;

pub use parse::{parse, parse_declared, parse_server};

/// A checked config.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// In the order they are defined, names unique.
    pub actions: Vec<Action>,
    /// In the order they are defined, key sequences unique.
    pub binds: Vec<Bind>,
    /// In the order they are defined.
    pub rules: Vec<Rule>,
    /// The `server` section, which the server reads; empty when absent.
    pub server: Defaults,
    /// The `hosts` and `home` that ctl reads (C49); empty when absent.
    pub declared: hosts::Declared,
}

/// What the server starts a new block with when the request names
/// nothing else: the config's `server` section. Each part left out keeps
/// the server's own default (the user's shell, the server's directory).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Defaults {
    /// A program to run instead of the user's shell.
    pub command: Option<String>,
    /// Its arguments, in order; only with `command`.
    pub args: Vec<String>,
    /// An absolute directory to start in.
    pub cwd: Option<String>,
    /// Start new blocks with DEC mode 2027 (grapheme clustering) set;
    /// `None` keeps the server's default, off.
    pub grapheme_clustering: Option<bool>,
    /// Block plugins (C66): each type's name and the absolute path of the
    /// program that serves it.
    pub plugins: Vec<(String, String)>,
}

/// The config file: `$RUSTY_MUX_CONFIG`, else `rusty_mux/config.json` under
/// `$XDG_CONFIG_HOME`, else under `$HOME/.config`. `var` reads one
/// environment variable, so ctl and the server find the same file.
pub fn default_path(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(path) = var("RUSTY_MUX_CONFIG") {
        return Some(path.into());
    }
    let base = var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| var("HOME").map(|home| Path::new(&home).join(".config")))?;
    Some(base.join("rusty_mux").join("config.json"))
}

impl Config {
    /// The action called `name`.
    pub fn action(&self, name: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.name == name)
    }
}

/// A named chain of requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub name: String,
    /// A human name, for menus and listings.
    pub title: Option<String>,
    /// The arguments it takes, all required.
    pub args: Vec<String>,
    /// At least one request.
    pub run: Vec<Call>,
}

impl Action {
    /// The requests to send, each `${arg}` replaced by its value. Every
    /// declared argument must be `given`, and nothing else; the error names
    /// the first one that is missing or unknown.
    pub fn expand(&self, given: &[(String, String)]) -> Result<Vec<Call>, String> {
        if let Some((name, _)) = given.iter().find(|(n, _)| !self.args.contains(n)) {
            return Err(format!("{}: unknown argument `{name}`", self.name));
        }
        if let Some(name) = self
            .args
            .iter()
            .find(|a| !given.iter().any(|(n, _)| n == *a))
        {
            return Err(format!("{}: missing argument `{name}`", self.name));
        }
        let calls = self
            .run
            .iter()
            .map(|call| Call {
                method: call.method,
                params: call
                    .params
                    .iter()
                    .map(|(name, value)| (*name, substitute(value, given)))
                    .collect(),
            })
            .collect();
        Ok(calls)
    }
}

/// A catalog request with its parameters as text, as `--name=value` flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub method: &'static str,
    pub params: Vec<(&'static str, String)>,
}

/// The key table every key starts in (C43).
pub const ROOT: &str = "root";

/// The client's own actions a binding may name as `client:NAME`; the
/// terminal and GUI clients run them themselves, never the server.
pub const CLIENT_ACTIONS: &[&str] = &[
    "detach",
    "focus-left",
    "focus-down",
    "focus-up",
    "focus-right",
    "zoom",
    "split-right",
    "split-down",
    "close",
    "find",
    "cycle",
    "float",
    "send-prefix",
];

/// What a binding runs besides a catalog request or an action chain:
/// the prefix `client:` names one of [`CLIENT_ACTIONS`], and `table:NAME`
/// enters a key table (`table:` alone leaves it).
pub const CLIENT_PREFIX: &str = "client:";
pub const TABLE_PREFIX: &str = "table:";

/// A key chord sequence, such as `ctrl+b>c`, and what it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bind {
    pub keys: String,
    /// The key table the sequence belongs to; [`ROOT`] when not given.
    pub table: String,
    /// Stay in `table` after the binding runs (a mode), instead of going
    /// back to [`ROOT`].
    pub keep: bool,
    /// An action's name, a catalog method, `client:NAME` or `table:NAME`.
    pub action: String,
    /// Its arguments or parameters, as text.
    pub args: Vec<(String, String)>,
}

/// A fingerprint of `binds`, FNV-1a over every field in order, so a change to
/// any key, table, mode, action or argument gives another one (C43
/// `keymap-changed`). Not a security hash: it only tells two keymaps apart.
pub fn binds_hash(binds: &[Bind]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut put = |text: &str| {
        // A separator no field holds, so `a`,`bc` and `ab`,`c` differ.
        for byte in text.bytes().chain([0xff]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for bind in binds {
        put(&bind.keys);
        put(&bind.table);
        put(if bind.keep { "keep" } else { "once" });
        put(&bind.action);
        for (name, value) in &bind.args {
            put(name);
            put(value);
        }
        put("");
    }
    hash
}

/// The event kinds a rule can name, as `rusty-mux-ctl events` prints them,
/// and the fields each gives its placeholders: the ids, numbers and text
/// of the event, and for `pwd-changed` and `title-changed` the new
/// directory or title. A program that exits has a `code` or, killed by a
/// signal, a `signal`, never both. A `layout-changed` has no `layout`
/// once its window is empty, and no `zoomed` unless a block is zoomed.
/// `hosts-changed` is ctl's own: the saved hosts ([`hosts`]) changed.
pub const EVENTS: &[(&str, &[&str])] = &[
    ("session-created", &["session"]),
    ("session-closed", &["session"]),
    ("window-created", &["window", "session"]),
    ("window-closed", &["window"]),
    ("active-window-changed", &["session", "window"]),
    ("window-moved", &["window", "index"]),
    ("focus-changed", &["window", "block"]),
    ("block-created", &["block", "window", "cols", "rows"]),
    ("block-resized", &["block", "cols", "rows"]),
    ("block-closed", &["block"]),
    ("client-connected", &["client", "principal", "user"]),
    ("client-disconnected", &["client"]),
    ("attached", &["client", "block"]),
    ("detached", &["client", "block"]),
    ("lease-changed", &["block", "holder"]),
    ("grant-changed", &["block", "client", "until"]),
    ("share-changed", &["session", "client", "until"]),
    ("block-status", &["block"]),
    ("pwd-changed", &["block", "pwd"]),
    ("title-changed", &["block", "title"]),
    ("program-exited", &["block", "code", "signal"]),
    ("bell", &["block"]),
    ("progress-changed", &["block", "state", "percent"]),
    ("notification", &["block", "title", "body"]),
    ("ports-changed", &["block"]),
    ("process-changed", &["block", "pid", "name"]),
    ("session-renamed", &["session", "name"]),
    ("window-renamed", &["window", "name"]),
    ("block-renamed", &["block", "name"]),
    ("client-renamed", &["client", "name"]),
    ("layout-changed", &["window", "layout", "zoomed"]),
    ("floats-changed", &["window", "floats"]),
    (
        "client-connection-changed",
        &["client", "principal", "user", "transport"],
    ),
    ("clipboard-written", &["block", "selection"]),
    ("status-removed", &["block", "id"]),
    ("plugin-event", &["block", "name", "value"]),
    ("keymap-changed", &["hash", "count"]),
    ("config-reloaded", &[]),
    ("tailscale-status-changed", &["state", "node"]),
    ("hosts-changed", &[]),
];

/// What to run when an event of one kind happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// One of [`EVENTS`].
    pub event: &'static str,
    pub run: Run,
}

/// What a rule runs; its values may hold the event's `${field}`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run {
    /// An action of the config, given all its arguments.
    Action {
        name: String,
        args: Vec<(String, String)>,
    },
    /// One catalog request.
    Request(Call),
}

impl Rule {
    /// The requests to send for an event with `fields`: each `${field}`
    /// replaced in one pass, then the action expanded. A field the event
    /// lacks, such as the `holder` of a lease nobody holds, stays as it is.
    pub fn calls(&self, config: &Config, fields: &[(String, String)]) -> Result<Vec<Call>, String> {
        match &self.run {
            Run::Request(call) => Ok(vec![Call {
                method: call.method,
                params: fill(&call.params, fields),
            }]),
            Run::Action { name, args } => config
                .action(name)
                .ok_or_else(|| format!("no action `{name}`"))?
                .expand(&fill(args, fields)),
        }
    }
}

fn fill<K: Clone>(params: &[(K, String)], fields: &[(String, String)]) -> Vec<(K, String)> {
    params
        .iter()
        .map(|(name, value)| (name.clone(), substitute(value, fields)))
        .collect()
}

/// Something wrong in a config, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// A path into the config, such as `actions[0].run[1]`.
    pub at: String,
    pub reason: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.at, self.reason)
    }
}

/// `template` with each `${name}` of a `given` argument replaced by its
/// value, in one pass so a value is never itself expanded; any other
/// `${...}`, such as a shell's `${HOME}`, stays as it is.
fn substitute(template: &str, given: &[(String, String)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let found = after.find('}').and_then(|end| {
            given
                .iter()
                .find(|(name, _)| *name == after[..end])
                .map(|(_, value)| (end, value))
        });
        match found {
            Some((end, value)) => {
                out.push_str(value);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str("${");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The names in `text`'s `${name}` placeholders that could be arguments:
/// a lowercase letter, then lowercase letters, digits, `_` or `-`.
fn placeholders(text: &str) -> impl Iterator<Item = &str> {
    text.split("${")
        .skip(1)
        .filter_map(|part| part.split_once('}').map(|(name, _)| name))
        .filter(|name| is_arg_name(name))
}

/// An argument name: a lowercase letter, then lowercase letters, digits,
/// `_` or `-`.
fn is_arg_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests;

/// A key as the config names it, in its one canonical spelling: modifiers
/// `ctrl` then `alt`, names in lower case (`Return` is `enter`), and a
/// control key without case (`ctrl+B` is `ctrl+b`); `None` if it names no
/// key.
pub fn canonical_key(name: &str) -> Option<String> {
    let (mods, key) = match name.rsplit_once('+') {
        Some((mods, key)) if !key.is_empty() => (mods, key),
        _ if name == "+" => ("", "+"),
        Some((mods, _)) => (mods.strip_suffix('+')?, "+"),
        None => ("", name),
    };
    let key = match key.to_ascii_lowercase().as_str() {
        "return" => "enter".to_owned(),
        "escape" => "esc".to_owned(),
        named @ ("enter" | "tab" | "esc" | "space" | "backspace" | "up" | "down" | "left"
        | "right") => named.to_owned(),
        _ if key.chars().count() == 1 => key.to_owned(),
        _ => return None,
    };
    let (mut ctrl, mut alt) = (false, false);
    for m in mods.split('+').filter(|m| !m.is_empty()) {
        let seen = match m.to_ascii_lowercase().as_str() {
            "ctrl" => &mut ctrl,
            "alt" => &mut alt,
            _ => return None,
        };
        if std::mem::replace(seen, true) {
            return None;
        }
    }
    let mut key = if ctrl { key.to_lowercase() } else { key };
    // A terminal sends these control keys as the byte of the named key.
    if ctrl {
        let named = match key.as_str() {
            "i" => Some("tab"),
            "m" => Some("enter"),
            "h" => Some("backspace"),
            "[" => Some("esc"),
            _ => None,
        };
        if let Some(named) = named {
            (ctrl, key) = (false, named.to_owned());
        }
    }
    Some(format!(
        "{}{}{key}",
        if ctrl { "ctrl+" } else { "" },
        if alt { "alt+" } else { "" }
    ))
}

/// The chords of a key sequence such as `ctrl+b>c`, canonical; `None` if
/// any names no key.
pub fn canonical_sequence(keys: &str) -> Option<Vec<String>> {
    keys.split('>').map(canonical_key).collect()
}
