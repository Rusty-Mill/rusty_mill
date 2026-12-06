//! Key sequences and key tables (C43): what the terminal and GUI clients do
//! with keys the user bound in the config's `binds`.
//!
//! No I/O. [`decode`] turns terminal bytes into [`Key`]s, a [`Keymap`]
//! is the checked bindings, and a [`Matcher`] walks them one key at a
//! time: a sequence such as `ctrl+b>c` stays [`Step::Pending`] until it
//! ends, and a table is a mode (`table:resize` enters it, `table:` leaves,
//! Esc cancels either). Keys that match nothing in the root table are
//! [`Step::Miss`]es the client types into the block as it always did.

use std::collections::BTreeSet;

use rusty_mux_script::{Bind, CLIENT_PREFIX, ROOT, TABLE_PREFIX};

/// One key, by its config name: `ctrl+b`, `alt+x`, `c`, `H`, `enter`,
/// `tab`, `esc`, `space`, `backspace`, `up`, `down`, `left` or `right`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key(String);

impl Key {
    /// A key named as the config names it; `None` if it names nothing.
    pub fn parse(name: &str) -> Option<Key> {
        rusty_mux_script::canonical_key(name).map(Key)
    }

    /// The name, as the config writes it.
    pub fn name(&self) -> &str {
        &self.0
    }
}

/// The keys in `bytes`, each with the bytes it came from, and how many
/// bytes at the end are the start of a key still to come (`ESC [`): keep
/// them and prepend them to the next read. A lone ESC at the end is Esc (a settled read, see [`first`]).
pub fn decode(bytes: &[u8]) -> (Vec<(Key, Vec<u8>)>, usize) {
    let mut keys = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let Some((name, len)) = one(rest) else {
            return (keys, rest.len());
        };
        keys.push((Key(name), rest[..len].to_vec()));
        at += len;
    }
    (keys, 0)
}

/// The first key of `rest` and the bytes it took, or `None` if more bytes
/// are needed to tell (`rest` is not empty).
///
/// A read is not a key boundary: an ESC at the end may start an arrow or
/// an Alt key whose rest is in the next read, so it is held (`None`) until
/// `settled`, when the input has stayed quiet and it is Esc. A settled
/// read also takes an unfinished sequence as one unnamed key, which no
/// binding matches and which is typed to the block as it came.
pub fn first(rest: &[u8], settled: bool) -> Option<(Key, usize)> {
    match one(rest) {
        Some(_) if rest == [0x1b] && !settled => None,
        Some((name, len)) => Some((Key(name), len)),
        None if settled => Some((Key(String::new()), rest.len())),
        None => None,
    }
}

fn one(rest: &[u8]) -> Option<(String, usize)> {
    let b = rest[0];
    if b != 0x1b {
        return plain(rest);
    }
    match rest.get(1) {
        None => Some(("esc".to_owned(), 1)),
        Some(b'[' | b'O') => {
            let end = rest[2..].iter().position(|b| (0x40..=0x7e).contains(b))? + 3;
            let name = match (rest[1], &rest[2..end]) {
                (_, b"A") => "up",
                (_, b"B") => "down",
                (_, b"C") => "right",
                (_, b"D") => "left",
                _ => "",
            };
            Some((name.to_owned(), end))
        }
        Some(_) => {
            let (name, len) = plain(&rest[1..])?;
            let alt = match name.as_str() {
                "" => String::new(),
                n if n.starts_with("ctrl+") => format!("ctrl+alt+{}", &n["ctrl+".len()..]),
                n => format!("alt+{n}"),
            };
            Some((alt, len + 1))
        }
    }
}

/// A key that is not an escape sequence; an unnamed one has an empty name,
/// which no binding matches.
fn plain(rest: &[u8]) -> Option<(String, usize)> {
    let b = rest[0];
    let name = match b {
        b'\r' => "enter".to_owned(),
        b'\t' => "tab".to_owned(),
        b' ' => "space".to_owned(),
        0x7f | 0x08 => "backspace".to_owned(),
        0x01..=0x1a => format!("ctrl+{}", char::from(b + 0x60)),
        0x1c..=0x1f => format!("ctrl+{}", char::from(b + 0x40)),
        0x21..=0x7e => char::from(b).to_string(),
        _ => String::new(),
    };
    if b < 0x80 {
        return Some((name, 1));
    }
    let len = match b {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    };
    let have = len.min(rest.len());
    // A valid start of a character whose end is in the next read.
    if have < len && std::str::from_utf8(&rest[..have]).is_err_and(|e| e.error_len().is_none()) {
        return None;
    }
    match std::str::from_utf8(&rest[..have]) {
        Ok(text) => Some((text.to_owned(), have)),
        Err(_) => Some((String::new(), 1)),
    }
}

/// A config file's text, empty when it is missing; the most the readers
/// accept, as the server reads it.
fn read_or_empty(path: &std::path::Path) -> Result<String, String> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut text = String::new();
    file.take(rusty_mux_script::overlay::MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match text.len() as u64 > rusty_mux_script::overlay::MAX_BYTES {
        true => Err(format!("{}: too large", path.display())),
        false => Ok(text),
    }
}

/// What a binding does once its sequence is typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// One of [`rusty_mux_script::CLIENT_ACTIONS`], run by the client.
    Client(String),
    /// Enter a key table.
    Enter(String),
    /// Leave the key table.
    Leave,
    /// A script action or catalog method with its arguments, run on the
    /// server.
    Run {
        action: String,
        args: Vec<(String, String)>,
    },
}

impl Target {
    /// What the target is called in a hint.
    pub fn label(&self) -> String {
        match self {
            Target::Client(name) => name.clone(),
            Target::Enter(table) => format!("mode {table}"),
            Target::Leave => "leave mode".to_owned(),
            Target::Run { action, .. } => action.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    table: String,
    keys: Vec<Key>,
    keep: bool,
    target: Target,
}

/// The checked bindings of a config.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    entries: Vec<Entry>,
}

impl Keymap {
    /// The keymap of a config's `binds`; the error names the binding.
    pub fn new(binds: &[Bind]) -> Result<Keymap, String> {
        let mut entries = Vec::new();
        for bind in binds {
            // A chord this client cannot type (a GUI `cmd+shift+l` in a
            // shared config) leaves the other bindings alone.
            let Some(keys) = bind
                .keys
                .split('>')
                .map(Key::parse)
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let target = match bind.action.as_str() {
                own if own.starts_with(CLIENT_PREFIX) => {
                    Target::Client(own[CLIENT_PREFIX.len()..].to_owned())
                }
                "table:" => Target::Leave,
                to if to.starts_with(TABLE_PREFIX) => {
                    Target::Enter(to[TABLE_PREFIX.len()..].to_owned())
                }
                action => Target::Run {
                    action: action.to_owned(),
                    args: bind.args.clone(),
                },
            };
            entries.push(Entry {
                table: bind.table.clone(),
                keys,
                keep: bind.keep,
                target,
            });
        }
        let entered: BTreeSet<&str> = entries
            .iter()
            .filter_map(|e| match &e.target {
                Target::Enter(table) => Some(table.as_str()),
                _ => None,
            })
            .collect();
        match entries
            .iter()
            .find(|e| e.table != ROOT && !entered.contains(e.table.as_str()))
        {
            Some(e) => Err(format!("table `{}` is never entered", e.table)),
            None => Ok(Keymap { entries }),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The keymap of the config file `var("RUSTY_MUX_CONFIG")` or the
    /// default path names, with its settings overlay laid over it as the
    /// server and `rusty-mux-ctl` read it; empty when neither file exists.
    /// The error names the file and the problems.
    pub fn load(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Result<Keymap, String> {
        let Some(path) = rusty_mux_script::default_path(&var) else {
            return Ok(Keymap::default());
        };
        let overlay_path = rusty_mux_script::overlay::path(&var, Some(&path));
        let (file, overlay) = (
            read_or_empty(&path)?,
            overlay_path.map_or(Ok(String::new()), |p| read_or_empty(&p))?,
        );
        if file.trim().is_empty() && overlay.trim().is_empty() {
            return Ok(Keymap::default());
        }
        let text = rusty_mux_script::overlay::merge(&file, &overlay)?;
        Keymap::from_json(&text).map_err(|e| {
            let lines: Vec<String> = e
                .lines()
                .map(|l| format!("{}: {l}", path.display()))
                .collect();
            lines.join("\n")
        })
    }

    /// The keymap of the `binds` in config `text`; the error is one line
    /// per problem.
    pub fn from_json(text: &str) -> Result<Keymap, String> {
        let config = rusty_mux_script::parse(text).map_err(|problems| {
            let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
            lines.join("\n")
        })?;
        Keymap::new(&config.binds)
    }

    /// The keys that may come next in `table` after `pending`, with what
    /// each does when it ends a sequence: what a hint shows.
    pub fn next<'a>(&'a self, table: &str, pending: &[Key]) -> Vec<(&'a Key, Option<&'a Target>)> {
        let mut next: Vec<(&Key, Option<&Target>)> = Vec::new();
        for e in self.under(table, pending) {
            let key = &e.keys[pending.len()];
            let end = (e.keys.len() == pending.len() + 1).then_some(&e.target);
            match next.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = slot.1.or(end),
                None => next.push((key, end)),
            }
        }
        next
    }

    fn under<'a, 'b>(
        &'a self,
        table: &'b str,
        pending: &'b [Key],
    ) -> impl Iterator<Item = &'a Entry> + 'b
    where
        'a: 'b,
    {
        self.entries
            .iter()
            .filter(move |e| e.table == table && e.keys.starts_with(pending))
    }
}

/// What a key did to the sequence being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A sequence is under way; the key is held back.
    Pending,
    /// A sequence ended.
    Hit(Target),
    /// Not a binding: type `0` into the block (empty in a table, where a
    /// stray key means nothing, and when the sequence was cancelled).
    Miss(Vec<u8>),
}

/// Where the user is in the bindings: the table and the keys held back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matcher {
    table: String,
    pending: Vec<(Key, Vec<u8>)>,
}

impl Default for Matcher {
    fn default() -> Self {
        Matcher {
            table: ROOT.to_owned(),
            pending: Vec::new(),
        }
    }
}

impl Matcher {
    /// The table the next key is looked up in.
    pub fn table(&self) -> &str {
        &self.table
    }

    /// The keys of the sequence so far.
    pub fn pending(&self) -> Vec<Key> {
        self.pending.iter().map(|(k, _)| k.clone()).collect()
    }

    /// Whether a key is held back or a table entered, so a hint shows.
    pub fn is_active(&self) -> bool {
        self.table != ROOT || !self.pending.is_empty()
    }

    /// Ends the input: the bytes of a sequence held back in the root table,
    /// which no key will complete, and the matcher reset.
    pub fn flush(&mut self) -> Vec<u8> {
        let held = match self.table == ROOT {
            true => self.pending.iter().flat_map(|(_, r)| r.clone()).collect(),
            false => Vec::new(),
        };
        *self = Matcher::default();
        held
    }

    /// Takes one key typed as `raw`.
    pub fn feed(&mut self, map: &Keymap, key: Key, raw: &[u8]) -> Step {
        let cancel = key.name() == "esc" && self.is_active();
        if cancel {
            *self = Matcher::default();
            return Step::Miss(Vec::new());
        }
        let mut seq: Vec<Key> = self.pending();
        seq.push(key);
        let mut found = None;
        let mut longer = false;
        for e in map.under(&self.table, &seq) {
            match e.keys.len() == seq.len() {
                true => found = Some(e),
                false => longer = true,
            }
        }
        if let (Some(e), false) = (found, longer) {
            let (target, keep) = (e.target.clone(), e.keep);
            let stay = match &target {
                Target::Enter(table) => table.clone(),
                Target::Leave => ROOT.to_owned(),
                _ if keep => self.table.clone(),
                _ => ROOT.to_owned(),
            };
            *self = Matcher {
                table: stay,
                pending: Vec::new(),
            };
            return Step::Hit(target);
        }
        if longer {
            self.pending
                .push((seq.pop().unwrap_or(Key(String::new())), raw.to_vec()));
            return Step::Pending;
        }
        let typed = match self.table == ROOT {
            true => [
                self.pending.iter().flat_map(|(_, r)| r.clone()).collect(),
                raw.to_vec(),
            ]
            .concat(),
            false => Vec::new(),
        };
        *self = Matcher::default();
        Step::Miss(typed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bind(keys: &str, table: &str, action: &str, keep: bool) -> Bind {
        Bind {
            keys: keys.to_owned(),
            table: table.to_owned(),
            keep,
            action: action.to_owned(),
            args: Vec::new(),
        }
    }

    #[test]
    fn a_lone_esc_is_held_until_the_input_settles() {
        assert_eq!(first(b"\x1b", false), None);
        assert_eq!(
            first(b"\x1b", true).map(|(k, n)| (k.name().to_owned(), n)),
            Some(("esc".into(), 1))
        );
        // Unsplit, it is already an arrow or an Alt key.
        assert_eq!(
            first(b"\x1b[A", false).map(|(k, n)| (k.name().to_owned(), n)),
            Some(("up".into(), 3))
        );
        assert_eq!(
            first(b"\x1bx", false).map(|(k, n)| (k.name().to_owned(), n)),
            Some(("alt+x".into(), 2))
        );
    }

    #[test]
    fn an_unfinished_sequence_settles_as_one_unnamed_key() {
        assert_eq!(first(b"\x1b[", false), None);
        let (key, len) = first(b"\x1b[", true).expect("settled");
        assert_eq!((key.name(), len), ("", 2));
        assert_eq!(first(b"\xc3", false), None);
        assert_eq!(first(b"\xc3", true).map(|(_, n)| n), Some(1));
    }

    #[test]
    fn flush_gives_back_the_held_root_sequence_only() {
        let map = map();
        let mut m = Matcher::default();
        let (key, len) = first(b"\x02", true).expect("key");
        assert!(matches!(m.feed(&map, key, &b"\x02"[..len]), Step::Pending));
        assert_eq!(m.flush(), b"\x02");
        assert!(!m.is_active());
        // A mode holds nothing to type.
        let (key, len) = first(b"\x12", true).expect("key");
        m.feed(&map, key, &b"\x12"[..len]);
        assert!(m.is_active());
        assert_eq!(m.flush(), b"");
        assert!(!m.is_active());
    }

    fn map() -> Keymap {
        Keymap::new(&[
            bind("ctrl+b>c", ROOT, "new-window", false),
            bind("ctrl+b>d", ROOT, "client:detach", false),
            bind("ctrl+r", ROOT, "table:resize", false),
            bind("h", "resize", "client:focus-left", true),
            bind("esc", "resize", "table:", false),
        ])
        .expect("valid")
    }

    fn type_in(m: &mut Matcher, map: &Keymap, bytes: &[u8]) -> Vec<Step> {
        let (keys, rest) = decode(bytes);
        assert_eq!(rest, 0);
        keys.into_iter()
            .map(|(k, raw)| m.feed(map, k, &raw))
            .collect()
    }

    #[test]
    fn keys_are_named_from_bytes_and_config() {
        let (keys, rest) = decode(b"a\x02H\r\x1b[A\x1bx\x1b\xc3\xa9\x00");
        let names: Vec<&str> = keys.iter().map(|(k, _)| k.name()).collect();
        assert_eq!(
            names,
            ["a", "ctrl+b", "H", "enter", "up", "alt+x", "alt+é", ""]
        );
        assert_eq!(rest, 0);
        assert_eq!(decode(b"a\x1b[").1, 2);
        assert_eq!(decode(b"\x1b").0[0].0.name(), "esc");
        for (config, name) in [
            ("Ctrl+B", "ctrl+b"),
            ("alt+ctrl+x", "ctrl+alt+x"),
            ("Return", "enter"),
            ("ctrl++", "ctrl++"),
        ] {
            assert_eq!(
                Key::parse(config).map(|k| k.0).as_deref(),
                Some(name),
                "{config}"
            );
        }
        assert_eq!(Key::parse("ctrl+"), None);
        assert_eq!(Key::parse("hyper+x"), None);
        assert_eq!(Key::parse("ctrl+ctrl+x"), None);
    }

    #[test]
    fn split_characters_and_alt_control_keys_are_one_key() {
        assert_eq!(decode(b"\xc3").1, 1, "half a character waits");
        assert_eq!(decode(b"\xe2\x82").1, 2);
        assert_eq!(
            decode(b"\x1b\x02").0[0].0,
            Key::parse("alt+ctrl+b").unwrap()
        );
        assert_eq!(Key::parse("Ctrl+B"), Key::parse("ctrl+b"));
        for (config, byte) in [
            ("ctrl+i", &b"\t"[..]),
            ("ctrl+m", b"\r"),
            ("ctrl+h", b"\x08"),
            ("ctrl+[", b"\x1b"),
            ("alt+enter", b"\x1b\r"),
            ("alt+tab", b"\x1b\t"),
        ] {
            assert_eq!(
                Some(decode(byte).0[0].0.clone()),
                Key::parse(config),
                "{config}"
            );
        }
    }

    #[test]
    fn a_sequence_is_held_until_it_ends() {
        let (map, mut m) = (map(), Matcher::default());
        let steps = type_in(&mut m, &map, b"\x02c");
        assert_eq!(
            steps,
            [
                Step::Pending,
                Step::Hit(Target::Run {
                    action: "new-window".into(),
                    args: vec![]
                })
            ]
        );
        assert!(!m.is_active());
    }

    #[test]
    fn a_miss_types_the_held_keys() {
        let (map, mut m) = (map(), Matcher::default());
        assert_eq!(
            type_in(&mut m, &map, b"\x02x"),
            [Step::Pending, Step::Miss(b"\x02x".to_vec())]
        );
        assert_eq!(type_in(&mut m, &map, b"q"), [Step::Miss(b"q".to_vec())]);
    }

    #[test]
    fn a_table_is_a_mode_until_it_is_left() {
        let (map, mut m) = (map(), Matcher::default());
        assert_eq!(
            type_in(&mut m, &map, b"\x12")[0],
            Step::Hit(Target::Enter("resize".into()))
        );
        assert_eq!(m.table(), "resize");
        let left = Step::Hit(Target::Client("focus-left".into()));
        assert_eq!(type_in(&mut m, &map, b"hh"), [left.clone(), left]);
        assert_eq!(
            type_in(&mut m, &map, b"z"),
            [Step::Miss(vec![])],
            "a stray key is dropped"
        );
        assert_eq!(m.table(), ROOT);
        type_in(&mut m, &map, b"\x12");
        assert_eq!(
            type_in(&mut m, &map, b"\x1b"),
            [Step::Miss(vec![])],
            "Esc leaves"
        );
        assert_eq!(m.table(), ROOT);
    }

    #[test]
    fn esc_cancels_a_pending_sequence() {
        let (map, mut m) = (map(), Matcher::default());
        assert_eq!(
            type_in(&mut m, &map, b"\x02\x1b"),
            [Step::Pending, Step::Miss(vec![])]
        );
        assert!(!m.is_active());
        assert_eq!(
            type_in(&mut m, &map, b"\x1b"),
            [Step::Miss(b"\x1b".to_vec())],
            "Esc is typed when idle"
        );
    }

    #[test]
    fn hints_list_the_next_keys() {
        let (map, mut m) = (map(), Matcher::default());
        type_in(&mut m, &map, b"\x02");
        let next = map.next(m.table(), &m.pending());
        let names: Vec<&str> = next.iter().map(|(k, _)| k.name()).collect();
        assert_eq!(names, ["c", "d"]);
        assert_eq!(next[1].1, Some(&Target::Client("detach".into())));
    }

    #[test]
    fn an_overlay_replaces_and_supplies_bindings() {
        let dir = std::env::temp_dir().join(format!("keymap-overlay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let config = dir.join("config.json");
        let var =
            |name: &str| (name == "RUSTY_MUX_CONFIG").then(|| config.clone().into_os_string());
        assert!(Keymap::load(var).expect("none").is_empty());
        let base = r#"{"binds": [{"keys": "ctrl+x", "action": "client:close"}]}"#;
        std::fs::write(&config, base).expect("write");
        assert!(!Keymap::load(var).expect("base").is_empty());
        std::fs::write(dir.join("overlay.json"), r#"{"binds": []}"#).expect("write");
        assert!(
            Keymap::load(var).expect("overlay").is_empty(),
            "overlay wins"
        );
        std::fs::remove_file(&config).expect("rm");
        std::fs::write(
            dir.join("overlay.json"),
            r#"{"binds": [{"keys": "ctrl+y", "action": "client:close"}]}"#,
        )
        .expect("write");
        assert!(!Keymap::load(var).expect("overlay only").is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_table_nobody_enters_is_refused() {
        let err = Keymap::new(&[bind("h", "lost", "client:close", false)]).unwrap_err();
        assert_eq!(err, "table `lost` is never entered");
        let kept = Keymap::new(&[
            bind("cmd+shift+l", ROOT, "client:close", false),
            bind("ctrl+x", ROOT, "client:close", false),
        ])
        .expect("valid");
        assert_eq!(
            kept.next(ROOT, &[]).len(),
            1,
            "only the typable chord stays"
        );
    }
}
