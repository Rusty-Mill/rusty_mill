//! `layout save|apply|list|show|delete` (C65): named layouts. A layout is
//! kept as its shape (splits and shares, no blocks) in `layouts.txt` beside
//! the saved hosts, one `NAME SHAPE` line each; applying one builds it in a
//! new window of new blocks.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use rusty_mux_core::{BlockId, SessionId, Shape, Side, Size, WindowId};
use rusty_mux_proto::{Entry, Features, Launch, Message};
use rusty_uuid::Uuid;

use crate::cli::LayoutCommand;
use crate::{Env, Exit, Failure, Session};

/// The longest name.
const MAX_NAME: usize = 40;
/// A new window's first block: the server resizes it when a client attaches.
const FIRST: (u16, u16) = (80, 24);
/// The most cells either way the first block may be given.
const MAX_ROOM: u16 = 2000;
/// The area a diagram is drawn in.
const DIAGRAM: (u16, u16) = (40, 12);
/// The file's name beside the saved hosts.
const FILE: &str = "layouts.txt";

/// The named shapes, by name.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Library(BTreeMap<String, Shape>);

impl Library {
    /// The file's text: `NAME SHAPE` lines, blank lines and `#` comments
    /// skipped.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut shapes = BTreeMap::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let at = |why: &str| format!("line {}: {why}", n + 1);
            let (name, shape) = line.split_once(' ').ok_or_else(|| at("name and shape"))?;
            valid(name).map_err(|e| at(&e))?;
            let shape = shape.trim().parse().map_err(|_| at("not a shape"))?;
            shapes.insert(name.to_owned(), shape);
        }
        Ok(Self(shapes))
    }

    pub(crate) fn text(&self) -> String {
        self.0.iter().fold(String::new(), |out, (name, shape)| {
            format!("{out}{name} {shape}\n")
        })
    }

    pub(crate) fn get(&self, name: &str) -> Result<&Shape, String> {
        self.0
            .get(name)
            .ok_or_else(|| format!("no layout named `{name}`"))
    }

    /// Saves `shape` as `name`, replacing one of that name.
    pub(crate) fn set(&mut self, name: &str, shape: Shape) -> Result<(), String> {
        valid(name)?;
        self.0.insert(name.to_owned(), shape);
        Ok(())
    }

    pub(crate) fn remove(&mut self, name: &str) -> Result<(), String> {
        self.0
            .remove(name)
            .map(drop)
            .ok_or_else(|| format!("no layout named `{name}`"))
    }
}

/// A name is 1 to [`MAX_NAME`] lowercase letters, digits, `-` or `_`.
fn valid(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    match ok {
        true => Ok(()),
        false => Err(format!(
            "`{name}`: a layout name is 1 to {MAX_NAME} lowercase letters, digits, - or _"
        )),
    }
}

/// Where the library is: beside the saved hosts.
pub(crate) fn path(env: &Env) -> Result<PathBuf, (Exit, String)> {
    env.hosts
        .as_deref()
        .and_then(Path::parent)
        .map(|dir| dir.join(FILE))
        .ok_or((Exit::Failed, "layout: no config directory".into()))
}

fn load(file: &Path) -> Result<Library, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Library::parse(&text).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Library::default()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// Written whole to a sibling and renamed over, so a reader never sees half.
fn store(file: &Path, library: &Library) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", file.display());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    // Its own temporary file, made fresh, so two writers never share one.
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| f.write_all(library.text().as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, file));
    if written.is_err() {
        let _gone = std::fs::remove_file(&tmp);
    }
    written.map_err(fail)
}

/// The commands that need no server: `list`, `show` and `delete`.
pub(crate) fn offline(
    command: &LayoutCommand,
    env: &Env,
    json: bool,
    out: &mut dyn Write,
) -> Result<(), (Exit, String)> {
    let failed = |e: String| (Exit::Failed, e);
    let file = path(env)?;
    let mut library = load(&file).map_err(failed)?;
    let mut line = |text: String| writeln!(out, "{text}").map_err(|e| failed(e.to_string()));
    match command {
        LayoutCommand::List => library.0.iter().try_for_each(|(name, shape)| {
            line(match json {
                true => format!(r#"{{"name":"{name}","shape":"{shape}"}}"#),
                false => format!("{name} {shape}"),
            })
        }),
        LayoutCommand::Show(name) => {
            let shape = library.get(name).map_err(failed)?;
            line(shape.diagram(DIAGRAM.0, DIAGRAM.1))
        }
        LayoutCommand::Delete(name) => {
            library.remove(name).map_err(failed)?;
            store(&file, &library).map_err(failed)
        }
        LayoutCommand::Save { .. } | LayoutCommand::Apply { .. } => {
            Err(failed("layout: save and apply need a server".into()))
        }
    }
}

const NEEDED: Features = Features::INSPECT
    .union(Features::LAYOUT)
    .union(Features::LAYOUT_EDIT);
/// What `layout apply` asks for: `close-window` takes a failed build back
/// whole, and a server without it is still served (D595).
const WANTED: Features = NEEDED.union(Features::CLOSE_WINDOW);

impl<S: std::io::Read + Write> Session<'_, S> {
    /// `layout save NAME`: the window's shape, under `name`.
    pub(crate) fn layout_save(
        &mut self,
        file: &Path,
        name: &str,
        window: Option<Uuid>,
    ) -> Result<Exit, Failure> {
        let failed = Failure::Failed;
        valid(name).map_err(failed)?;
        let window = window
            .ok_or_else(|| Failure::Failed("layout save: name a window with --window".into()))?;
        let (features, _) = self.hello(NEEDED, None)?;
        let entries = self.list(features, 1)?;
        let layout = entries
            .iter()
            .find_map(|e| match e {
                Entry::Window {
                    window: w, layout, ..
                } if w.uuid() == window => Some(layout),
                _ => None,
            })
            .ok_or_else(|| Failure::Missing("layout save: no such window".into()))?
            .as_ref()
            .ok_or_else(|| Failure::Failed("layout save: the window has no blocks".into()))?;
        let mut library = load(file).map_err(Failure::Failed)?;
        library.set(name, layout.shape()).map_err(Failure::Failed)?;
        store(file, &library).map_err(Failure::Failed)?;
        self.line(&format!("{name} {}", layout.shape()))?;
        Ok(Exit::Ok)
    }

    /// `layout apply NAME`: a new window in `session` with a block for each
    /// pane, split as the shape says. Prints the window's id.
    pub(crate) fn layout_apply(
        &mut self,
        file: &Path,
        name: &str,
        session: Option<Uuid>,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        let library = load(file).map_err(Failure::Failed)?;
        let shape = library.get(name).map_err(Failure::Failed)?.clone();
        let (features, _) = self.hello(WANTED, None)?;
        if !features.contains(NEEDED) {
            return Err(Failure::Failed(
                "layout apply: this server cannot edit layouts".into(),
            ));
        }
        let entries = self.list(features, 1)?;
        let session = self.session_for(&entries, session)?;
        let mut made = Made::default();
        let built = self.build(&shape, name, session, &mut made);
        let window = match built {
            Ok(window) => window,
            Err(failure) => {
                // The original failure, as it was; what was taken back (or
                // not) is said on its own line.
                if let Some(left) = self.take_back(made, features) {
                    // Nothing better to do if stderr itself is gone.
                    let _ = writeln!(err, "rusty-mux-ctl: layout apply: {left}");
                }
                return Err(failure);
            }
        };
        self.line(&match self.json {
            true => format!(r#"{{"window":"{window}"}}"#),
            false => window.to_string(),
        })?;
        Ok(Exit::Ok)
    }

    /// Takes back what a failed apply made: the window with its blocks if
    /// the server can close a window, otherwise the blocks. Says what is
    /// left, and only what was confirmed.
    fn take_back(&mut self, made: Made, features: Features) -> Option<String> {
        let window = made.window?;
        if features.contains(Features::CLOSE_WINDOW) {
            let req = 1_000;
            let closed = self
                .conn
                .send(&Message::CloseWindow {
                    req,
                    window: WindowId::from_uuid(window),
                })
                .map_err(Failure::from)
                .and_then(|()| self.reply(req, req, "close-window"));
            return leftover(
                window,
                Undone::Window(closed.map(drop).map_err(|e| why(&e))),
            );
        }
        let mut unconfirmed = 0;
        for (req, block) in (1_001..).zip(made.blocks.into_iter().rev()) {
            let closed = self
                .conn
                .send(&Message::CloseBlock { req, block })
                .map_err(Failure::from)
                .and_then(|()| self.reply(req, req, "close-block"));
            unconfirmed += usize::from(closed.is_err());
        }
        leftover(window, Undone::Blocks { unconfirmed })
    }

    /// A new window in `session` with `shape`'s panes, everything it makes
    /// noted in `made` as it goes so a failure can take it back.
    fn build(
        &mut self,
        shape: &Shape,
        name: &str,
        session: Uuid,
        made: &mut Made,
    ) -> Result<Uuid, Failure> {
        let (cols, rows) = room(shape)?;
        let size = Size::new(cols, rows).map_err(|e| Failure::Failed(e.to_string()))?;
        let mut req = 1;
        let mut ask = |this: &mut Self, label: &str, message: &dyn Fn(u64) -> Message| {
            req += 1;
            this.conn.send(&message(req))?;
            this.reply(req, req, label)
        };
        let window = created(ask(self, "create-window", &|req| Message::CreateWindow {
            req,
            session: SessionId::from_uuid(session),
            name: name.to_owned(),
        })?)?;
        made.window = Some(window);
        let first = created(ask(self, "create-block", &|req| Message::CreateBlock {
            req,
            window: WindowId::from_uuid(window),
            size,
            launch: Launch::default(),
        })?)?;
        let first = BlockId::from_uuid(first);
        made.blocks.push(first);
        let mut blocks = vec![first; shape.panes()];
        for step in shape.steps() {
            let (of, side) = (blocks[step.of], side_of(step.axis));
            let new = created(ask(self, "split", &|req| Message::Split {
                req,
                block: of,
                side,
                launch: Launch::default(),
            })?)?;
            let new = BlockId::from_uuid(new);
            made.blocks.push(new);
            blocks[step.new] = new;
            ask(self, "resize-split", &|req| Message::ResizeSplit {
                req,
                block: of,
                axis: step.axis,
                share: step.share,
            })?;
        }
        Ok(window)
    }

    /// The session to build in: the one asked for, the one this runs in, or
    /// the only one there is.
    fn session_for(&self, entries: &[Entry], asked: Option<Uuid>) -> Result<Uuid, Failure> {
        let mut sessions = entries.iter().filter_map(|e| match e {
            Entry::Session { session, .. } => Some(session.uuid()),
            _ => None,
        });
        asked
            .or(self.here)
            .or_else(|| sessions.next().filter(|_| sessions.next().is_none()))
            .ok_or_else(|| Failure::Failed("layout apply: name a session with --session".into()))
    }
}

/// What a failed apply's clean-up did.
enum Undone {
    /// `close-window`: the server's answer, or why there was none.
    Window(Result<(), String>),
    /// An older server: its blocks were closed, `unconfirmed` of them
    /// without an answer; the window stays.
    Blocks { unconfirmed: usize },
}

/// What is left of a failed apply's window, said only as far as it was
/// confirmed; `None` when it is gone.
fn leftover(window: Uuid, undone: Undone) -> Option<String> {
    match undone {
        Undone::Window(Ok(())) => None,
        Undone::Window(Err(why)) => {
            Some(format!("window {window} was not confirmed closed: {why}"))
        }
        Undone::Blocks { unconfirmed: 0 } => Some(format!(
            "window {window} is empty: this server cannot close a window"
        )),
        Undone::Blocks { unconfirmed } => Some(format!(
            "window {window} may still hold {unconfirmed} block(s) that were not confirmed \
             closed: this server cannot close a window"
        )),
    }
}

/// A failure in words.
fn why(failure: &Failure) -> String {
    match failure {
        Failure::Failed(why) | Failure::Missing(why) => why.clone(),
        Failure::TimedOut => "timed out".into(),
        Failure::Unreachable(e) => e.to_string(),
    }
}

/// What `layout apply` has made so far, for taking it back.
#[derive(Default)]
struct Made {
    window: Option<Uuid>,
    blocks: Vec<BlockId>,
}

/// The side a new pane goes on to be a split's second child.
fn side_of(axis: rusty_mux_core::Axis) -> Side {
    match axis {
        rusty_mux_core::Axis::Columns => Side::Right,
        rusty_mux_core::Axis::Rows => Side::Down,
    }
}

fn created(reply: crate::Reply) -> Result<Uuid, Failure> {
    match reply {
        crate::Reply::Done {
            created: Some(id), ..
        } => Ok(id),
        _ => Err(Failure::Failed("layout apply: no id came back".into())),
    }
}

/// The first block's size: [`FIRST`], or more where the shape's chains of
/// second children need it; the server resizes it when a client attaches.
fn room(shape: &Shape) -> Result<(u16, u16), Failure> {
    let (cols, rows) = shape.room();
    let fit = |need: u32, least: u16| {
        let size = need.max(u32::from(least));
        u16::try_from(size).ok().filter(|s| *s <= MAX_ROOM)
    };
    fit(cols, FIRST.0)
        .zip(fit(rows, FIRST.1))
        .ok_or_else(|| Failure::Failed("layout apply: the shape nests too deep to build".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(text: &str) -> Shape {
        text.parse().unwrap()
    }

    #[test]
    fn the_file_round_trips_and_sorts() {
        let text = "wide cols50(_,_)\nstack rows30(_,_)\n";
        let library = Library::parse(text).unwrap();
        assert_eq!(library.text(), "stack rows30(_,_)\nwide cols50(_,_)\n");
        assert_eq!(library.get("wide"), Ok(&shape("cols50(_,_)")));
    }

    #[test]
    fn comments_and_blank_lines_are_skipped() {
        let library = Library::parse("# mine\n\nwide cols50(_,_)\n").unwrap();
        assert_eq!(library.0.len(), 1);
    }

    #[test]
    fn a_bad_line_names_its_number() {
        for (text, line) in [
            ("wide\n", "line 1"),
            ("ok _\nBad _\n", "line 2"),
            ("wide cols0(_,_)\n", "line 1: not a shape"),
        ] {
            let e = Library::parse(text).unwrap_err();
            assert!(e.starts_with(line), "{e}");
        }
    }

    #[test]
    fn names_are_checked_on_save_and_missing_ones_refused() {
        let mut library = Library::default();
        assert!(library.set("Bad Name", shape("_")).is_err());
        assert!(library.set(&"x".repeat(MAX_NAME + 1), shape("_")).is_err());
        assert!(library.set("a-b_1", shape("_")).is_ok());
        assert!(library.get("none").is_err());
        assert!(library.remove("none").is_err());
        assert!(library.remove("a-b_1").is_ok());
    }

    #[test]
    fn a_closed_window_leaves_nothing_to_say() {
        assert_eq!(leftover(Uuid::nil(), Undone::Window(Ok(()))), None);
    }

    #[test]
    fn an_unconfirmed_window_close_is_not_called_a_close() {
        let said = leftover(Uuid::nil(), Undone::Window(Err("disconnected".into()))).unwrap();
        assert!(said.contains(&Uuid::nil().to_string()), "{said}");
        assert!(
            said.contains("not confirmed closed: disconnected"),
            "{said}"
        );
        assert!(!said.contains("empty"), "{said}");
    }

    /// An old server whose block closes were not all answered: the window is
    /// not claimed empty.
    #[test]
    fn unconfirmed_old_server_cleanup_does_not_claim_an_empty_window() {
        let said = leftover(Uuid::nil(), Undone::Blocks { unconfirmed: 2 }).unwrap();
        assert!(said.contains("may still hold 2 block(s)"), "{said}");
        assert!(!said.contains("is empty"), "{said}");
    }

    #[test]
    fn a_confirmed_old_server_cleanup_says_the_window_is_empty() {
        let said = leftover(Uuid::nil(), Undone::Blocks { unconfirmed: 0 }).unwrap();
        assert!(said.contains("is empty"), "{said}");
    }
}
