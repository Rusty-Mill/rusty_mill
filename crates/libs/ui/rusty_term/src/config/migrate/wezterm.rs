//! WezTerm's `wezterm.lua`, read as text and never run (C60, D681).
//!
//! Lua is a program, so only what can be read without evaluating anything is
//! mapped: top-level `config.NAME = literal` assignments, where a literal is a
//! number, a quoted string or a table of those. Anything inside a
//! `function`, `if`, `for`, `while`, `do` or `repeat` block, any call,
//! concatenation or variable, and any key assigned twice is listed and maps
//! nothing.

use std::collections::HashMap;

use super::{ANSI, Mapped, colour, font_size, opacity, toml_string};

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Id(String),
    Num(String),
    Str(String),
    /// A string that is not decoded (long string, unknown escape).
    BadStr,
    P(String),
}

/// One literal. `Bad` is anything that is not a plain number, string or table.
#[derive(Debug, Clone, PartialEq)]
enum Val {
    Num(String),
    Str(String),
    Table(Vec<(Option<String>, Val)>),
    Bad,
}

enum Item {
    Set(usize, String, Val),
    Skip(usize, &'static str),
}

/// The `=` of a long bracket, `[==[`: its level, when `c` starts one at `i`.
fn long_open(c: &[char], i: usize) -> Option<usize> {
    if c.get(i) != Some(&'[') {
        return None;
    }
    let level = c[i + 1..].iter().take_while(|&&x| x == '=').count();
    (c.get(i + 1 + level) == Some(&'[')).then_some(level)
}

/// Index after the `]==]` that closes a long bracket of `level`, from `i`.
fn long_end(c: &[char], mut i: usize, level: usize, line: &mut usize) -> usize {
    while i < c.len() {
        if c[i] == '\n' {
            *line += 1;
        }
        let closes = c[i] == ']'
            && c[i + 1..].iter().take_while(|&&x| x == '=').count() == level
            && c.get(i + 1 + level) == Some(&']');
        if closes {
            return i + level + 2;
        }
        i += 1;
    }
    c.len()
}

fn lex(text: &str) -> Vec<(Tok, usize)> {
    let c: Vec<char> = text.chars().collect();
    let (mut out, mut i, mut line) = (Vec::new(), 0, 1);
    while i < c.len() {
        let ch = c[i];
        let start = line;
        if ch == '\n' {
            line += 1;
            i += 1;
        } else if ch.is_whitespace() {
            i += 1;
        } else if ch == '-' && c.get(i + 1) == Some(&'-') {
            i += 2;
            match long_open(&c, i) {
                Some(level) => i = long_end(&c, i + level + 2, level, &mut line),
                None => {
                    while i < c.len() && c[i] != '\n' {
                        i += 1;
                    }
                }
            }
        } else if ch.is_alphabetic() || ch == '_' {
            let s = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push((Tok::Id(c[s..i].iter().collect()), start));
        } else if ch.is_ascii_digit()
            || (ch == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let s = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '.') {
                i += 1;
            }
            out.push((Tok::Num(c[s..i].iter().collect()), start));
        } else if ch == '"' || ch == '\'' {
            i += 1;
            let (mut s, mut ok) = (String::new(), true);
            while i < c.len() && c[i] != ch && c[i] != '\n' {
                if c[i] == '\\' {
                    i += 1;
                    match c.get(i) {
                        Some('\\') => s.push('\\'),
                        Some('"') => s.push('"'),
                        Some('\'') => s.push('\''),
                        Some('n') => s.push('\n'),
                        Some('t') => s.push('\t'),
                        _ => ok = false,
                    }
                } else {
                    s.push(c[i]);
                }
                i += 1;
            }
            let closed = c.get(i) == Some(&ch);
            i += usize::from(closed);
            out.push((
                if ok && closed {
                    Tok::Str(s)
                } else {
                    Tok::BadStr
                },
                start,
            ));
        } else if let Some(level) = long_open(&c, i) {
            i = long_end(&c, i + level + 2, level, &mut line);
            out.push((Tok::BadStr, start));
        } else {
            let three: String = c[i..c.len().min(i + 3)].iter().collect();
            let two: String = c[i..c.len().min(i + 2)].iter().collect();
            let p = if three == "..." {
                three
            } else if ["..", "==", "~=", "<=", ">=", "::"].contains(&two.as_str()) {
                two
            } else {
                ch.to_string()
            };
            i += p.chars().count();
            out.push((Tok::P(p), start));
        }
    }
    out
}

struct Parser {
    t: Vec<(Tok, usize)>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i).map(|(t, _)| t)
    }

    fn is_p(&self, p: &str) -> bool {
        matches!(self.peek(), Some(Tok::P(x)) if x == p)
    }

    fn id(&self) -> Option<&str> {
        match self.peek() {
            Some(Tok::Id(s)) => Some(s),
            _ => None,
        }
    }

    /// Skips from an opening `(`, `{` or `[` through its match.
    fn skip_group(&mut self) {
        let mut depth = 0usize;
        while let Some(t) = self.peek() {
            if let Tok::P(p) = t {
                match p.as_str() {
                    "(" | "{" | "[" => depth += 1,
                    ")" | "}" | "]" => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            self.i += 1;
            if depth == 0 {
                return;
            }
        }
    }

    /// A name, a `.field` chain and call arguments: not a literal.
    fn skip_expr_tail(&mut self) {
        while self.i < self.t.len() {
            if self.is_p(".") || self.is_p(":") {
                self.i += 2;
            } else if self.is_p("(") || self.is_p("{") || self.is_p("[") {
                self.skip_group();
            } else if matches!(self.peek(), Some(Tok::Str(_) | Tok::BadStr)) {
                self.i += 1;
            } else {
                return;
            }
        }
    }

    fn value(&mut self) -> Val {
        let v = match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.i += 1;
                Val::Num(n)
            }
            Some(Tok::Str(s)) => {
                self.i += 1;
                Val::Str(s)
            }
            Some(Tok::BadStr) => {
                self.i += 1;
                Val::Bad
            }
            Some(Tok::P(p)) if p == "{" => self.table(),
            Some(Tok::Id(k)) if k == "function" => {
                self.i += 1;
                self.skip_block(1, false);
                return Val::Bad;
            }
            _ => {
                self.i += 1;
                self.skip_expr_tail();
                return Val::Bad;
            }
        };
        // An operator after the literal makes it part of an expression.
        let more = matches!(self.peek(), Some(Tok::P(p))
            if ["..", "+", "-", "*", "/", "%", "^", "(", ".", ":", "[", "==", "~=", "<", ">", "<=", ">="].contains(&p.as_str()))
            || matches!(self.id(), Some("and" | "or"));
        if more {
            self.skip_expr_tail();
            return Val::Bad;
        }
        v
    }

    fn table(&mut self) -> Val {
        self.i += 1;
        let mut items = Vec::new();
        while self.i < self.t.len() && !self.is_p("}") {
            if self.is_p(",") || self.is_p(";") {
                self.i += 1;
                continue;
            }
            let named = matches!(
                (self.t.get(self.i), self.t.get(self.i + 1)),
                (Some((Tok::Id(_), _)), Some((Tok::P(p), _))) if p == "="
            );
            if named {
                let name = self.id().map(str::to_owned);
                self.i += 2;
                items.push((name, self.value()));
            } else if let (Some((Tok::P(o), _)), Some((Tok::Str(k), _)), Some((Tok::P(c), _))) = (
                self.t.get(self.i),
                self.t.get(self.i + 1),
                self.t.get(self.i + 2),
            ) && o == "["
                && c == "]"
                && matches!(self.t.get(self.i + 3), Some((Tok::P(e), _)) if e == "=")
            {
                // `['name'] = v` is the same entry as `name = v`.
                let name = k.clone();
                self.i += 4;
                items.push((Some(name), self.value()));
            } else if self.is_p("[") {
                self.skip_group();
                if self.is_p("=") {
                    self.i += 1;
                }
                // An explicit `[key]` is not a list item: no setting takes it.
                items.push((Some("[key]".to_owned()), self.value()));
            } else {
                items.push((None, self.value()));
            }
        }
        self.i += 1;
        Val::Table(items)
    }

    /// Skips a block opened `depth` deep, to its `end` (or `until`).
    fn skip_block(&mut self, mut depth: usize, mut pending_do: bool) {
        while depth > 0 && self.i < self.t.len() {
            if let Some(k) = self.id() {
                match k {
                    "function" | "if" | "repeat" => depth += 1,
                    "for" | "while" => {
                        depth += 1;
                        pending_do = true;
                    }
                    "do" if pending_do => pending_do = false,
                    "do" => depth += 1,
                    "end" | "until" => depth -= 1,
                    _ => {}
                }
            }
            self.i += 1;
        }
    }
}

/// The top-level `config.a.b = literal` assignments, and the blocks skipped.
fn scan(text: &str) -> Vec<Item> {
    let mut p = Parser { t: lex(text), i: 0 };
    let mut items = Vec::new();
    while p.i < p.t.len() {
        let line = p.t[p.i].1;
        let Some(word) = p.id().map(str::to_owned) else {
            p.i += 1;
            continue;
        };
        let block = matches!(
            word.as_str(),
            "function" | "if" | "for" | "while" | "do" | "repeat"
        );
        if block {
            let pending = matches!(word.as_str(), "for" | "while");
            p.i += 1;
            // `for` and `while` own their `do`: the block counts once.
            p.skip_block(1, pending);
            items.push(Item::Skip(line, "inside a block: Lua is not run"));
            continue;
        }
        let prev_dot = p.i > 0 && matches!(&p.t[p.i - 1].0, Tok::P(x) if x == "." || x == ":");
        if word != "config" || prev_dot {
            p.i += 1;
            continue;
        }
        let save = p.i;
        let mut path = Vec::new();
        p.i += 1;
        while p.is_p(".") {
            p.i += 1;
            match p.id().map(str::to_owned) {
                Some(n) => path.push(n),
                None => break,
            }
            p.i += 1;
        }
        if path.is_empty() || !p.is_p("=") {
            p.i = save + 1;
            continue;
        }
        p.i += 1;
        let v = p.value();
        items.push(Item::Set(line, path.join("."), v));
    }
    items
}

pub(super) fn wezterm(text: &str) -> Mapped {
    let mut out = Mapped::default();
    let src: Vec<&str> = text.lines().collect();
    let at = |n: usize| src.get(n - 1).map_or("", |l| l.trim());
    let items = scan(text);
    let mut count: HashMap<String, usize> = HashMap::new();
    for item in &items {
        if let Item::Set(_, key, v) = item {
            for t in targets(key, v) {
                *count.entry(t).or_default() += 1;
            }
        }
    }
    // `config.colors = {..}` replaces the whole table: a subfield set before
    // it, or a second whole assignment, is discarded in a way we do not track.
    let at_key = |f: &dyn Fn(&str) -> bool| -> Vec<usize> {
        let sets = items.iter().enumerate();
        sets.filter_map(|(i, it)| matches!(it, Item::Set(_, k, _) if f(k)).then_some(i))
            .collect()
    };
    let whole = at_key(&|k| k == "colors");
    let subs = at_key(&|k| k.starts_with("colors."));
    let replaced = whole.len() > 1 || subs.iter().any(|s| whole.iter().any(|w| s < w));
    let twice = |key: &str, v: &Val| targets(key, v).iter().any(|t| count[t] > 1);
    for item in &items {
        match item {
            Item::Skip(n, why) => out.skip(*n, at(*n), why),
            Item::Set(n, key, _) if replaced && (key == "colors" || key.starts_with("colors.")) => {
                out.skip(
                    *n,
                    at(*n),
                    "a whole `colors` table replaces earlier colour settings",
                )
            }
            Item::Set(n, key, v) if twice(key, v) => out.skip(
                *n,
                at(*n),
                "assigned more than once: no way to know which wins",
            ),
            Item::Set(n, key, v) => set(&mut out, *n, at(*n), key, v),
        }
    }
    out
}

/// The `config.toml` settings an assignment would write, one per write: a
/// setting named twice, in any form, shows up twice.
fn targets(key: &str, v: &Val) -> Vec<String> {
    let one = |t: &str| vec![t.to_owned()];
    match (key, v) {
        ("font_size", _) => one("font_size"),
        ("window_background_opacity", _) => one("opacity"),
        ("default_prog", _) => one("shell"),
        ("colors.foreground", _) => one("foreground"),
        ("colors.background", _) => one("background"),
        ("colors.cursor_bg", _) => one("cursor"),
        ("colors.ansi", _) => (0..8).map(|i| format!("color{i}")).collect(),
        ("colors.brights", _) => (8..16).map(|i| format!("color{i}")).collect(),
        ("colors", Val::Table(t)) => t
            .iter()
            .flat_map(|(name, _)| match name.as_deref() {
                Some("foreground") => one("foreground"),
                Some("background") => one("background"),
                Some("cursor_bg") => one("cursor"),
                Some("ansi") => (0..8).map(|i| format!("color{i}")).collect(),
                Some("brights") => (8..16).map(|i| format!("color{i}")).collect(),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn set(out: &mut Mapped, n: usize, line: &str, key: &str, v: &Val) {
    match (key, v) {
        ("font_size", Val::Num(x)) => font_size(out, n, line, x),
        ("window_background_opacity", Val::Num(x)) => opacity(out, n, line, x),
        ("default_prog", Val::Table(t)) => match t.as_slice() {
            [(None, Val::Str(p))] if !p.is_empty() && !p.contains(char::is_whitespace) => {
                out.set("", "shell", toml_string(p));
            }
            _ => out.skip(n, line, "needs one plain program path"),
        },
        ("colors", Val::Table(t)) => colours(out, n, line, t),
        ("colors.foreground", Val::Str(s)) => colour(out, "foreground", n, line, s),
        ("colors.background", Val::Str(s)) => colour(out, "background", n, line, s),
        ("colors.cursor_bg", Val::Str(s)) => colour(out, "cursor", n, line, s),
        ("color_scheme", _) => out.skip(
            n,
            line,
            "a named scheme: export its file and `--import-theme` it",
        ),
        ("font" | "font_size" | "window_background_opacity" | "default_prog", _) => {
            out.skip(n, line, "not a plain literal")
        }
        ("keys" | "key_tables" | "leader" | "mouse_bindings", _) => {
            out.skip(n, line, "key binds are not migrated yet")
        }
        _ => out.skip(n, line, "no rusty_term equal"),
    }
}

fn colours(out: &mut Mapped, n: usize, line: &str, t: &[(Option<String>, Val)]) {
    for (name, v) in t {
        match (name.as_deref(), v) {
            (Some("foreground"), Val::Str(s)) => colour(out, "foreground", n, line, s),
            (Some("background"), Val::Str(s)) => colour(out, "background", n, line, s),
            (Some("cursor_bg"), Val::Str(s)) => colour(out, "cursor", n, line, s),
            (Some(k @ ("ansi" | "brights")), Val::Table(row)) => {
                let base = if k == "ansi" { 0 } else { 8 };
                match row.as_slice() {
                    r if r.len() == 8
                        && r.iter()
                            .all(|(n, v)| n.is_none() && matches!(v, Val::Str(_))) =>
                    {
                        for (i, (_, v)) in r.iter().enumerate() {
                            if let Val::Str(s) = v {
                                colour(out, ANSI[base + i], n, line, s);
                            }
                        }
                    }
                    _ => out.skip(n, line, &format!("`{k}` needs 8 colour strings")),
                }
            }
            _ => out.skip(n, line, "a colour entry that is not mapped"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn got(m: &Mapped) -> Vec<(&'static str, &'static str, String)> {
        m.edits
            .iter()
            .map(|e| (e.section, e.key, e.value.clone().unwrap_or_default()))
            .collect()
    }

    const LUA: &str = r##"
local wezterm = require 'wezterm'
local config = wezterm.config_builder()
-- config.font_size = 99
--[[ config.window_background_opacity = 0.1 ]]
config.font_size = 13.5 -- pt
config.window_background_opacity = 0.9
config.default_prog = { '/bin/zsh' }
config.color_scheme = 'Tokyo Night'
config.font = wezterm.font 'Fira Code'
config.colors = {
  foreground = '#c5c8c6',
  background = "#1d1f21",
  cursor_bg = '#aeafad',
  ansi = { '#000000', '#cc6666', '#b5bd68', '#f0c674', '#81a2be', '#b294bb', '#8abeb7', '#c5c8c6' },
  brights = { '#000000', '#cc6666', '#b5bd68', '#f0c674', '#81a2be', '#b294bb', '#8abeb7', '#ffffff' },
  selection_bg = '#333333',
}
config.keys = { { key = 'n', mods = 'CTRL', action = wezterm.action.SpawnWindow } }
return config
"##;

    #[test]
    fn literals_map_and_the_rest_is_listed_with_its_line() {
        let m = wezterm(LUA);
        let g = got(&m);
        assert!(g.contains(&("window", "font_size", "13.5".into())), "{g:?}");
        assert!(g.contains(&("window", "opacity", "0.9".into())));
        assert!(g.contains(&("", "shell", "\"/bin/zsh\"".into())));
        assert!(g.contains(&("colors", "foreground", "\"#c5c8c6\"".into())));
        assert!(g.contains(&("colors", "cursor", "\"#aeafad\"".into())));
        assert!(g.contains(&("colors", "color1", "\"#cc6666\"".into())));
        assert!(g.contains(&("colors", "color15", "\"#ffffff\"".into())));
        assert_eq!(g.len(), 3 + 3 + 16, "{g:?}");
        let why: Vec<_> = m.unmapped.iter().map(String::as_str).collect();
        assert_eq!(why.len(), 4, "{why:?}");
        assert!(why[0].starts_with("line 9: config.color_scheme"), "{why:?}");
        assert!(why.iter().any(|w| w.contains("config.keys")));
    }

    #[test]
    fn blocks_calls_concatenation_and_repeats_map_nothing() {
        let m = wezterm(
            r#"
if wezterm.target_triple == 'x' then
  config.font_size = 20
end
for _, v in ipairs({1}) do config.window_background_opacity = 0.2 end
function f() config.default_prog = { 'x' } end
config.font_size = 12 .. ''
config.window_background_opacity = os.getenv('A') or 0.5
config.default_prog = { 'a', '-l' }
config.colors = { ansi = { '#000000' } }
config.window_background_opacity = 0.7
config.window_background_opacity = 0.8
config.font_size = [[14]]
"#,
        );
        assert!(m.edits.is_empty(), "{:?}", got(&m));
        assert_eq!(m.unmapped.len(), 10, "{:#?}", m.unmapped);
    }

    #[test]
    fn a_setting_after_a_block_still_maps() {
        let m = wezterm("if x then\n  config.font_size = 20\nend\nconfig.font_size = 12\n");
        assert_eq!(got(&m), vec![("window", "font_size", "12".into())]);
        assert_eq!(m.unmapped.len(), 1);
    }

    #[test]
    fn overlapping_targets_map_nothing_in_either_order() {
        for lua in [
            "config.colors.foreground = '#111111'\nconfig.colors = { foreground = '#222222' }\n",
            "config.colors = { foreground = '#222222' }\nconfig.colors.foreground = '#111111'\n",
            "config.colors = { foreground = '#222222', foreground = '#333333' }\n",
            "config.colors = { ansi = { '#000000','#000000','#000000','#000000','#000000','#000000','#000000','#000000' } }\nconfig.colors.ansi = { '#111111','#111111','#111111','#111111','#111111','#111111','#111111','#111111' }\n",
        ] {
            let m = wezterm(lua);
            assert!(m.edits.is_empty(), "{lua}: {:?}", got(&m));
            assert!(!m.unmapped.is_empty(), "{lua}");
        }
        let m = wezterm(
            "config.colors = { background = '#222222' }\nconfig.colors.foreground = '#111111'\n",
        );
        assert_eq!(m.edits.len(), 2, "{:?}", m.unmapped);
    }

    #[test]
    fn a_whole_colors_table_replaces_earlier_subfields() {
        let before = wezterm(
            "config.colors.foreground = '#111111'\nconfig.colors = { background = '#222222' }\n",
        );
        assert!(before.edits.is_empty(), "{:?}", got(&before));
        let nonliteral = wezterm("config.colors.foreground = '#111111'\nconfig.colors = make()\n");
        assert!(nonliteral.edits.is_empty(), "{:?}", got(&nonliteral));
        let twice = wezterm(
            "config.colors = { foreground = '#111111' }\nconfig.colors = { background = '#222222' }\n",
        );
        assert!(twice.edits.is_empty(), "{:?}", got(&twice));
        let after = wezterm(
            "config.colors = { background = '#222222' }\nconfig.colors.foreground = '#111111'\n",
        );
        assert_eq!(after.edits.len(), 2, "{:?}", after.unmapped);
    }

    #[test]
    fn bracketed_entries_are_not_list_items() {
        let m = wezterm("config.default_prog = { [2] = '/bin/zsh' }\n");
        assert!(m.edits.is_empty(), "{:?}", got(&m));
        let m = wezterm("config.default_prog = { [1] = '/bin/zsh' }\n");
        assert!(m.edits.is_empty(), "{:?}", got(&m));
        let row = "[8] = '#000000', [7] = '#111111', [6] = '#222222', [5] = '#333333', [4] = '#444444', [3] = '#555555', [2] = '#666666', [1] = '#777777'";
        let m = wezterm(&format!("config.colors = {{ ansi = {{ {row} }} }}\n"));
        assert!(m.edits.is_empty(), "{:?}", got(&m));
        assert_eq!(m.unmapped.len(), 1, "{:?}", m.unmapped);
    }

    #[test]
    fn tables_followed_by_an_expression_and_bracketed_names_are_checked() {
        for tail in ["and { '/bin/bash' }", "or { '/bin/bash' }", ".x", "[1]"] {
            let m = wezterm(&format!("config.default_prog = {{ '/bin/zsh' }} {tail}\n"));
            assert!(m.edits.is_empty(), "{tail}: {:?}", got(&m));
        }
        let m = wezterm("config.colors = { foreground = '#111111', ['foreground'] = '#222222' }\n");
        assert!(m.edits.is_empty(), "{:?}", got(&m));
        let m = wezterm("config.colors = { ['background'] = '#222222' }\n");
        assert_eq!(
            got(&m),
            vec![("colors", "background", "\"#222222\"".into())]
        );
    }
}
