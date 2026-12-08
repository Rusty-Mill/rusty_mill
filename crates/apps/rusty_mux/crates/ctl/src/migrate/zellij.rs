//! zellij (`config.kdl`) to rusty_mux binds. Pure text in, [`Mapped`] out.
//!
//! zellij modes are key tables; only the binds that are live in the
//! normal mode map (`normal`, `shared`, `shared_except` without `normal`,
//! `shared_among` with it). Other modes and every action without a client
//! action are listed unmapped, with their line.

use super::Mapped;

/// One KDL node: `name arg... { children }`.
#[derive(Debug, Default)]
struct Node {
    line: usize,
    name: String,
    args: Vec<String>,
    children: Vec<Node>,
}

/// Maps the text of a zellij `config.kdl`.
pub(super) fn map(text: &str) -> Mapped {
    let mut out = Mapped::default();
    let nodes = match parse(text) {
        Ok(nodes) => nodes,
        Err((line, why)) => {
            out.unmapped
                .push(format!("line {line}: {why}, nothing mapped"));
            return out;
        }
    };
    for keybinds in nodes.iter().filter(|n| n.name == "keybinds") {
        for mode in &keybinds.children {
            match live_in_normal(mode) {
                true => binds(mode, &mut out),
                false => out.unmapped.push(format!(
                    "line {}: mode {} {} ({} binds, no key table yet)",
                    mode.line,
                    mode.name,
                    mode.args.join(" "),
                    mode.children.len()
                )),
            }
        }
    }
    out
}

/// Whether a binds block of the `keybinds` node applies in the normal mode.
fn live_in_normal(mode: &Node) -> bool {
    let named = |n: &str| mode.args.iter().any(|a| a == n);
    match mode.name.as_str() {
        "normal" | "shared" => true,
        "shared_except" => !named("normal"),
        "shared_among" => named("normal"),
        _ => false,
    }
}

fn binds(mode: &Node, out: &mut Mapped) {
    for node in mode.children.iter().filter(|n| n.name == "bind") {
        let actions: Vec<&Node> = node
            .children
            .iter()
            .filter(|a| !(a.name == "SwitchToMode" && a.args == ["Normal"]))
            .collect();
        let line = node.line;
        let described = || {
            format!(
                "{} {}",
                node.args.join(" "),
                actions
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        };
        let action = match actions.as_slice() {
            [one] => action(one),
            _ => None,
        };
        let Some(action) = action else {
            out.unmapped.push(format!(
                "line {line}: bind {} (no single client action)",
                described()
            ));
            continue;
        };
        for k in &node.args {
            match key(k) {
                Some(keys) => out.bind(line, keys, action),
                None => out
                    .unmapped
                    .push(format!("line {line}: key `{k}` is not mapped")),
            }
        }
    }
}

/// The client action of one zellij action. `MoveFocusOrTab` keeps only its
/// focus move: the tab fallback has no equal.
fn action(node: &Node) -> Option<&'static str> {
    let arg = node.args.first().map(String::as_str);
    Some(match (node.name.as_str(), arg) {
        ("NewPane", Some("Right")) => "client:split-right",
        ("NewPane", Some("Down")) => "client:split-down",
        ("MoveFocus" | "MoveFocusOrTab", Some("Left")) => "client:focus-left",
        ("MoveFocus", Some("Down")) => "client:focus-down",
        ("MoveFocus", Some("Up")) => "client:focus-up",
        ("MoveFocus" | "MoveFocusOrTab", Some("Right")) => "client:focus-right",
        ("ToggleFocusFullscreen", None) => "client:zoom",
        ("ToggleFloatingPanes", None) => "client:float",
        ("CloseFocus", None) => "client:close",
        ("Detach", None) => "client:detach",
        _ => return None,
    })
}

/// A zellij key, such as `Alt h` or `Ctrl Left`, as a rusty_mux chord.
fn key(text: &str) -> Option<String> {
    let mut mods: Vec<&str> = Vec::new();
    let mut base = None;
    for part in text.split_whitespace() {
        match part {
            "Ctrl" => mods.push("ctrl"),
            "Alt" => mods.push("alt"),
            "Shift" => mods.push("shift"),
            _ if base.is_none() => base = Some(part),
            _ => return None,
        }
    }
    let base = match base? {
        ">" => return None,
        n @ ("Up" | "Down" | "Left" | "Right" | "Enter" | "Tab" | "Space" | "Home" | "End") => {
            n.to_ascii_lowercase()
        }
        "Backspace" => "backspace".into(),
        "Esc" => "esc".into(),
        "PageUp" => "pageup".into(),
        "PageDown" => "pagedown".into(),
        c if c.chars().count() == 1 => c.to_owned(),
        f if f.starts_with('F') && f[1..].parse::<u8>().is_ok() => f.to_ascii_lowercase(),
        _ => return None,
    };
    let mut keys: Vec<&str> = ["ctrl", "alt", "shift"]
        .into_iter()
        .filter(|m| mods.contains(m))
        .collect();
    keys.push(&base);
    Some(keys.join("+"))
}

/// The nodes of a KDL document: names, quoted or bare arguments, `{}`
/// children, `;` or newline ends, `//` and `/* */` comments, and `/-`
/// (drops the next node). Properties (`a=b`) are read as arguments.
fn parse(text: &str) -> Result<Vec<Node>, (usize, String)> {
    let mut chars = text.chars().peekable();
    let mut line = 1;
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut cur: Option<Node> = None;
    let mut drop_next = false;
    let mut dropped: Vec<usize> = Vec::new(); // stack depths of slashdashed nodes
    let end = |cur: &mut Option<Node>, stack: &mut Vec<Node>, drop: &mut bool| {
        if let Some(node) = cur.take() {
            if std::mem::take(drop) {
                return;
            }
            if let Some(p) = stack.last_mut() {
                p.children.push(node);
            }
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                end(&mut cur, &mut stack, &mut drop_next);
                line += 1;
            }
            ';' => end(&mut cur, &mut stack, &mut drop_next),
            c if c.is_whitespace() => {}
            '/' => match chars.next() {
                Some('/') => {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            end(&mut cur, &mut stack, &mut drop_next);
                            line += 1;
                            break;
                        }
                    }
                }
                Some('*') => {
                    let mut prev = ' ';
                    for c in chars.by_ref() {
                        line += usize::from(c == '\n');
                        if prev == '*' && c == '/' {
                            break;
                        }
                        prev = c;
                    }
                }
                Some('-') => drop_next = true,
                _ => return Err((line, "unexpected `/`".into())),
            },
            '{' => {
                let node = cur.take().ok_or((line, "`{` without a node".to_owned()))?;
                if drop_next {
                    dropped.push(stack.len());
                    drop_next = false;
                }
                stack.push(node);
            }
            '}' => {
                end(&mut cur, &mut stack, &mut drop_next);
                if stack.len() < 2 {
                    return Err((line, "`}` without `{`".into()));
                }
                let node = stack.pop().unwrap_or_default();
                if dropped.last() != Some(&stack.len()) {
                    if let Some(p) = stack.last_mut() {
                        p.children.push(node);
                    }
                } else {
                    dropped.pop();
                }
            }
            c => {
                let word = word(c, &mut chars, &mut line)?;
                match cur.as_mut() {
                    Some(node) => node.args.push(word),
                    None => {
                        cur = Some(Node {
                            line,
                            name: word,
                            ..Node::default()
                        })
                    }
                }
            }
        }
    }
    end(&mut cur, &mut stack, &mut drop_next);
    if stack.len() != 1 {
        return Err((line, "`{` is never closed".into()));
    }
    Ok(stack.pop().unwrap_or_default().children)
}

/// A quoted string or a bare word that starts with `first`.
fn word(
    first: char,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    line: &mut usize,
) -> Result<String, (usize, String)> {
    let mut word = String::new();
    if first == '"' {
        loop {
            match chars.next() {
                Some('"') => return Ok(word),
                Some('\\') => word.push(match chars.next() {
                    Some('n') => '\n',
                    Some('t') => '\t',
                    Some(c) => c,
                    None => break,
                }),
                Some(c) => {
                    *line += usize::from(c == '\n');
                    word.push(c);
                }
                None => break,
            }
        }
        return Err((*line, "a string is never closed".into()));
    }
    word.push(first);
    while let Some(c) = chars.next_if(|c| !c.is_whitespace() && !matches!(c, ';' | '{' | '}' | '"'))
    {
        word.push(c);
    }
    Ok(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound(text: &str) -> Vec<(String, &'static str)> {
        map(text).binds
    }

    const CONFIG: &str = r#"
// leader keys
keybinds clear-defaults=true {
    normal {
        bind "Alt n" { NewPane "Right"; }
        bind "Alt m" { NewPane "Down"; }
        bind "Alt h" "Alt Left" { MoveFocusOrTab "Left"; }
        bind "Alt f" { ToggleFloatingPanes; }
    }
    shared_except "locked" {
        bind "Ctrl q" { Detach; }
    }
    shared_except "normal" "locked" {
        bind "Enter" "Esc" { SwitchToMode "Normal"; }
    }
    pane {
        bind "x" { CloseFocus; SwitchToMode "Normal"; }
    }
}
"#;

    #[test]
    fn normal_mode_binds_map_and_other_modes_are_listed() {
        let out = map(CONFIG);
        assert_eq!(
            out.binds,
            [
                ("alt+n".to_owned(), "client:split-right"),
                ("alt+m".to_owned(), "client:split-down"),
                ("alt+h".to_owned(), "client:focus-left"),
                ("alt+left".to_owned(), "client:focus-left"),
                ("alt+f".to_owned(), "client:float"),
                ("ctrl+q".to_owned(), "client:detach"),
            ]
        );
        let lines: Vec<&str> = out.unmapped.iter().map(String::as_str).collect();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with("line 13: mode shared_except normal locked"));
        assert!(lines[1].starts_with("line 16: mode pane"));
    }

    #[test]
    fn an_action_without_an_equal_or_two_actions_are_listed() {
        let out = map(
            "keybinds { normal { bind \"a\" { Scroll \"Up\"; } bind \"b\" { NewPane \"Right\"; Detach; } bind \"c\" { Detach } } }",
        );
        assert_eq!(out.binds, [("c".to_owned(), "client:detach")]);
        assert_eq!(out.unmapped.len(), 2, "{:?}", out.unmapped);
        assert!(out.unmapped[0].contains("a Scroll"));
    }

    #[test]
    fn slashdash_comments_and_a_second_bind_of_a_key() {
        let out = map(
            "/* x */ keybinds { normal { /-bind \"a\" { Detach; }\n bind \"b\" { Detach; }\n bind \"b\" { CloseFocus; } } }",
        );
        assert_eq!(out.binds, [("b".to_owned(), "client:detach")]);
        assert_eq!(out.unmapped.len(), 1);
        assert!(out.unmapped[0].contains("bound twice"));
    }

    #[test]
    fn broken_kdl_maps_nothing_and_says_where() {
        let out = map("keybinds {\n normal {\n bind \"a\" { Detach; }\n");
        assert!(out.binds.is_empty());
        assert!(
            out.unmapped[0].contains("never closed"),
            "{:?}",
            out.unmapped
        );
        assert!(map("a \"x").unmapped[0].contains("never closed"));
    }

    #[test]
    fn key_names() {
        for (zellij, want) in [
            ("Alt h", Some("alt+h")),
            ("Ctrl Alt Left", Some("ctrl+alt+left")),
            ("Shift F5", Some("shift+f5")),
            ("PageUp", Some("pageup")),
            ("Esc", Some("esc")),
            ("Alt ,", Some("alt+,")),
            ("Alt Weird", None),
            (">", None),
            ("", None),
        ] {
            assert_eq!(key(zellij).as_deref(), want, "{zellij}");
        }
        assert_eq!(
            bound("keybinds { normal { bind \"Alt =\" { Detach } } }").len(),
            1
        );
    }
}
