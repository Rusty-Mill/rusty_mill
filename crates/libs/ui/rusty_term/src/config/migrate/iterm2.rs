//! iTerm2's preferences (`com.googlecode.iterm2.plist`), read as an XML plist
//! with no plist crate (C60, D682). Binary plists are refused: convert a copy
//! with `plutil -convert xml1`.
//!
//! The profile that counts is the "New Bookmarks" entry whose "Guid" is the
//! "Default Bookmark Guid"; with no match, the first profile, and the output
//! says so.

use super::super::theme_import::{Tok, tokens};
use super::{ANSI, FONT_PX, Mapped, rgb, toml_string};

#[derive(Debug, PartialEq)]
enum P {
    Dict(Vec<(String, P)>),
    Arr(Vec<P>),
    Str(String),
    Num(f64),
    Other,
}

impl P {
    fn get(&self, key: &str) -> Option<&P> {
        match self {
            P::Dict(d) => d.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(P::Str(s)) => Some(s),
            _ => None,
        }
    }
}

struct Reader<'a> {
    t: Vec<Tok<'a>>,
    i: usize,
}

impl<'a> Reader<'a> {
    /// Steps over the layout between elements; a string's own text is read by
    /// [`Reader::text`], which does not skip.
    fn skip_ws(&mut self) {
        while matches!(self.t.get(self.i), Some(Tok::Text(s)) if s.trim().is_empty()) {
            self.i += 1;
        }
    }

    fn next(&mut self) -> Option<&Tok<'a>> {
        self.skip_ws();
        self.i += 1;
        self.t.get(self.i - 1)
    }

    fn peek_open(&mut self, name: &str) -> bool {
        self.skip_ws();
        matches!(self.t.get(self.i), Some(Tok::Open(n)) if *n == name)
    }

    fn expect_close(&mut self, name: &str) -> Result<(), String> {
        match self.next() {
            Some(Tok::Close(n)) if *n == name => Ok(()),
            _ => Err(format!("expected </{name}>")),
        }
    }

    /// The text of a simple element, up to its close.
    fn text(&mut self, name: &str) -> Result<String, String> {
        let text = match self.t.get(self.i) {
            Some(Tok::Text(s)) => {
                let s = (*s).to_owned();
                self.i += 1;
                s
            }
            _ => String::new(),
        };
        self.expect_close(name)?;
        decode(&text)
    }

    fn value(&mut self) -> Result<P, String> {
        match self.next().ok_or("unexpected end of the plist")? {
            Tok::Empty(n) => Ok(match *n {
                "string" => P::Str(String::new()),
                "dict" => P::Dict(Vec::new()),
                "array" => P::Arr(Vec::new()),
                _ => P::Other,
            }),
            Tok::Open("dict") => {
                let mut d = Vec::new();
                while {
                    self.skip_ws();
                    !matches!(self.t.get(self.i), Some(Tok::Close("dict")))
                } {
                    if !self.peek_open("key") {
                        return Err("expected <key> in a <dict>".into());
                    }
                    self.i += 1;
                    let k = self.text("key")?;
                    if d.iter().any(|(k2, _)| *k2 == k) {
                        return Err(format!("the key `{k}` appears twice in one <dict>"));
                    }
                    d.push((k, self.value()?));
                }
                self.i += 1;
                Ok(P::Dict(d))
            }
            Tok::Open("array") => {
                let mut a = Vec::new();
                while {
                    self.skip_ws();
                    !matches!(self.t.get(self.i), Some(Tok::Close("array")))
                } {
                    if self.i >= self.t.len() {
                        return Err("unterminated <array>".into());
                    }
                    a.push(self.value()?);
                }
                self.i += 1;
                Ok(P::Arr(a))
            }
            Tok::Open("string") => Ok(P::Str(self.text("string")?)),
            Tok::Open(n @ ("real" | "integer")) => {
                let n = *n;
                let s = self.text(n)?;
                s.trim()
                    .parse()
                    .map(P::Num)
                    .map_err(|_| format!("`{}` is not a number", s.trim()))
            }
            Tok::Open(n) => {
                // data, date, and anything else: skipped to its close.
                let n = *n;
                while !matches!(self.t.get(self.i), Some(Tok::Close(c)) if *c == n) {
                    if self.i >= self.t.len() {
                        return Err(format!("unterminated <{n}>"));
                    }
                    self.i += 1;
                }
                self.i += 1;
                Ok(P::Other)
            }
            _ => Err("unexpected text or close tag".into()),
        }
    }
}

/// XML 1.0 `Char`: tab, newline, return, and the printable ranges.
fn xml_char(c: u32) -> bool {
    matches!(c, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF)
}

/// Text with its built-in character references decoded (`&amp; &lt; &gt;
/// &quot; &apos;`, `&#N;`, `&#xH;`). Any other `&` is refused: a name would
/// mean something we do not know.
fn decode(s: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let (name, after) = tail
            .split_once(';')
            .ok_or_else(|| "a `&` that is not a character reference".to_owned())?;
        let c = match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            n => {
                let code = match n.strip_prefix("#x").or_else(|| n.strip_prefix("#X")) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => n.strip_prefix('#').and_then(|d| d.parse().ok()),
                };
                code.filter(|c| xml_char(*c))
                    .and_then(char::from_u32)
                    .ok_or_else(|| format!("the reference `&{n};` is not supported"))?
            }
        };
        out.push(c);
        rest = after;
    }
    out.push_str(rest);
    Ok(out)
}

fn parse(xml: &str) -> Result<P, String> {
    if xml.contains("<![CDATA[") {
        return Err("CDATA sections are not read".into());
    }
    if xml.trim_start().starts_with("bplist") {
        return Err(BINARY.into());
    }
    let mut r = Reader {
        t: tokens(xml)?,
        i: 0,
    };
    if !matches!(r.next(), Some(Tok::Open("plist"))) {
        return Err("not an XML plist".into());
    }
    let v = r.value()?;
    r.expect_close("plist")?;
    Ok(v)
}

/// A colour dict as a byte triple; alpha and colour space are ignored.
fn colour(p: &P) -> Result<u32, String> {
    let comp = |k: &str| match p.get(k) {
        Some(P::Num(v)) if (0.0..=1.0).contains(v) => Ok((v * 255.0).round() as u32),
        _ => Err(format!("{k} is missing or not 0 to 1")),
    };
    Ok(comp("Red Component")? << 16 | comp("Green Component")? << 8 | comp("Blue Component")?)
}

fn slot(key: &str) -> Option<&'static str> {
    match key {
        "Foreground Color" => Some("foreground"),
        "Background Color" => Some("background"),
        "Cursor Color" => Some("cursor"),
        k => {
            let n: usize = k
                .strip_prefix("Ansi ")?
                .strip_suffix(" Color")?
                .parse()
                .ok()?;
            ANSI.get(n).copied()
        }
    }
}

/// `0.9` for `0.9000000000000001`: three places, no trailing zeros.
fn short(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The hint for a binary plist, whose file is not UTF-8 text at all.
pub(super) const BINARY: &str =
    "binary plist: run `plutil -convert xml1 -o COPY.plist FILE` and migrate COPY.plist";

pub(super) fn iterm2(text: &str) -> Mapped {
    let mut out = Mapped::default();
    let root = match parse(text) {
        Ok(r) => r,
        Err(e) => {
            out.unmapped.push(format!("the file was not read ({e})"));
            return out;
        }
    };
    let Some(P::Arr(profiles)) = root.get("New Bookmarks") else {
        out.unmapped
            .push("no \"New Bookmarks\" profiles in the file".into());
        return out;
    };
    let guid = root.str("Default Bookmark Guid");
    let mut matching = profiles
        .iter()
        .filter(|p| guid.is_some() && p.str("Guid") == guid);
    let found = matching.next();
    if matching.next().is_some() {
        out.unmapped
            .push("the default Guid matches more than one profile: nothing read".into());
        return out;
    }
    let Some(profile) = found.or(profiles.first()) else {
        out.unmapped.push("\"New Bookmarks\" is empty".into());
        return out;
    };
    let name = profile.str("Name").unwrap_or("?");
    if found.is_none() {
        out.unmapped.push(format!(
            "no profile has the default Guid: read the first, \"{name}\""
        ));
    }
    let P::Dict(entries) = profile else {
        return out;
    };
    let mut other = 0usize;
    for (key, v) in entries {
        match (key.as_str(), v) {
            ("Normal Font", P::Str(f)) => {
                // "Name 13": the size is the last word.
                match f.rsplit_once(' ').and_then(|(_, n)| n.parse::<f32>().ok()) {
                    Some(px) if (FONT_PX.0..=FONT_PX.1).contains(&px) => {
                        out.set("window", "font_size", px.to_string())
                    }
                    _ => out
                        .unmapped
                        .push(format!("Normal Font `{f}` (size not 4 to 512)")),
                }
            }
            ("Transparency", P::Num(t)) if (0.0..=1.0).contains(t) => {
                out.set("window", "opacity", short(1.0 - t))
            }
            ("Transparency", _) => out.unmapped.push("Transparency (not 0.0 to 1.0)".into()),
            ("Custom Command", P::Str(c)) if c == "Yes" => {
                match entries.iter().find(|(k, _)| k == "Command").map(|(_, v)| v) {
                    Some(P::Str(cmd)) if !cmd.is_empty() && !cmd.contains(char::is_whitespace) => {
                        out.set("", "shell", toml_string(cmd))
                    }
                    _ => out
                        .unmapped
                        .push("Command (not a plain program path)".into()),
                }
            }
            (k, P::Dict(_)) if slot(k).is_some() => match colour(v) {
                Ok(c) => out.set("colors", slot(k).unwrap_or_default(), rgb(c)),
                Err(e) => out.unmapped.push(format!("{k} ({e})")),
            },
            _ => other += 1,
        }
    }
    out.unmapped.push(format!(
        "{other} other settings of profile \"{name}\" have no rusty_term equal"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(k: &str, r: f64, g: f64, b: f64) -> String {
        format!(
            "<key>{k}</key><dict><key>Alpha Component</key><real>1</real><key>Blue Component</key><real>{b}</real><key>Green Component</key><real>{g}</real><key>Red Component</key><real>{r}</real></dict>"
        )
    }

    fn profile(guid: &str, extra: &str) -> String {
        format!(
            "<dict><key>Guid</key><string>{guid}</string><key>Name</key><string>P{guid}</string>{extra}</dict>"
        )
    }

    fn file(default: &str, profiles: &[String]) -> String {
        format!(
            "<?xml version=\"1.0\"?><!DOCTYPE plist PUBLIC \"x\" \"y\"><plist version=\"1.0\"><dict><key>Default Bookmark Guid</key><string>{default}</string><key>New Bookmarks</key><array>{}</array></dict></plist>",
            profiles.concat()
        )
    }

    fn got(m: &Mapped) -> Vec<(&'static str, &'static str, String)> {
        m.edits
            .iter()
            .map(|e| (e.section, e.key, e.value.clone().unwrap_or_default()))
            .collect()
    }

    #[test]
    fn the_default_profile_maps_and_the_rest_is_counted() {
        let rich = format!(
            "<key>Normal Font</key><string>Menlo-Regular 13</string><key>Transparency</key><real>0.1</real><key>Custom Command</key><string>Yes</string><key>Command</key><string>/bin/zsh</string>{}{}{}<key>Badge Text</key><string>x</string>",
            col("Foreground Color", 1.0, 0.0, 0.0),
            col("Ansi 15 Color", 0.0, 1.0, 0.0),
            col("Cursor Color", 0.0, 0.0, 1.0),
        );
        let m = iterm2(&file(
            "B",
            &[
                profile("A", "<key>Transparency</key><real>0.9</real>"),
                profile("B", &rich),
            ],
        ));
        let g = got(&m);
        assert!(g.contains(&("window", "font_size", "13".into())), "{g:?}");
        assert!(g.contains(&("window", "opacity", "0.9".into())));
        assert!(g.contains(&("", "shell", "\"/bin/zsh\"".into())));
        assert!(g.contains(&("colors", "foreground", "\"#ff0000\"".into())));
        assert!(g.contains(&("colors", "color15", "\"#00ff00\"".into())));
        assert!(g.contains(&("colors", "cursor", "\"#0000ff\"".into())));
        assert_eq!(g.len(), 6, "{g:?}");
        assert_eq!(m.unmapped.len(), 1, "{:?}", m.unmapped);
        assert!(m.unmapped[0].contains("PB"), "{:?}", m.unmapped);
    }

    #[test]
    fn a_pretty_printed_plist_reads_and_string_whitespace_is_kept() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Default Bookmark Guid</key>\n\t<string>A</string>\n\t<key>New Bookmarks</key>\n\t<array>\n\t\t<dict>\n\t\t\t<key>Guid</key>\n\t\t\t<string>A</string>\n\t\t\t<key>Transparency</key>\n\t\t\t<real>0.25</real>\n\t\t\t<key>Custom Command</key>\n\t\t\t<string>Yes</string>\n\t\t\t<key>Command</key>\n\t\t\t<string> </string>\n\t\t\t<key>Empty</key>\n\t\t\t<array/>\n\t\t</dict>\n\t</array>\n</dict>\n</plist>\n";
        let m = iterm2(xml);
        assert_eq!(
            got(&m),
            vec![("window", "opacity", "0.75".into())],
            "{:?}",
            m.unmapped
        );
        assert!(
            m.unmapped.iter().any(|u| u.contains("Command")),
            "{:?}",
            m.unmapped
        );
    }

    #[test]
    fn no_default_guid_reads_the_first_profile_and_says_so() {
        let m = iterm2(&file(
            "Z",
            &[profile("A", "<key>Transparency</key><real>0.5</real>")],
        ));
        assert_eq!(got(&m), vec![("window", "opacity", "0.5".into())]);
        assert!(m.unmapped[0].contains("first"), "{:?}", m.unmapped);
    }

    #[test]
    fn unreadable_files_map_nothing_and_say_why() {
        let dup = "<plist><dict><key>a</key><string>1</string><key>a</key><string>2</string></dict></plist>".to_owned();
        for bad in [
            "bplist00\\u{1}".to_owned(),
            "not xml".to_owned(),
            dup,
            "<plist><dict><key>New Bookmarks</key><array>".to_owned(),
            file("A", &[profile("A", ""), profile("A", "")]),
            "<plist><dict><key>New Bookmarks</key><array></array></dict></plist>".to_owned(),
        ] {
            let m = iterm2(&bad);
            assert!(m.edits.is_empty(), "{bad}");
            assert_eq!(m.unmapped.len(), 1, "{bad}: {:?}", m.unmapped);
        }
    }

    #[test]
    fn bad_values_are_listed_and_not_mapped() {
        let extra = format!(
            "<key>Normal Font</key><string>Menlo 2</string><key>Transparency</key><real>7</real>{}<key>Custom Command</key><string>Yes</string><key>Command</key><string>a b</string>",
            col("Ansi 3 Color", 2.0, 0.0, 0.0)
        );
        let m = iterm2(&file("A", &[profile("A", &extra)]));
        assert!(m.edits.is_empty(), "{:?}", got(&m));
        assert_eq!(m.unmapped.len(), 5, "{:?}", m.unmapped);
    }
}

#[cfg(test)]
mod entity_tests {
    use super::*;

    #[test]
    fn references_decode_and_unknown_ones_are_refused() {
        assert_eq!(
            decode("a&amp;b&lt;&#65;&#x42;&apos;&quot;").as_deref(),
            Ok("a&b<AB'\"")
        );
        for bad in [
            "&nbsp;",
            "a & b",
            "&#xZZ;",
            "&#1114112;",
            "&amp",
            "&#0;",
            "&#x1;",
            "&#xD800;",
            "&#xFFFE;",
            "&#xB;",
        ] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn mapped_strings_are_decoded_and_keys_compare_decoded() {
        let p = "<key>Guid</key><string>A</string><key>Custom Command</key><string>Yes</string><key>Command</key><string>/opt/&#x61;/zsh</string>";
        let xml = format!(
            "<plist><dict><key>Default Bookmark Guid</key><string>A</string><key>New Bookmarks</key><array><dict>{p}</dict></array></dict></plist>"
        );
        let m = iterm2(&xml);
        assert_eq!(
            m.edits[0].value.as_deref(),
            Some("\"/opt/a/zsh\""),
            "{:?}",
            m.unmapped
        );
        let dup = "<plist><dict><key>Ansi&#32;1</key><string>1</string><key>Ansi 1</key><string>2</string></dict></plist>";
        assert!(iterm2(dup).edits.is_empty());
        assert!(
            iterm2(dup).unmapped[0].contains("twice"),
            "{:?}",
            iterm2(dup).unmapped
        );
        let cdata = "<plist><dict><key>a</key><string><![CDATA[x]]></string></dict></plist>";
        assert!(iterm2(cdata).unmapped[0].contains("CDATA"));
        let guid = "<plist><dict><key>Default Bookmark Guid</key><string>A&amp;B</string><key>New Bookmarks</key><array><dict><key>Guid</key><string>A&#38;B</string><key>Transparency</key><real>0.5</real></dict></array></dict></plist>";
        assert_eq!(iterm2(guid).edits.len(), 1);
        assert!(
            iterm2(guid).unmapped.iter().all(|u| !u.contains("first")),
            "{:?}",
            iterm2(guid).unmapped
        );
    }
}
