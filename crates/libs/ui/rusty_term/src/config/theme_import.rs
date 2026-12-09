//! Import Ghostty and iTerm2 colour schemes as T1 theme files (C61 T2, card
//! #1535, handoff D512). Hand-written, no plist or XML crate.
//!
//! * Ghostty: `key = value` lines. `background`, `foreground`, `cursor-color`
//!   and `palette = N=#rrggbb` (N 0 to 15) are read; `palette` 16 to 255 and
//!   every other key (selection, font, ...) are skipped.
//! * iTerm2 `.itermcolors`: an XML plist of colour dicts. `Ansi 0..15 Color`,
//!   `Background Color`, `Foreground Color` and `Cursor Color` are read; their
//!   `Red/Green/Blue Component` reals (0 to 1) become sRGB bytes. Alpha and
//!   colour space are ignored (D74: sRGB only).
//!
//! Strict like [`super::theme_file`]: a bad value rejects the whole file, and
//! so does a file that sets no colour. A theme that gives no cursor colour
//! gets its foreground, not the default theme's cursor (which may not contrast
//! with the imported background). Other missing keys inherit the default.

use std::path::{Path, PathBuf};

use super::theme_file::{is_stem, read_capped};
use crate::core::Theme;

/// Parse either format, picked by content: XML plist or Ghostty text.
pub fn parse(text: &str) -> Result<Theme, String> {
    if text.trim_start().starts_with("bplist") {
        return Err("binary plist; export as XML (.itermcolors) instead".into());
    }
    if text.contains("<plist") {
        parse_iterm(text)
    } else {
        parse_ghostty(text)
    }
}

/// Which slot a colour name fills.
#[derive(Clone, Copy)]
enum Slot {
    Fg,
    Bg,
    Cursor,
    Ansi(usize),
}

/// Accumulates slots, then applies the cursor fallback and the empty check.
#[derive(Default)]
struct Build {
    theme: Option<Theme>,
    cursor_set: bool,
}

impl Build {
    fn set(&mut self, slot: Slot, rgb: u32) {
        let t = self.theme.get_or_insert_with(Theme::default);
        match slot {
            Slot::Fg => t.fg = rgb,
            Slot::Bg => t.bg = rgb,
            Slot::Cursor => {
                t.cursor = rgb;
                self.cursor_set = true;
            }
            Slot::Ansi(n) => t.palette16[n] = rgb,
        }
    }

    fn finish(self) -> Result<Theme, String> {
        let mut t = self.theme.ok_or("no colours found")?;
        if !self.cursor_set {
            t.cursor = t.fg;
        }
        Ok(t)
    }
}

/// `#rrggbb` or `rrggbb` (what Ghostty writes). Names and `#rgb` are refused.
pub(super) fn hex(s: &str) -> Result<u32, String> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("`{s}` is not a #RRGGBB colour"));
    }
    u32::from_str_radix(h, 16).map_err(|e| e.to_string())
}

/// Parse a Ghostty theme file.
pub fn parse_ghostty(text: &str) -> Result<Theme, String> {
    let mut b = Build::default();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |e: String| format!("line {}: {e}", idx + 1);
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| at("expected `key = value`".into()))?;
        let value = value.trim().trim_matches('"');
        match key.trim() {
            "foreground" => b.set(Slot::Fg, hex(value).map_err(at)?),
            "background" => b.set(Slot::Bg, hex(value).map_err(at)?),
            "cursor-color" => b.set(Slot::Cursor, hex(value).map_err(at)?),
            "palette" => {
                let (n, rgb) = value
                    .split_once('=')
                    .ok_or_else(|| at("palette needs `N=#RRGGBB`".into()))?;
                let n: u8 = n
                    .trim()
                    .parse()
                    .map_err(|_| at(format!("palette index `{}` is not 0-255", n.trim())))?;
                let rgb = hex(rgb).map_err(at)?;
                if n < 16 {
                    b.set(Slot::Ansi(n as usize), rgb);
                }
            }
            _ => {}
        }
    }
    b.finish()
}

/// One piece of an XML document.
pub(super) enum Tok<'a> {
    Open(&'a str),
    Close(&'a str),
    /// `<true/>`: an element with no content, and its name.
    Empty(&'a str),
    Text(&'a str),
}

/// Split XML into tags and text. Comments, `<?...?>` and `<!DOCTYPE ...>` are
/// dropped. No entities are decoded (none appear in a colour scheme's names
/// that matter here).
pub(super) fn tokens(xml: &str) -> Result<Vec<Tok<'_>>, String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            out.push(Tok::Text(rest));
            break;
        };
        if lt > 0 {
            out.push(Tok::Text(&rest[..lt]));
        }
        rest = &rest[lt..];
        if let Some(r) = rest.strip_prefix("<!--") {
            let end = r.find("-->").ok_or("unterminated XML comment")?;
            rest = &r[end + 3..];
            continue;
        }
        let gt = rest.find('>').ok_or("unterminated XML tag")?;
        let inner = &rest[1..gt];
        rest = &rest[gt + 1..];
        if inner.starts_with('?') || inner.starts_with('!') {
            continue;
        }
        if let Some(c) = inner.strip_prefix('/') {
            out.push(Tok::Close(c.trim()));
        } else if inner.ends_with('/') {
            out.push(Tok::Empty(
                inner
                    .trim_end_matches('/')
                    .split_whitespace()
                    .next()
                    .unwrap_or(""),
            ));
        } else {
            let tag = inner.split_whitespace().next().unwrap_or("");
            out.push(Tok::Open(tag));
        }
    }
    Ok(out)
}

/// A colour name from the plist key, as a slot.
fn iterm_slot(key: &str) -> Option<Slot> {
    match key {
        "Foreground Color" => Some(Slot::Fg),
        "Background Color" => Some(Slot::Bg),
        "Cursor Color" => Some(Slot::Cursor),
        k => {
            let n: usize = k
                .strip_prefix("Ansi ")?
                .strip_suffix(" Color")?
                .parse()
                .ok()?;
            (n < 16).then_some(Slot::Ansi(n))
        }
    }
}

/// A 0 to 1 component as a byte.
fn component(text: &str, key: &str) -> Result<u8, String> {
    let v: f64 = text
        .trim()
        .parse()
        .map_err(|_| format!("{key}: `{}` is not a number", text.trim()))?;
    if !(0.0..=1.0).contains(&v) {
        return Err(format!("{key}: {v} is outside 0 to 1"));
    }
    Ok((v * 255.0).round() as u8)
}

/// A top-level value that is not a dict ends its key. A colour key with such a
/// value is a bad file, not a colour to skip.
fn scalar_value(depth: usize, top_key: &mut Option<String>) -> Result<(), String> {
    if depth != 1 {
        return Ok(());
    }
    match top_key.take().as_deref() {
        Some(k) if iterm_slot(k).is_some() => Err(format!("`{k}` is not a colour dict")),
        _ => Ok(()),
    }
}

/// Parse an iTerm2 `.itermcolors` XML plist.
pub fn parse_iterm(xml: &str) -> Result<Theme, String> {
    let mut b = Build::default();
    let (mut depth, mut text) = (0usize, "");
    let mut top_key: Option<String> = None;
    let mut comp_key: Option<String> = None;
    let mut rgb: [Option<u8>; 3] = [None; 3];
    for tok in tokens(xml)? {
        match tok {
            Tok::Text(t) if !t.trim().is_empty() => text = t,
            Tok::Text(_) => {}
            Tok::Open("dict") => {
                depth += 1;
                if depth == 2 {
                    rgb = [None; 3];
                }
            }
            Tok::Open(_) => text = "",
            Tok::Empty(_) => {
                scalar_value(depth, &mut top_key)?;
                comp_key = None;
            }
            Tok::Close("dict") => {
                if depth == 2
                    && let Some(slot) = top_key.take().as_deref().and_then(iterm_slot)
                {
                    let [r, g, bl] = rgb;
                    let miss = |c: &str| format!("a colour is missing its {c} Component");
                    let r = r.ok_or_else(|| miss("Red"))?;
                    let g = g.ok_or_else(|| miss("Green"))?;
                    let bl = bl.ok_or_else(|| miss("Blue"))?;
                    b.set(slot, u32::from_be_bytes([0, r, g, bl]));
                }
                depth = depth.checked_sub(1).ok_or("unbalanced </dict>")?;
            }
            Tok::Close(name) => {
                match (depth, name) {
                    (1, "key") => top_key = Some(text.trim().to_string()),
                    (2, "key") => comp_key = Some(text.trim().to_string()),
                    (2, "real" | "integer") => {
                        if let Some(k) = comp_key.take() {
                            let slot = match k.as_str() {
                                "Red Component" => Some(0),
                                "Green Component" => Some(1),
                                "Blue Component" => Some(2),
                                _ => None,
                            };
                            if let Some(i) = slot {
                                rgb[i] = Some(component(text, &k)?);
                            }
                        }
                    }
                    (2, _) => comp_key = None,
                    (1, _) => scalar_value(depth, &mut top_key)?,
                    _ => {}
                }
                text = "";
            }
        }
    }
    if depth != 0 {
        return Err("unbalanced <dict>".into());
    }
    b.finish()
}

/// `[colors]` text for `theme`: every key, so the file is self-contained.
pub fn to_toml(theme: &Theme) -> String {
    let mut s = format!(
        "[colors]\nforeground = \"#{:06x}\"\nbackground = \"#{:06x}\"\ncursor = \"#{:06x}\"\n",
        theme.fg, theme.bg, theme.cursor
    );
    for (i, c) in theme.palette16.iter().enumerate() {
        s.push_str(&format!("color{i} = \"#{c:06x}\"\n"));
    }
    s
}

/// Write `<dir>/<name>.toml`, creating `dir`. Never overwrites: a name that
/// already has a file is an error, so an import cannot clobber a hand edit.
pub fn write_theme(dir: &Path, name: &str, theme: &Theme) -> Result<PathBuf, String> {
    use std::io::Write;
    if !is_stem(name) {
        return Err(format!("`{name}` cannot be a theme name"));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{name}.toml"));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(to_toml(theme).as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Import `source` into `dir`, named after the file stem (`Nord.itermcolors`
/// becomes `Nord`, a Ghostty file `nord` stays `nord`).
pub fn import_file(source: &Path, dir: &Path) -> Result<PathBuf, String> {
    let name = source
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("source has no usable file name")?;
    let text = read_capped(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let theme = parse(&text).map_err(|e| format!("{}: {e}", source.display()))?;
    write_theme(dir, name, &theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GHOSTTY: &str = "# nord\npalette = 0=#3b4252\npalette = 15=#eceff4\npalette = 200=#000000\nbackground = #2e3440\nforeground = d8dee9\nselection-background = #4c566a\nfont-size = 12\n";

    fn plist(entries: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?>\n<!DOCTYPE plist PUBLIC \"x\" \"y\">\n<plist version=\"1.0\"><dict>{entries}</dict></plist>"
        )
    }

    fn color(name: &str, r: f64, g: f64, b: f64) -> String {
        format!(
            "<key>{name}</key><dict><key>Alpha Component</key><real>1</real><key>Blue Component</key><real>{b}</real><key>Color Space</key><string>sRGB</string><key>Green Component</key><real>{g}</real><key>Red Component</key><real>{r}</real></dict>"
        )
    }

    #[test]
    fn ghostty_reads_colours_and_skips_the_rest() {
        let t = parse(GHOSTTY).unwrap();
        assert_eq!((t.bg, t.fg), (0x2e3440, 0xd8dee9));
        assert_eq!((t.palette16[0], t.palette16[15]), (0x3b4252, 0xeceff4));
        assert_eq!(t.cursor, t.fg, "no cursor-color falls back to foreground");
        assert_eq!(t.palette16[1], Theme::default().palette16[1]);
        let c = parse_ghostty("cursor-color = #ff0000\nforeground = #00ff00\n").unwrap();
        assert_eq!(c.cursor, 0xff0000);
    }

    #[test]
    fn ghostty_rejects_bad_input_with_a_line_number() {
        for (bad, line) in [
            ("foreground = red\n", "line 1"),
            ("background = #12345\n", "line 1"),
            ("\nforeground\n", "line 2"),
            ("palette = 300=#000000\n", "line 1"),
            ("palette = 1\n", "line 1"),
            ("palette = 1=#xyzxyz\n", "line 1"),
        ] {
            let e = parse(bad).unwrap_err();
            assert!(e.starts_with(line), "{bad:?}: {e}");
        }
        for empty in ["", "# only a comment\n", "font-size = 12\n"] {
            assert!(parse(empty).is_err(), "{empty:?}");
        }
    }

    #[test]
    fn iterm_reads_components_as_bytes() {
        let xml = plist(&format!(
            "{}{}{}{}",
            color("Ansi 1 Color", 1.0, 0.0, 0.5),
            color("Background Color", 0.0, 0.0, 0.0),
            color("Foreground Color", 1.0, 1.0, 1.0),
            color("Ansi 16 Color", 1.0, 1.0, 1.0),
        ));
        let t = parse(&xml).unwrap();
        assert_eq!(t.palette16[1], 0xff0080);
        assert_eq!((t.bg, t.fg), (0x000000, 0xffffff));
        assert_eq!(t.cursor, 0xffffff);
    }

    #[test]
    fn iterm_rejects_malformed_plists() {
        let one = |inner: &str| plist(&format!("<key>Ansi 0 Color</key><dict>{inner}</dict>"));
        for bad in [
            one(
                "<key>Red Component</key><real>2</real><key>Green Component</key><real>0</real><key>Blue Component</key><real>0</real>",
            ),
            one(
                "<key>Red Component</key><real>x</real><key>Green Component</key><real>0</real><key>Blue Component</key><real>0</real>",
            ),
            one("<key>Red Component</key><real>1</real>"),
            "<plist><dict></dict></dict></plist>".into(),
            "<plist><dict><key>Ansi 0 Color</key><dict>".into(),
            "<plist><dict><!-- never closed </dict></plist>".into(),
            "<plist><dict".into(),
            plist("<key>Foreground Color</key><string>invalid</string>"),
            plist("<key>Foreground Color</key><true/>"),
            plist("<key>Ansi 3 Color</key><array></array>"),
            plist(""),
            "bplist00\u{1}".into(),
        ] {
            assert!(parse(&bad).is_err(), "accepted: {bad}");
        }
    }

    #[test]
    fn iterm_ignores_other_keys_and_nested_dicts() {
        let xml = plist(&format!(
            "<key>Badge</key><dict><key>Deep</key><dict><key>Red Component</key><real>1</real></dict></dict><key>Selection Color</key><dict><key>Red Component</key><real>1</real></dict>{}",
            color("Ansi 2 Color", 0.0, 1.0, 0.0)
        ));
        let t = parse(&xml).unwrap();
        assert_eq!(t.palette16[2], 0x00ff00);
        assert_eq!(t.bg, Theme::default().bg);
    }

    #[test]
    fn written_files_parse_back_and_are_never_overwritten() {
        let d = std::env::temp_dir().join(format!("rt-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("nord"), GHOSTTY).unwrap();
        let themes = d.join("themes");
        let out = import_file(&src.join("nord"), &themes).unwrap();
        assert_eq!(out, themes.join("nord.toml"));
        let back = super::super::theme_file::resolve("nord", Some(&themes)).unwrap();
        assert_eq!(back, parse(GHOSTTY).unwrap());
        let e = import_file(&src.join("nord"), &themes).unwrap_err();
        assert!(e.contains("nord.toml"), "{e}");
        assert!(write_theme(&themes, "../x", &back).is_err());
        assert!(import_file(&src.join("missing"), &themes).is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
