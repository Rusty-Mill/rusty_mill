//! tmux (`tmux.conf`) to rusty_mux binds. Pure text in, [`Mapped`] out.
//!
//! Only what has a rusty_mux equal is mapped: `set -g prefix`, and
//! `bind`/`bind-key` of a single pane command that is one of the client
//! actions. Everything else is listed as unmapped, with its line.

use super::Mapped;

const DEFAULT_PREFIX: &str = "ctrl+b";

/// Maps the text of a `tmux.conf`.
pub(super) fn map(text: &str) -> Mapped {
    let mut out = Mapped::default();
    let mut prefix = DEFAULT_PREFIX.to_owned();
    let mut binds: Vec<(usize, Bind)> = Vec::new();
    for (n, line) in logical_lines(text) {
        for words in commands(&words(&line)) {
            match words.first().map(String::as_str) {
                Some("set" | "set-option" | "set-window-option" | "setw") => {
                    set(n, &words, &mut prefix, &mut out)
                }
                Some("bind" | "bind-key") => match bind(&words) {
                    Ok(b) => binds.push((n, b)),
                    Err(why) => out.skip(n, &words, &why),
                },
                Some("unbind" | "unbind-key") => {
                    out.skip(n, &words, "a tmux default cannot be unbound here")
                }
                Some(_) => out.skip(n, &words, "no rusty_mux equal"),
                None => {}
            }
        }
    }
    for (n, b) in binds {
        let keys = match b.table {
            Table::Root => b.keys,
            Table::Prefix => format!("{prefix}>{}", b.keys),
        };
        if out.binds.iter().any(|(k, _)| *k == keys) {
            out.unmapped.push(format!(
                "line {n}: `{keys}` is bound twice, later one dropped"
            ));
        } else {
            out.binds.push((keys, b.action));
        }
    }
    out
}

enum Table {
    Root,
    Prefix,
}

struct Bind {
    table: Table,
    keys: String,
    action: &'static str,
}

fn set(n: usize, words: &[String], prefix: &mut String, out: &mut Mapped) {
    let mut rest = words[1..].iter().filter(|w| !w.starts_with('-'));
    match (rest.next().map(String::as_str), rest.next()) {
        (Some("prefix"), Some(value)) => match key(value) {
            Some(k) => *prefix = k,
            None => out.skip(n, words, "unknown prefix key"),
        },
        _ => out.skip(n, words, "option has no rusty_mux equal"),
    }
}

fn bind(words: &[String]) -> Result<Bind, String> {
    let mut table = Table::Prefix;
    let mut args = words[1..].iter().peekable();
    while let Some(flag) = args.next_if(|w| w.starts_with('-') && w.len() > 1) {
        match flag.as_str() {
            "-n" => table = Table::Root,
            "-r" | "-N" => {}
            "-T" => match args.next().map(String::as_str) {
                Some("root") => table = Table::Root,
                Some("prefix") => table = Table::Prefix,
                _ => return Err("key table is not root or prefix".into()),
            },
            other => return Err(format!("flag `{other}` is not mapped")),
        }
    }
    let k = args.next().ok_or("no key")?;
    let keys = key(k).ok_or_else(|| format!("key `{k}` is not mapped"))?;
    let command: Vec<&str> = args.map(String::as_str).collect();
    let action = pane_action(&command).ok_or("command has no client action")?;
    Ok(Bind {
        table,
        keys,
        action,
    })
}

/// The client action of one tmux command, if there is one.
fn pane_action(command: &[&str]) -> Option<&'static str> {
    if command.contains(&"\\;") {
        return None;
    }
    let flag = |f: &str| command[1..].contains(&f);
    Some(match *command.first()? {
        "split-window" | "splitw" if flag("-h") => "client:split-right",
        "split-window" | "splitw" => "client:split-down",
        "select-pane" | "selectp" if flag("-L") => "client:focus-left",
        "select-pane" | "selectp" if flag("-D") => "client:focus-down",
        "select-pane" | "selectp" if flag("-U") => "client:focus-up",
        "select-pane" | "selectp" if flag("-R") => "client:focus-right",
        "resize-pane" | "resizep" if flag("-Z") => "client:zoom",
        "kill-pane" | "killp" => "client:close",
        "detach-client" | "detach" => "client:detach",
        "send-prefix" => "client:send-prefix",
        _ => return None,
    })
}

/// A tmux key name as a rusty_mux chord: `C-a` is `ctrl+a`, `M-Left` is
/// `alt+left`. `None` for a key with no equal, or `>`, which splits a sequence.
fn key(name: &str) -> Option<String> {
    let mut mods: Vec<&str> = Vec::new();
    let mut rest = name;
    if let Some(r) = rest.strip_prefix('^').filter(|r| !r.is_empty()) {
        mods.push("ctrl");
        rest = r;
    }
    while let Some((m, r)) = rest
        .split_once('-')
        .filter(|(m, r)| !r.is_empty() && m.len() == 1)
    {
        mods.push(match m {
            "C" => "ctrl",
            "M" => "alt",
            "S" => "shift",
            _ => return None,
        });
        rest = r;
    }
    let base = match rest {
        ">" | "" => return None,
        "Up" | "Down" | "Left" | "Right" | "Enter" | "Tab" | "Space" | "Home" | "End" => {
            rest.to_ascii_lowercase()
        }
        "BSpace" => "backspace".into(),
        "Escape" => "esc".into(),
        "PPage" | "PageUp" => "pageup".into(),
        "NPage" | "PageDown" => "pagedown".into(),
        r if r.chars().count() == 1 => r.to_owned(),
        r if r.starts_with('F') && r[1..].parse::<u8>().is_ok() => r.to_ascii_lowercase(),
        _ => return None,
    };
    // rusty_mux orders modifiers ctrl, alt, shift.
    let mut sorted: Vec<&str> = ["ctrl", "alt", "shift"]
        .into_iter()
        .filter(|m| mods.contains(m))
        .collect();
    sorted.push(&base);
    Some(sorted.join("+"))
}

/// Lines with `\` continuations joined and `#` comments left out, with the
/// number each started on.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    let mut pending: Option<(usize, String)> = None;
    for (i, raw) in text.lines().enumerate() {
        let (start, mut line) = pending.take().unwrap_or((i + 1, String::new()));
        match raw.strip_suffix('\\').filter(|r| !r.ends_with('\\')) {
            Some(part) => {
                line.push_str(part);
                pending = Some((start, line));
            }
            None => {
                line.push_str(raw);
                lines.push((start, line));
            }
        }
    }
    lines.extend(pending);
    lines
}

/// Words of one line: whitespace splits, quotes group, an unquoted `#`
/// starts a comment.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => cur
                .get_or_insert_default()
                .push(chars.next().unwrap_or('\\')),
            (Some(_), c) => cur.get_or_insert_default().push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                cur.get_or_insert_default();
            }
            (None, '#') if cur.is_none() => break,
            (None, c) if c.is_whitespace() => words.extend(cur.take()),
            (None, c) => cur.get_or_insert_default().push(c),
        }
    }
    words.extend(cur);
    words
}

/// One line's words split into commands at `;`. `\;` stays: it chains
/// commands inside a binding.
fn commands(words: &[String]) -> Vec<Vec<String>> {
    words
        .split(|w| w == ";")
        .map(<[String]>::to_vec)
        .filter(|c| !c.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound(text: &str) -> Vec<(String, &'static str)> {
        map(text).binds
    }

    #[test]
    fn prefix_and_split_binds_map() {
        let text = "set -g prefix C-a\nbind | split-window -h\nbind - split-window -v\nbind C-a send-prefix\n";
        assert_eq!(
            bound(text),
            [
                ("ctrl+a>|".to_owned(), "client:split-right"),
                ("ctrl+a>-".to_owned(), "client:split-down"),
                ("ctrl+a>ctrl+a".to_owned(), "client:send-prefix"),
            ]
        );
    }

    #[test]
    fn default_prefix_root_table_and_quoted_keys() {
        let text = "bind -n M-Left select-pane -L\nbind '\"' split-window\nbind -r Up select-pane -U # up\n";
        assert_eq!(
            bound(text),
            [
                ("alt+left".to_owned(), "client:focus-left"),
                ("ctrl+b>\"".to_owned(), "client:split-down"),
                ("ctrl+b>up".to_owned(), "client:focus-up"),
            ]
        );
    }

    #[test]
    fn the_prefix_may_be_set_after_the_binds() {
        let text = "bind z resize-pane -Z\nset-option -g prefix ^s\n";
        assert_eq!(bound(text), [("ctrl+s>z".to_owned(), "client:zoom")]);
    }

    #[test]
    fn what_has_no_equal_is_listed_with_its_line() {
        let out = map(
            "set -g mouse on\nbind r source-file ~/.tmux.conf\nbind -T copy-mode-vi v send -X begin-selection\nunbind C-b\nbind a split-window \\; select-pane -L\nbind > kill-pane\n",
        );
        assert!(out.binds.is_empty());
        let lines: Vec<&str> = out.unmapped.iter().map(String::as_str).collect();
        assert_eq!(lines.len(), 6, "{lines:?}");
        assert!(lines[0].starts_with("line 1: set -g mouse on"));
        assert!(lines[2].contains("not root or prefix"));
        assert!(lines[4].contains("line 5"));
    }

    #[test]
    fn a_key_bound_twice_keeps_the_first() {
        let out = map("bind x kill-pane\nbind x detach-client\n");
        assert_eq!(out.binds, [("ctrl+b>x".to_owned(), "client:close")]);
        assert_eq!(out.unmapped.len(), 1);
    }

    #[test]
    fn continuations_join_and_comments_drop() {
        assert_eq!(
            bound("# bind x kill-pane\nbind \\\n  x kill-pane\n").len(),
            1
        );
    }

    #[test]
    fn key_names() {
        for (tmux, want) in [
            ("C-M-x", Some("ctrl+alt+x")),
            ("M-C-x", Some("ctrl+alt+x")),
            ("S-F5", Some("shift+f5")),
            ("PPage", Some("pageup")),
            ("Escape", Some("esc")),
            ("^a", Some("ctrl+a")),
            ("-", Some("-")),
            ("C--", Some("ctrl+-")),
            ("MouseDown1Pane", None),
            (">", None),
        ] {
            assert_eq!(key(tmux).as_deref(), want, "{tmux}");
        }
    }
}
