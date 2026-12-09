//! `rusty_term --migrate FROM`: another terminal's config as ours (C60).
//!
//! A dry run by default: the `config.toml` lines it would write go to stdout,
//! what it could not map to stderr, and nothing is written. With
//! `--migrate-write` the settings are upserted into the config file (comments
//! and unrelated keys kept) after the file is copied to `NAME.bak`.
//! Each source is a pure text-to-[`Mapped`] function; the colour parser is
//! [`super::theme_import`]'s.

use std::io::Write;
use std::path::{Path, PathBuf};

mod iterm2;
mod wezterm;

use super::theme_import::hex;
use super::{FONT_PX, SettingEdit, parse_quoted, save_settings, toml_string, upsert};

/// The sources there is a mapper for.
pub const SOURCES: &[&str] = &["ghostty", "kitty", "alacritty", "wezterm", "iterm2"];

/// What a mapper made of one file.
#[derive(Default)]
pub(super) struct Mapped {
    pub edits: Vec<SettingEdit>,
    /// One line per setting left out, with its line number.
    pub unmapped: Vec<String>,
}

impl Mapped {
    fn set(&mut self, section: &'static str, key: &'static str, value: String) {
        self.edits
            .retain(|e| !(e.section == section && e.key == key));
        self.edits.push(SettingEdit {
            section,
            key,
            value: Some(value),
            insert: true,
        });
    }

    fn skip(&mut self, line: usize, text: &str, why: &str) {
        self.unmapped.push(format!("line {line}: {text} ({why})"));
    }
}

const ANSI: [&str; 16] = [
    "color0", "color1", "color2", "color3", "color4", "color5", "color6", "color7", "color8",
    "color9", "color10", "color11", "color12", "color13", "color14", "color15",
];

fn rgb(v: u32) -> String {
    format!("\"#{v:06x}\"")
}

/// Maps the text of a Ghostty `config`: `key = value` lines.
fn ghostty(text: &str) -> Mapped {
    let mut out = Mapped::default();
    for (i, raw) in text.lines().enumerate() {
        let (n, line) = (i + 1, raw.trim());
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            out.skip(n, line, "not `key = value`");
            continue;
        };
        let (key, value) = (key.trim(), value.trim().trim_matches('"'));
        match key {
            "font-size" => font_size(&mut out, n, line, value),
            "background-opacity" => opacity(&mut out, n, line, value),
            "window-padding-x" | "window-padding-y" => padding(&mut out, n, line, value),
            "command" if !value.contains(char::is_whitespace) && !value.contains(':') => {
                out.set("", "shell", toml_string(value));
            }
            "foreground" | "background" | "cursor-color" => {
                let slot = match key {
                    "foreground" => "foreground",
                    "background" => "background",
                    _ => "cursor",
                };
                match hex(value) {
                    Ok(c) => out.set("colors", slot, rgb(c)),
                    Err(e) => out.skip(n, line, &e),
                }
            }
            "palette" => palette(&mut out, n, line, value),
            "theme" => out.skip(
                n,
                line,
                "a named theme: export its file and `--import-theme` it",
            ),
            "font-family" => out.skip(n, line, "rusty_term takes a font file path, not a family"),
            "keybind" => out.skip(n, line, "key binds are not migrated yet"),
            _ => out.skip(n, line, "no rusty_term equal"),
        }
    }
    out
}

/// The three window settings both terminals spell the same way.
fn font_size(out: &mut Mapped, n: usize, line: &str, value: &str) {
    match value.parse::<f32>() {
        Ok(px) if (FONT_PX.0..=FONT_PX.1).contains(&px) => {
            out.set("window", "font_size", value.to_owned())
        }
        _ => out.skip(n, line, "not 4 to 512"),
    }
}

fn opacity(out: &mut Mapped, n: usize, line: &str, value: &str) {
    match value.parse::<f32>() {
        Ok(o) if (0.0..=1.0).contains(&o) => out.set("window", "opacity", value.to_owned()),
        _ => out.skip(n, line, "not 0.0 to 1.0"),
    }
}

/// The first of up to four numbers; ours is one padding for every side.
fn padding(out: &mut Mapped, n: usize, line: &str, value: &str) {
    let first = value
        .split(|c: char| c == ',' || c.is_whitespace())
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    match first.parse::<u32>() {
        Ok(px) if px <= 64 => out.set("window", "padding", px.to_string()),
        _ => out.skip(n, line, "not 0 to 64 px"),
    }
}

/// Maps the text of a kitty `kitty.conf`: `key value` lines.
fn kitty(text: &str) -> Mapped {
    let mut out = Mapped::default();
    for (i, raw) in text.lines().enumerate() {
        let (n, line) = (i + 1, raw.trim());
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let value = value.trim();
        match key {
            "font_size" => font_size(&mut out, n, line, value),
            "background_opacity" => opacity(&mut out, n, line, value),
            "window_padding_width" => padding(&mut out, n, line, value),
            "shell"
                if !value.is_empty() && value != "." && !value.contains(char::is_whitespace) =>
            {
                out.set("", "shell", toml_string(value));
            }
            "foreground" => colour(&mut out, "foreground", n, line, value),
            "background" => colour(&mut out, "background", n, line, value),
            "cursor" => colour(&mut out, "cursor", n, line, value),
            _ => match key
                .strip_prefix("color")
                .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|d| d.parse::<usize>().ok())
            {
                Some(i) if i < 16 => colour(&mut out, ANSI[i], n, line, value),
                Some(_) => out.skip(n, line, "only 0 to 15 are mapped"),
                None => out.skip(n, line, kitty_why(key)),
            },
        }
    }
    out
}

fn colour(out: &mut Mapped, slot: &'static str, n: usize, line: &str, value: &str) {
    match hex(value) {
        Ok(c) => out.set("colors", slot, rgb(c)),
        Err(e) => out.skip(n, line, &e),
    }
}

/// The value of a TOML `key = value` line without quotes or a trailing comment.
fn scalar(v: &str) -> &str {
    let v = v.trim();
    for q in ['"', '\''] {
        if let Some(rest) = v.strip_prefix(q) {
            return rest.split(q).next().unwrap_or_default();
        }
    }
    v.split('#').next().unwrap_or_default().trim()
}

/// A TOML string value decoded: `"..."` with the escapes the config reader
/// knows (`\\ \" \t \n \r`, others are an error), or `'...'` as it stands.
fn string(v: &str) -> Result<String, String> {
    let v = v.trim();
    if let Some(rest) = v.strip_prefix('"') {
        return parse_quoted(rest).map(|(s, _)| s);
    }
    match v.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        Some(lit) => Ok(lit.to_owned()),
        None => Err("not a string".into()),
    }
}

/// Alacritty writes colours as `"#rrggbb"` or `"0xrrggbb"`.
fn alacritty_colour(v: &str) -> String {
    let v = scalar(v);
    v.strip_prefix("0x")
        .map_or(v.to_owned(), |h| format!("#{h}"))
}

/// The number after `name =` inside an inline table such as `{ x = 6, y = 2 }`.
fn inline_num<'a>(v: &'a str, name: &str) -> Option<&'a str> {
    let rest = v.trim().strip_prefix('{')?.strip_suffix('}')?;
    rest.split(',').find_map(|kv| {
        let (k, n) = kv.split_once('=')?;
        (k.trim() == name).then(|| n.trim())
    })
}

const NAMES: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];

/// What a multi-line string becomes in [`statements`]: it has a space, so no
/// setting takes it as a number, colour or program.
const MULTI: &str = "\"<multi-line string>\"";

/// Splits TOML into one statement per header or `key = value`, with comments
/// dropped, multi-line strings replaced by [`MULTI`] and arrays or inline
/// tables that span lines joined. Each comes with its first line number.
fn statements(text: &str) -> Vec<(usize, String)> {
    let c: Vec<char> = text.chars().collect();
    let (mut out, mut cur) = (Vec::new(), String::new());
    let (mut i, mut line, mut first, mut depth) = (0, 1, 1, 0usize);
    let at = |i: usize, q: char| c.get(i..i + 3) == Some(&[q, q, q]);
    while i < c.len() {
        match c[i] {
            '#' => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            q @ ('"' | '\'') if at(i, q) => {
                i += 3;
                while i < c.len() && !at(i, q) {
                    line += usize::from(c[i] == '\n');
                    i += if q == '"' && c[i] == '\\' { 2 } else { 1 };
                }
                i += 3;
                // Up to two more quotes at the end belong to the string.
                for _ in 0..2 {
                    i += usize::from(c.get(i) == Some(&q));
                }
                cur.push_str(MULTI);
                continue;
            }
            q @ ('"' | '\'') => {
                cur.push(q);
                i += 1;
                while i < c.len() && c[i] != q && c[i] != '\n' {
                    let esc = q == '"' && c[i] == '\\';
                    cur.push(c[i]);
                    i += 1;
                    if esc && i < c.len() && c[i] != '\n' {
                        cur.push(c[i]);
                        i += 1;
                    }
                }
                if i < c.len() && c[i] == q {
                    cur.push(q);
                    i += 1;
                }
                continue;
            }
            '[' | '{' => depth += 1,
            ']' | '}' => depth = depth.saturating_sub(1),
            '\n' => {
                line += 1;
                if depth == 0 {
                    if !cur.trim().is_empty() {
                        out.push((first, cur.trim().to_owned()));
                    }
                    cur.clear();
                    first = line;
                    i += 1;
                    continue;
                }
                cur.push(' ');
                i += 1;
                continue;
            }
            _ => {}
        }
        cur.push(c[i]);
        i += 1;
    }
    if !cur.trim().is_empty() {
        out.push((first, cur.trim().to_owned()));
    }
    out
}

/// Maps the text of an `alacritty.toml`: `[section]` headers and `key = value`,
/// read through [`statements`] so comments and multi-line values hide nothing.
fn alacritty(text: &str) -> Mapped {
    let mut out = Mapped::default();
    let mut section = String::new();
    for (n, line) in statements(text) {
        let line = line.as_str();
        if line.starts_with('[') {
            let name = line.split(']').next().unwrap_or_default();
            section = name.trim_start_matches('[').trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            out.skip(n, line, "not `key = value`");
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let slot = |names: &[&str]| names.iter().position(|x| *x == key);
        match (section.as_str(), key) {
            ("font", "size") => font_size(&mut out, n, line, scalar(value)),
            ("window", "opacity") => opacity(&mut out, n, line, scalar(value)),
            ("window", "padding") => match inline_num(value, "x") {
                Some(x) => padding(&mut out, n, line, x),
                None => out.skip(n, line, "needs `{ x = N, y = N }`"),
            },
            ("window.padding", "x") => padding(&mut out, n, line, scalar(value)),
            ("terminal.shell" | "shell", "program") => match string(value) {
                Ok(v) if !v.is_empty() && !v.contains(char::is_whitespace) => {
                    out.set("", "shell", toml_string(&v));
                }
                Ok(_) => out.skip(n, line, "not a plain program path"),
                Err(e) => out.skip(n, line, &e),
            },
            ("colors.primary", "foreground") => {
                colour(&mut out, "foreground", n, line, &alacritty_colour(value))
            }
            ("colors.primary", "background") => {
                colour(&mut out, "background", n, line, &alacritty_colour(value))
            }
            ("colors.cursor", "cursor") => {
                colour(&mut out, "cursor", n, line, &alacritty_colour(value))
            }
            ("colors.normal", _) if slot(&NAMES).is_some() => {
                let i = slot(&NAMES).unwrap_or_default();
                colour(&mut out, ANSI[i], n, line, &alacritty_colour(value));
            }
            ("colors.bright", _) if slot(&NAMES).is_some() => {
                let i = slot(&NAMES).unwrap_or_default() + 8;
                colour(&mut out, ANSI[i], n, line, &alacritty_colour(value));
            }
            ("font" | "font.normal", "family") => {
                out.skip(n, line, "rusty_term takes a font file path, not a family")
            }
            ("keyboard" | "keyboard.bindings", _) => {
                out.skip(n, line, "key binds are not migrated yet")
            }
            _ => out.skip(n, line, "no rusty_term equal"),
        }
    }
    out
}

fn kitty_why(key: &str) -> &'static str {
    match key {
        "include" | "globinclude" | "envinclude" => "includes are not followed; migrate each file",
        "font_family" | "bold_font" | "italic_font" | "bold_italic_font" => {
            "rusty_term takes a font file path, not a family"
        }
        "map" => "key binds are not migrated yet",
        _ => "no rusty_term equal",
    }
}

/// `palette = N=#rrggbb`; only 0 to 15 have a `[colors]` key.
fn palette(out: &mut Mapped, n: usize, line: &str, value: &str) {
    let Some((index, color)) = value.split_once('=') else {
        return out.skip(n, line, "needs `N=#RRGGBB`");
    };
    match (index.trim().parse::<usize>(), hex(color)) {
        (Ok(i), Ok(c)) if i < 16 => out.set("colors", ANSI[i], rgb(c)),
        (Ok(i), Ok(_)) if i < 256 => out.skip(n, line, "only 0 to 15 are mapped"),
        (Err(_), _) | (Ok(_), Err(_)) | (Ok(_), Ok(_)) => out.skip(n, line, "bad index or colour"),
    }
}

fn map(from: &str, text: &str) -> Option<Mapped> {
    match from {
        "ghostty" => Some(ghostty(text)),
        "kitty" => Some(kitty(text)),
        "alacritty" => Some(alacritty(text)),
        "wezterm" => Some(wezterm::wezterm(text)),
        "iterm2" => Some(iterm2::iterm2(text)),
        _ => None,
    }
}

/// Where `from`'s own config usually is.
fn default_source(from: &str) -> Option<PathBuf> {
    let base = rusty_dirs::config_root()?;
    match from {
        "ghostty" => Some(base.join("ghostty").join("config")),
        "kitty" => Some(base.join("kitty").join("kitty.conf")),
        "alacritty" => Some(base.join("alacritty").join("alacritty.toml")),
        "wezterm" => Some(base.join("wezterm").join("wezterm.lua")),
        "iterm2" => {
            let home = PathBuf::from(std::env::var_os("HOME")?);
            Some(home.join("Library/Preferences/com.googlecode.iterm2.plist"))
        }
        _ => None,
    }
}

/// What `--migrate` was asked.
pub struct Request<'a> {
    pub from: &'a str,
    /// The other tool's file; its usual place when `None`.
    pub source: Option<&'a Path>,
    /// Our config file: where `write` goes.
    pub target: &'a Path,
    pub write: bool,
}

/// Runs the migration: lines on `out`, what was left out on `err`.
pub fn run(req: &Request<'_>, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), String> {
    let source = match req.source {
        Some(p) => p.to_owned(),
        None if !SOURCES.contains(&req.from) => return Err(unknown(req.from)),
        None => default_source(req.from).ok_or_else(|| {
            format!(
                "no usual place for {}'s file here: pass --migrate-file PATH",
                req.from
            )
        })?,
    };
    let bytes = std::fs::read(&source).map_err(|e| format!("{}: {e}", source.display()))?;
    // A binary plist is not UTF-8: say what to do before decoding fails.
    if req.from == "iterm2" && bytes.starts_with(b"bplist") {
        return Err(format!("{}: {}", source.display(), iterm2::BINARY));
    }
    let text =
        String::from_utf8(bytes).map_err(|_| format!("{}: not UTF-8 text", source.display()))?;
    let mapped = map(req.from, &text).ok_or_else(|| unknown(req.from))?;
    let io = |e: std::io::Error| e.to_string();
    for line in &mapped.unmapped {
        writeln!(err, "not mapped, {line}").map_err(io)?;
    }
    let counts = format!(
        "{} settings, {} not mapped",
        mapped.edits.len(),
        mapped.unmapped.len()
    );
    if !req.write {
        write!(out, "{}", upsert("", &mapped.edits)).map_err(io)?;
        return writeln!(err, "{counts}; nothing written").map_err(io);
    }
    backup(req.target)?;
    save_settings(req.target, &mapped.edits)
        .map_err(|e| format!("{}: {e}", req.target.display()))?;
    writeln!(err, "{counts}; wrote {}", req.target.display()).map_err(io)
}

fn unknown(from: &str) -> String {
    format!("no mapper for `{from}`: {}", SOURCES.join(", "))
}

/// Copies `file` to `file.bak`, or `file.bak.N` when that is taken. A missing
/// file has nothing to keep.
fn backup(file: &Path) -> Result<(), String> {
    if !file.exists() {
        return Ok(());
    }
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let taken = |n: u32| match n {
        0 => file.with_file_name(format!("{name}.bak")),
        n => file.with_file_name(format!("{name}.bak.{n}")),
    };
    let to = (0..)
        .map(taken)
        .find(|p| !p.exists())
        .unwrap_or_else(|| taken(0));
    std::fs::copy(file, &to)
        .map(drop)
        .map_err(|e| format!("{}: {e}", to.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse;

    const GHOSTTY: &str = "# my config\nfont-size = 14\nbackground = 1d1f21\nforeground = \"#c5c8c6\"\ncursor-color = #aeafad\npalette = 1=#cc6666\npalette = 200=#010203\nwindow-padding-x = 6,2\nbackground-opacity = 0.9\ncommand = /bin/zsh\ntheme = tokyonight\nfont-family = JetBrains Mono\nkeybind = ctrl+t=new_tab\nmouse-hide-while-typing = true\n";

    #[test]
    fn ghostty_settings_map_and_the_rest_is_listed_with_its_line() {
        let m = ghostty(GHOSTTY);
        let text = upsert("", &m.edits);
        let (cfg, warnings) = parse(&text);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(cfg.font_size, Some(14.0));
        assert_eq!(cfg.padding, Some(6));
        assert_eq!(cfg.opacity, Some(0.9));
        assert_eq!(cfg.shell.as_deref(), Some("/bin/zsh"));
        assert_eq!(cfg.theme.bg, 0x1d1f21);
        assert_eq!(cfg.theme.fg, 0xc5c8c6);
        assert_eq!(cfg.theme.cursor, 0xaeafad);
        assert_eq!(cfg.theme.palette16[1], 0xcc6666);
        let lines: Vec<&str> = m.unmapped.iter().map(String::as_str).collect();
        assert_eq!(lines.len(), 5, "{lines:?}");
        assert!(lines[0].starts_with("line 7: palette = 200=#010203"));
        assert!(lines[2].contains("font file path"));
    }

    #[test]
    fn kitty_settings_map_and_the_rest_is_listed_with_its_line() {
        let m = kitty(
            "# c\nfont_size 12.5\nbackground #1d1f21\nforeground #c5c8c6\ncursor none\ncolor1 #cc6666\ncolor99 #010203\nwindow_padding_width 4 8\nbackground_opacity 0.8\nshell /bin/zsh\nfont_family Fira Code\nmap ctrl+t new_tab\ninclude x.conf\nenable_audio_bell no\n",
        );
        let got: Vec<_> = m
            .edits
            .iter()
            .map(|e| (e.section, e.key, e.value.clone().unwrap()))
            .collect();
        assert!(got.contains(&("window", "font_size", "12.5".into())));
        assert!(got.contains(&("window", "padding", "4".into())));
        assert!(got.contains(&("window", "opacity", "0.8".into())));
        assert!(got.contains(&("colors", "color1", "\"#cc6666\"".into())));
        assert!(got.contains(&("", "shell", "\"/bin/zsh\"".into())));
        assert_eq!(got.len(), 7, "{got:?}");
        assert_eq!(m.unmapped.len(), 6, "{:?}", m.unmapped);
        assert!(m.unmapped[0].starts_with("line 5:"), "cursor none");
        assert!(m.unmapped[2].contains("font file path"), "{:?}", m.unmapped);
        assert!(m.unmapped[4].contains("includes are not followed"));
        let (cfg, warnings) = parse(&upsert("", &m.edits));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(cfg.font_size, Some(12.5));
        assert_eq!(cfg.padding, Some(4));
        assert_eq!(cfg.theme.bg, 0x1d1f21);
        assert_eq!(cfg.theme.fg, 0xc5c8c6);
        assert_eq!(cfg.theme.palette16[1], 0xcc6666);
    }

    #[test]
    fn kitty_colour_keys_need_a_plain_index() {
        let m = kitty("color+1 #010203\ncolor #010203\ncolor15 #0a0b0c\n");
        assert_eq!(m.edits.len(), 1);
        assert_eq!(m.edits[0].key, "color15");
        assert_eq!(m.unmapped.len(), 2, "{:?}", m.unmapped);
    }

    #[test]
    fn padding_takes_the_first_number_across_tabs_and_commas() {
        for v in ["6\t,2", "6 , 2", "\t6\t8", "6,2"] {
            let mut m = Mapped::default();
            padding(&mut m, 1, v, v);
            assert!(m.unmapped.is_empty(), "{v:?}");
            assert_eq!(m.edits[0].value.as_deref(), Some("6"), "{v:?}");
        }
    }

    #[test]
    fn alacritty_settings_map_and_the_rest_is_listed_with_its_line() {
        let m = alacritty(
            "[font]\nsize = 11.5 # pt\n[font.normal]\nfamily = \"Fira\"\n[window]\nopacity = 0.9\npadding = { x = 6, y = 2 }\n[colors.primary]\nbackground = \"0x1d1f21\"\nforeground = '#c5c8c6'\n[colors.normal]\nred = \"#cc6666\"\nbogus = \"#000000\"\n[colors.bright]\nwhite = \"#ffffff\"\n[terminal.shell]\nprogram = \"/bin/zsh\"\nargs = [\"-l\"]\n[[keyboard.bindings]]\nkey = \"N\"\n[scrolling]\nhistory = 5000\n",
        );
        let got: Vec<_> = m
            .edits
            .iter()
            .map(|e| (e.section, e.key, e.value.clone().unwrap()))
            .collect();
        assert!(got.contains(&("window", "font_size", "11.5".into())));
        assert!(got.contains(&("window", "padding", "6".into())));
        assert!(got.contains(&("colors", "background", "\"#1d1f21\"".into())));
        assert!(got.contains(&("colors", "foreground", "\"#c5c8c6\"".into())));
        assert!(got.contains(&("colors", "color1", "\"#cc6666\"".into())));
        assert!(got.contains(&("colors", "color15", "\"#ffffff\"".into())));
        assert!(got.contains(&("", "shell", "\"/bin/zsh\"".into())));
        assert_eq!(got.len(), 8, "{got:?}");
        assert_eq!(m.unmapped.len(), 5, "{:?}", m.unmapped);
    }

    #[test]
    fn alacritty_multiline_values_are_skipped_whole() {
        let m = alacritty(
            "[general]\ncomment = \"\"\"\n[window]\nopacity = 0.1\n\"\"\"\nnote = '''\nsize = 99\n'''\n[terminal.shell]\nargs = [\n  \"program = 1\",\n]\n[window]\nopacity = 0.9\n",
        );
        let got: Vec<_> = m
            .edits
            .iter()
            .map(|e| (e.section, e.key, e.value.clone().unwrap()))
            .collect();
        assert_eq!(got, vec![("window", "opacity", "0.9".to_owned())]);
        assert_eq!(m.unmapped.len(), 3, "{:?}", m.unmapped);
    }

    #[test]
    fn alacritty_comments_and_quoted_brackets_hide_and_break_nothing() {
        let m = alacritty(
            "[window]\nopacity = 0.9 # triple quotes: \"\"\" and ]\n# size = 99\n[terminal.shell]\nargs = [\"a]\", \"b # c\",\n  '''x\ny = 1'''] # end\nprogram = \"/bin/sh\" # login\n[font]\nsize = 12\n",
        );
        let got: Vec<_> = m
            .edits
            .iter()
            .map(|e| (e.section, e.key, e.value.clone().unwrap()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("window", "opacity", "0.9".to_owned()),
                ("", "shell", "\"/bin/sh\"".to_owned()),
                ("window", "font_size", "12".to_owned()),
            ]
        );
        assert_eq!(m.unmapped.len(), 1, "{:?}", m.unmapped);
        assert!(m.unmapped[0].starts_with("line 5:"), "{:?}", m.unmapped);
    }

    #[test]
    fn alacritty_shell_path_is_decoded_not_doubled() {
        let one = |v: &str| alacritty(&format!("[terminal.shell]\nprogram = {v}\n"));
        let m = one(r#""C:\\Windows\\pwsh.exe""#);
        assert_eq!(
            m.edits[0].value.as_deref(),
            Some(toml_string(r"C:\Windows\pwsh.exe").as_str())
        );
        let m = one(r"'C:\Windows\pwsh.exe'");
        assert_eq!(
            m.edits[0].value.as_deref(),
            Some(toml_string(r"C:\Windows\pwsh.exe").as_str())
        );
        let m = one(r#""C:\x""#);
        assert!(
            m.edits.is_empty() && m.unmapped.len() == 1,
            "{:?}",
            m.unmapped
        );
    }

    #[test]
    fn alacritty_padding_must_be_an_inline_table_and_multiline_ends_may_hold_quotes() {
        for v in ["\"{ x = 6, y = 2 }\"", "[{ x = 6, y = 2 }]", "6"] {
            let m = alacritty(&format!("[window]\npadding = {v}\n"));
            assert!(
                m.edits.is_empty() && m.unmapped.len() == 1,
                "{v}: {:?}",
                m.edits.len()
            );
        }
        let m = alacritty(
            "[terminal.shell]\nargs = [\"\"\"a\"\"\"\"]\nnote = '''b'''''\nprogram = \"/bin/sh\"\n[window]\nopacity = 0.5\n",
        );
        let got: Vec<_> = m.edits.iter().map(|e| e.key).collect();
        assert_eq!(got, vec!["shell", "opacity"], "{:?}", m.unmapped);
        assert_eq!(m.unmapped.len(), 2, "{:?}", m.unmapped);
    }

    #[test]
    fn bad_values_are_listed_not_fatal() {
        let m = ghostty(
            "font-size = big\nfont-size = 2\nfont-size = 600\nbackground = red\nbackground-opacity = 3\nwindow-padding-x = 99\nno equals sign\n",
        );
        assert!(m.edits.is_empty());
        assert_eq!(m.unmapped.len(), 7);
        let edge = ghostty("font-size = 4\nfont-size = 512\n");
        assert!(edge.unmapped.is_empty());
        assert!(upsert("", &edge.edits).contains("font_size = 512"));
    }

    #[test]
    fn a_later_line_for_a_setting_wins() {
        let m = ghostty("font-size = 12\nfont-size = 16\n");
        assert_eq!(upsert("", &m.edits).matches("font_size").count(), 1);
        assert!(upsert("", &m.edits).contains("font_size = 16"));
    }

    fn temp(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rusty-term-migrate-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn dry_run_writes_nothing_and_write_keeps_the_file_and_backs_it_up() {
        let dir = temp("write");
        let (src, conf) = (dir.join("ghostty"), dir.join("config.toml"));
        std::fs::write(&src, GHOSTTY).expect("source");
        let before = "# mine\nscrollback = 500\n\n[window]\nfont-size = 11\n";
        std::fs::write(&conf, before).expect("config");
        let req = Request {
            from: "ghostty",
            source: Some(&src),
            target: &conf,
            write: false,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        run(&req, &mut out, &mut err).expect("dry");
        assert_eq!(std::fs::read_to_string(&conf).expect("read"), before);
        assert!(
            String::from_utf8(out)
                .expect("utf8")
                .contains("font_size = 14")
        );
        assert!(
            String::from_utf8(err)
                .expect("utf8")
                .ends_with("nothing written\n")
        );
        let req = Request { write: true, ..req };
        run(&req, &mut Vec::new(), &mut Vec::new()).expect("write");
        assert_eq!(
            std::fs::read_to_string(dir.join("config.toml.bak")).expect("bak"),
            before
        );
        let after = std::fs::read_to_string(&conf).expect("after");
        assert!(after.starts_with("# mine\nscrollback = 500"), "{after}");
        let (cfg, warnings) = parse(&after);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            (cfg.scrollback, cfg.font_size, cfg.padding),
            (Some(500), Some(14.0), Some(6))
        );
        let _gone = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_binary_plist_gets_the_conversion_hint_not_a_utf8_error() {
        let dir = temp("binplist");
        let file = dir.join("p.plist");
        std::fs::write(&file, b"bplist00\xff\xfe\x80").unwrap();
        let target = dir.join("config.toml");
        let req = Request {
            from: "iterm2",
            source: Some(&file),
            target: &target,
            write: true,
        };
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let err = run(&req, &mut o, &mut e).unwrap_err();
        assert!(err.contains("plutil -convert xml1"), "{err}");
        assert!(!target.exists());
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        let err = run(&req, &mut o, &mut e).unwrap_err();
        assert!(err.contains("not UTF-8"), "{err}");
    }

    #[test]
    fn only_iterm2_gets_the_binary_plist_check() {
        let dir = temp("bplistlua");
        let file = dir.join("wezterm.lua");
        std::fs::write(&file, "bplist = 1\nconfig.font_size = 12\n").unwrap();
        let target = dir.join("config.toml");
        let req = Request {
            from: "wezterm",
            source: Some(&file),
            target: &target,
            write: false,
        };
        let (mut o, mut e) = (Vec::new(), Vec::new());
        run(&req, &mut o, &mut e).unwrap();
        assert!(String::from_utf8(o).unwrap().contains("font_size"));
    }

    #[test]
    fn an_unknown_source_or_a_missing_file_is_an_error() {
        let conf = std::env::temp_dir().join("rusty-term-migrate-none.toml");
        let none = Path::new("/nonexistent/ghostty");
        let req = Request {
            from: "ghostty",
            source: Some(none),
            target: &conf,
            write: false,
        };
        assert!(run(&req, &mut Vec::new(), &mut Vec::new()).is_err());
        let req = Request {
            from: "screen",
            source: Some(none),
            target: &conf,
            write: false,
        };
        assert!(run(&req, &mut Vec::new(), &mut Vec::new()).is_err());
    }
}
