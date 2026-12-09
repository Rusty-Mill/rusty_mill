//! Block plugins (C66, `docs/projects/mux/C66-BLOCK-PLUGINS.md`): blocks of a
//! type the owner configured, served by a separate process.
//!
//! The process runs on a thread of its own, because starting one and waiting
//! on it blocks and the server's thread must not. The thread turns what the
//! plugin does into [`Note`]s for a task on the server's thread, and the
//! server's commands into frames. A command waits at most [`TICK`] to be
//! sent.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::time::Duration;

use rusty_mux_block::{Describe, Event, Host, Limits};
use rusty_tokio::sync::mpsc::UnboundedSender;

/// How long the thread waits for the plugin before it looks for a command.
const TICK: Duration = Duration::from_millis(20);

/// A plugin the owner named: its type, and the program that serves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDef {
    /// The block type: lowercase ASCII letters, digits and `-`.
    pub name: String,
    /// An absolute path: the server never searches `PATH` for a plugin.
    pub exec: PathBuf,
}

impl PluginDef {
    /// `NAME=EXEC`, as `--plugin` gives it.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let (name, exec) = spec
            .split_once('=')
            .ok_or_else(|| format!("--plugin {spec}: expected NAME=ABSOLUTE_PATH"))?;
        let def = Self {
            name: name.into(),
            exec: PathBuf::from(exec),
        };
        def.check().map_err(|e| format!("--plugin {spec}: {e}"))?;
        Ok(def)
    }

    /// Whether the type is 1 to 32 lowercase letters, digits or `-`, and the
    /// program an absolute path: the server never searches `PATH` for one.
    fn check(&self) -> Result<(), String> {
        let ok = !self.name.is_empty()
            && self.name.len() <= 32
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !ok {
            return Err("a type is 1 to 32 lowercase letters, digits or `-`".into());
        }
        if !self.exec.is_absolute() {
            return Err("the program must be an absolute path".into());
        }
        Ok(())
    }
}

/// The plugins a server was started with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plugins(Vec<PluginDef>);

impl Plugins {
    /// A set of plugins; a type named twice, a bad type name or a program
    /// that is not an absolute path is refused, whoever built the
    /// definitions.
    pub fn new(defs: Vec<PluginDef>) -> Result<Self, String> {
        for (i, def) in defs.iter().enumerate() {
            def.check()
                .map_err(|e| format!("plugin `{}`: {e}", def.name))?;
            if defs[..i].iter().any(|d| d.name == def.name) {
                return Err(format!("--plugin: type `{}` is named twice", def.name));
            }
        }
        Ok(Self(defs))
    }

    /// These plugins and the config file's: a type already here keeps its
    /// program, so `--plugin` wins over the file.
    pub(crate) fn with_file(&self, file: &[(String, String)]) -> Result<Self, String> {
        let mut all = self.0.clone();
        for (name, exec) in file {
            if all.iter().all(|d| &d.name != name) {
                all.push(PluginDef {
                    name: name.clone(),
                    exec: PathBuf::from(exec),
                });
            }
        }
        Self::new(all)
    }

    pub(crate) fn defs(&self) -> Vec<PluginDef> {
        self.0.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn find(&self, name: &str) -> Option<&PluginDef> {
        self.0.iter().find(|d| d.name == name)
    }
}

/// How long a call waits for its answer: the host's own reply limit, plus
/// room for the thread to get to it.
const CALL_WAIT: Duration = Duration::from_secs(15);

/// The most text `block-types` answers with, cut at a line.
const LISTING_MAX: usize = 256 << 10;

/// What discovery waits for a plugin: its start and describe, and its
/// hang-up. The plugins are asked together, so the whole listing takes
/// about `hello + grace`, inside the server's deadline for a blocking read.
const DISCOVERY: Limits = Limits {
    hello: Duration::from_secs(2),
    reply: Duration::from_secs(2),
    grace: Duration::from_millis(300),
};

/// What each plugin describes, as text: a line per type, then one per method
/// (`TYPE.verb(param, param?)  doc`) and one for the events. A plugin that
/// does not start or describe itself is listed with its reason. Starts every
/// plugin (together), so it blocks: for a thread of its own. The text is cut
/// at [`LISTING_MAX`].
pub(crate) fn describe_all(defs: &[PluginDef]) -> String {
    let asked: Vec<_> = defs
        .iter()
        .cloned()
        .map(|def| std::thread::spawn(move || describe_one(&def)))
        .collect();
    let mut out = String::new();
    for part in asked {
        out.push_str(&part.join().unwrap_or_else(|_| "a plugin panicked\n".into()));
    }
    cut(out)
}

fn describe_one(def: &PluginDef) -> String {
    match Host::start(&mut Command::new(&def.exec), DISCOVERY) {
        Ok(host) => {
            let text = render(&def.name, &host.describe);
            host.close();
            text
        }
        Err(e) => format!("{}: unavailable: {}\n", def.name, plain(&e.to_string())),
    }
}

/// `text` cut to [`LISTING_MAX`] bytes at a line end, with a note when cut.
fn cut(mut text: String) -> String {
    if text.len() <= LISTING_MAX {
        return text;
    }
    // Searched as bytes: the cut may fall inside a multibyte character, and a
    // newline is one byte, so the end after it is always a boundary.
    let end = text.as_bytes()[..LISTING_MAX]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    text.truncate(end);
    text.push_str("(listing cut: too long)\n");
    text
}

/// The most characters an event's value keeps.
const EVENT_MAX: usize = 1024;

/// Plugin text as one safe line: control characters (an escape sequence
/// would reach a client's terminal) become spaces, and it is cut at 200
/// characters.
fn plain(text: &str) -> String {
    clean(text, 200)
}

/// `text` without control characters, cut at `max` characters.
fn clean(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect()
}

fn render(name: &str, d: &Describe) -> String {
    let mut out = format!("{name}: {}\n", plain(&d.title));
    for m in &d.methods {
        let params: Vec<String> = m
            .params
            .iter()
            .map(|p| {
                let opt = if p.required { "" } else { "?" };
                format!("{}{opt}:{}", plain(&p.name), p.ty.json())
            })
            .collect();
        out.push_str(&format!(
            "  {name}.{}({})  {}\n",
            plain(&m.name),
            params.join(", "),
            plain(&m.doc)
        ));
    }
    if !d.events.is_empty() {
        out.push_str(&format!(
            "  events: {}\n",
            d.events
                .iter()
                .map(|e| plain(e))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    out
}

/// What the server tells a plugin.
enum Cmd {
    Input(Vec<u8>),
    Resize(u16, u16),
    /// A call of a described method; the answer goes back on `reply`.
    Call {
        method: String,
        args: Vec<(String, String)>,
        reply: SyncSender<Result<String, String>>,
    },
}

/// The most calls a plugin may have open at once.
pub(crate) const MAX_OPEN_CALLS: usize = 64;

/// A handle that calls a plugin's methods from any thread.
#[derive(Clone)]
pub(crate) struct Caller {
    commands: Sender<Cmd>,
    open: Arc<AtomicUsize>,
}

/// Counts a call as open until dropped.
struct Open<'a>(&'a AtomicUsize);

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Caller {
    /// Whether the plugin is at its [`MAX_OPEN_CALLS`].
    pub(crate) fn full(&self) -> bool {
        self.open.load(Ordering::Acquire) >= MAX_OPEN_CALLS
    }

    /// Calls `method` and waits for its answer. A plugin that has ended, or
    /// that does not answer in time, is an `Err`.
    pub(crate) fn call(&self, method: &str, args: Vec<(String, String)>) -> Result<String, String> {
        self.open.fetch_add(1, Ordering::AcqRel);
        let _open = Open(&self.open);
        let (reply, answer) = mpsc::sync_channel(1);
        let cmd = Cmd::Call {
            method: method.into(),
            args,
            reply,
        };
        self.commands
            .send(cmd)
            .map_err(|_| "the plugin has ended")?;
        answer
            .recv_timeout(CALL_WAIT)
            .map_err(|_| "the plugin did not answer".to_owned())?
    }
}

/// What a plugin did, for the server's thread.
#[derive(Debug)]
pub(crate) enum Note {
    /// The names of the methods the plugin described, once it has started.
    Methods(Vec<String>),
    /// VT bytes for the block's screen.
    Draw(Vec<u8>),
    /// An event the plugin described and raised, its text already cleaned
    /// and cut to [`EVENT_MAX`].
    Event { name: String, value: String },
    /// The block ends.
    Exit,
    /// The plugin failed or broke the protocol: why. The block ends.
    Failed(String),
}

/// A running plugin, as the server holds it. Dropping it hangs the plugin up.
pub(crate) struct Running {
    commands: Sender<Cmd>,
    open: Arc<AtomicUsize>,
    ty: String,
    /// The methods the plugin described; empty until it has started.
    methods: Vec<String>,
}

impl Running {
    /// Starts `def` for a block of `cols` by `rows`, whose notes go to `notes`.
    /// The plugin is not yet running when this returns: a failure to start
    /// arrives as a [`Note::Failed`].
    pub(crate) fn start(
        def: &PluginDef,
        cols: u16,
        rows: u16,
        owner: bool,
        notes: UnboundedSender<Note>,
    ) -> std::io::Result<Self> {
        let (commands, inbox) = mpsc::channel();
        let exec = def.exec.clone();
        std::thread::Builder::new()
            .name(format!("rusty-mux-plugin-{}", def.name))
            .spawn(move || drive(exec, (cols, rows, owner), inbox, notes))?;
        Ok(Self {
            commands,
            open: Arc::default(),
            ty: def.name.clone(),
            methods: Vec::new(),
        })
    }

    /// Records what the plugin described.
    pub(crate) fn set_methods(&mut self, methods: Vec<String>) {
        self.methods = methods;
    }

    /// Whether the plugin described `method`: the only names fit for a log,
    /// since any other is whatever a client typed.
    pub(crate) fn describes(&self, method: &str) -> bool {
        self.methods.iter().any(|m| m == method)
    }

    /// The block type this plugin serves.
    pub(crate) fn ty(&self) -> &str {
        &self.ty
    }

    /// A handle for calling the plugin's methods off the server's thread.
    pub(crate) fn caller(&self) -> Caller {
        Caller {
            commands: self.commands.clone(),
            open: self.open.clone(),
        }
    }

    /// Typing for the plugin. A plugin that has ended takes none.
    pub(crate) fn input(&self, bytes: Vec<u8>) {
        let _ = self.commands.send(Cmd::Input(bytes));
    }

    /// The block's size changed.
    pub(crate) fn resize(&self, cols: u16, rows: u16) {
        let _ = self.commands.send(Cmd::Resize(cols, rows));
    }
}

/// The plugin's thread: start it, then pass frames until either side ends.
fn drive(
    exec: PathBuf,
    (cols, rows, owner): (u16, u16, bool),
    inbox: Receiver<Cmd>,
    notes: UnboundedSender<Note>,
) {
    let mut host = match Host::start(&mut Command::new(exec), Limits::default()) {
        Ok(host) => host,
        Err(e) => {
            let _ = notes.send(Note::Failed(e.to_string()));
            return;
        }
    };
    let methods = host.describe.methods.iter().map(|m| m.name.clone());
    let _ = notes.send(Note::Methods(methods.collect()));
    if let Err(e) = host.welcome(cols, rows, owner) {
        let _ = notes.send(Note::Failed(e.to_string()));
        return;
    }
    loop {
        loop {
            let sent = match inbox.try_recv() {
                Ok(Cmd::Input(bytes)) => host.input(&bytes),
                Ok(Cmd::Resize(c, r)) => host.resize(c, r),
                Ok(Cmd::Call {
                    method,
                    args,
                    reply,
                }) => match host.call(&method, &args) {
                    Ok(result) => {
                        let _ = reply.send(result);
                        Ok(())
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e.to_string()));
                        Err(e)
                    }
                },
                Err(TryRecvError::Empty) => break,
                // The block is gone: hang up.
                Err(TryRecvError::Disconnected) => return host.close(),
            };
            if let Err(e) = sent {
                let _ = notes.send(Note::Failed(e.to_string()));
                return;
            }
        }
        match host.poll(TICK) {
            Ok(Some(Event::Draw(bytes))) => {
                if notes.send(Note::Draw(bytes)).is_err() {
                    return host.close();
                }
            }
            Ok(Some(Event::Exit(_))) => {
                let _ = notes.send(Note::Exit);
                return host.close();
            }
            // Only an event the plugin described is passed on.
            Ok(Some(Event::Event { name, value })) => {
                if host.describe.events.contains(&name) {
                    let value = clean(&value, EVENT_MAX);
                    let _ = notes.send(Note::Event { name, value });
                }
            }
            Ok(None) => {}
            Err(e) => {
                let _ = notes.send(Note::Failed(e.to_string()));
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An absolute path on any platform: `/opt/p` is not one on Windows.
    fn abs(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    /// `--plugin NAME=PATH` with `PATH` from [`abs`].
    fn spec(name: &str, exec: &str) -> String {
        format!("{name}={}", abs(exec).display())
    }

    #[test]
    fn a_spec_is_a_type_and_an_absolute_path() {
        let def = PluginDef::parse(&spec("counter", "counter")).unwrap();
        assert_eq!(def.name, "counter");
        assert_eq!(def.exec, abs("counter"));
        for bad in [
            "counter".to_owned(),
            spec("", "p"),
            spec("Counter", "p"),
            spec("a b", "p"),
            "counter=relative/path".to_owned(),
            "counter=".to_owned(),
        ] {
            assert!(PluginDef::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_described_type_is_listed_with_its_methods() {
        use rusty_mux_block::{Method, Param, Ty};
        let d = Describe {
            ty: "counter".into(),
            title: "A counter".into(),
            methods: vec![Method {
                name: "add".into(),
                doc: "Adds n.".into(),
                params: vec![
                    Param {
                        name: "n".into(),
                        ty: Ty::Int,
                        required: true,
                        doc: String::new(),
                    },
                    Param {
                        name: "by".into(),
                        ty: Ty::Text,
                        required: false,
                        doc: String::new(),
                    },
                ],
            }],
            events: vec!["changed".into()],
        };
        assert_eq!(
            render("counter", &d),
            "counter: A counter\n  counter.add(n:integer, by?:string)  Adds n.\n  events: changed\n"
        );
    }

    #[test]
    fn a_description_cannot_carry_control_characters() {
        let d = Describe {
            ty: "x".into(),
            title: "t\x1b[31m\nred".into(),
            methods: Vec::new(),
            events: vec!["e\x07".into()],
        };
        let text = render("x", &d);
        assert!(!text.contains('\x1b') && !text.contains('\x07'), "{text:?}");
        assert_eq!(text.lines().count(), 2, "{text:?}");
    }

    #[test]
    fn a_long_listing_is_cut_at_a_line() {
        let line = format!("{}\n", "m".repeat(99));
        let long = line.repeat(LISTING_MAX / 100 + 50);
        let cut = cut(long);
        assert!(cut.len() <= LISTING_MAX + 40, "{}", cut.len());
        assert!(cut.ends_with("(listing cut: too long)\n"));
        assert!(cut.lines().all(|l| l.len() == 99 || l.starts_with('(')));
        assert_eq!(super::cut("short\n".into()), "short\n");
    }

    #[test]
    fn a_cut_inside_a_multibyte_character_does_not_panic() {
        // Lines of 3-byte characters, so byte LISTING_MAX is mid-character.
        let line = format!("{}\n", "é".repeat(50));
        let long = line.repeat(LISTING_MAX / 50 + 10);
        assert!(!long.is_char_boundary(LISTING_MAX));
        assert!(cut(long).ends_with("(listing cut: too long)\n"));
    }

    #[test]
    fn an_events_value_is_cleaned_and_bounded() {
        let long = format!("a\x1b[31m{}", "b".repeat(5000));
        let value = clean(&long, EVENT_MAX);
        assert_eq!(value.chars().count(), EVENT_MAX);
        assert!(!value.contains('\x1b'));
    }

    #[test]
    fn a_set_built_by_hand_is_checked_too() {
        let bare = PluginDef {
            name: "counter".into(),
            exec: "counter".into(),
        };
        assert!(Plugins::new(vec![bare]).unwrap_err().contains("absolute"));
        let loud = PluginDef {
            name: "Counter".into(),
            exec: "/opt/p".into(),
        };
        assert!(Plugins::new(vec![loud]).is_err());
    }

    #[test]
    fn the_command_line_wins_over_the_file() {
        let flags = Plugins::new(vec![PluginDef::parse(&spec("a", "flag-a")).unwrap()]).unwrap();
        let file = [
            ("a".to_owned(), abs("file-a").display().to_string()),
            ("b".to_owned(), abs("file-b").display().to_string()),
        ];
        let both = flags.with_file(&file).unwrap();
        assert_eq!(both.find("a").unwrap().exec, abs("flag-a"));
        assert_eq!(both.find("b").unwrap().exec, abs("file-b"));
    }

    #[test]
    fn calls_are_counted_while_open_and_capped() {
        let (commands, inbox) = mpsc::channel();
        let caller = Caller {
            commands,
            open: Arc::default(),
        };
        assert!(!caller.full());
        // Nothing answers, so each call waits out its own thread; count by hand.
        caller.open.store(MAX_OPEN_CALLS, Ordering::Release);
        assert!(caller.full());
        caller.open.store(MAX_OPEN_CALLS - 1, Ordering::Release);
        assert!(!caller.full());
        // A plugin that has ended answers `Err`, and the count returns.
        drop(inbox);
        assert!(caller.call("m", Vec::new()).is_err());
        assert_eq!(caller.open.load(Ordering::Acquire), MAX_OPEN_CALLS - 1);
    }

    #[test]
    fn a_type_named_twice_is_refused() {
        let a = PluginDef::parse(&spec("x", "a")).unwrap();
        let b = PluginDef::parse(&spec("x", "b")).unwrap();
        assert!(Plugins::new(vec![a.clone(), b]).is_err());
        let ok = Plugins::new(vec![a.clone()]).unwrap();
        assert_eq!(ok.find("x"), Some(&a));
        assert_eq!(ok.find("y"), None);
        assert!(Plugins::default().is_empty());
    }
}
