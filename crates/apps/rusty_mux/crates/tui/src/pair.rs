//! The `pair` overlay (C57 slice 3, docs/projects/mux/PAIRING.md): asks for
//! the principal to admit, shows what admitting it grants, and on a yes
//! makes the token with `rusty-mux-ctl pair ... --yes` on this host and
//! shows its QR code. Nothing goes over the wire: the pairing file is edited
//! by ctl exactly as `rusty-mux-ctl pair` does, so this works only against a
//! server on this host (set `RUSTY_MUX_PAIR_FILE` and `RUSTY_MUX_PAIR_ADDRESS`
//! for it). The token is shown once and is not kept: closing the overlay
//! drops every line of it.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use rusty_term_core::char_width;

/// Longest principal typed (`ts-node:` plus a node name, or a login).
const MAX_PRINCIPAL: usize = 128;

/// Where and how ctl makes tokens, from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    ctl: String,
    file: String,
    address: String,
    fingerprint: Option<String>,
}

impl Settings {
    /// Reads `RUSTY_MUX_PAIR_FILE` (the pairing file of the server on this
    /// host, whose directory must exist), `RUSTY_MUX_PAIR_ADDRESS` (the
    /// `HOST:PORT` of its tailnet listener, as the phone reaches it),
    /// optionally `RUSTY_MUX_PAIR_FINGERPRINT` and `RUSTY_MUX_CTL`. The error
    /// says what to set.
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let need = |name: &str| {
            get(name)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("set {name} to pair a device from here"))
        };
        let file = need("RUSTY_MUX_PAIR_FILE")?;
        let address = need("RUSTY_MUX_PAIR_ADDRESS")?;
        let parent = Path::new(&file)
            .parent()
            .filter(|p| !p.as_os_str().is_empty());
        if !parent.is_none_or(Path::is_dir) {
            return Err(format!(
                "{file}: its directory is not on this host; pairing edits the server's file here"
            ));
        }
        Ok(Self {
            ctl: get("RUSTY_MUX_CTL")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "rusty-mux-ctl".into()),
            file,
            address,
            fingerprint: get("RUSTY_MUX_PAIR_FINGERPRINT").filter(|v| !v.is_empty()),
        })
    }

    /// The arguments of the `pair` command that makes a token named `name`
    /// for `principal`, already confirmed.
    fn args(&self, name: &str, principal: &str) -> Vec<String> {
        let mut args = vec![
            "pair".into(),
            name.into(),
            "--for".into(),
            principal.into(),
            "--address".into(),
            self.address.clone(),
            "--file".into(),
            self.file.clone(),
        ];
        if let Some(f) = &self.fingerprint {
            args.extend(["--fingerprint".into(), f.clone()]);
        }
        args.push("--yes".into());
        args
    }

    /// Makes the token and returns the lines ctl printed: the QR code, the
    /// link, and when it is valid until. The name is from the clock, so a
    /// second token does not clash with the first.
    pub fn mint(&self, principal: &str) -> Result<Vec<String>, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let out = Command::new(&self.ctl)
            .args(self.args(&format!("tui-{now}"), principal))
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{}: {e}", self.ctl))?;
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stderr);
            return Err(text.trim().lines().next().unwrap_or("pair failed").into());
        }
        let text = String::from_utf8(out.stdout).map_err(|_| "ctl printed no text".to_string())?;
        Ok(text.lines().map(str::to_owned).collect())
    }
}

/// What the overlay is showing.
#[derive(Debug, PartialEq, Eq)]
enum Stage {
    /// Typing the principal.
    Ask(String),
    /// Showing what admitting it grants, waiting for a yes.
    Consent(String),
    /// The token's lines (QR code, link, expiry).
    Shown(Vec<String>),
    /// Why nothing was made.
    Failed(String),
}

/// What the caller does after a key.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Draw the overlay again.
    Open,
    /// Close it.
    Leave,
    /// Make a token for this principal, then call [`Pair::made`].
    Mint(String),
}

/// The overlay's state.
#[derive(Debug)]
pub struct Pair {
    stage: Stage,
}

/// The principal is `ts:LOGIN` or `ts-node:NAME`; ctl checks the rest.
fn principal_ok(text: &str) -> bool {
    let rest = text
        .strip_prefix("ts-node:")
        .or_else(|| text.strip_prefix("ts:"));
    rest.is_some_and(|r| !r.is_empty()) && !text.contains(char::is_whitespace)
}

/// What admitting `principal` grants, as `rusty-mux-ctl pair` says it.
fn consent(principal: &str) -> String {
    let scope = if principal.starts_with("ts-node:") {
        "this node only"
    } else {
        "all devices of this login"
    };
    format!(
        "admits {principal} ({scope}), with account-level power: its blocks run as the server's account"
    )
}

impl Pair {
    /// Opens on the principal prompt, or on why pairing is not set up.
    #[must_use]
    pub fn open(settings: &Result<Settings, String>) -> Self {
        let stage = match settings {
            Ok(_) => Stage::Ask(String::new()),
            Err(why) => Stage::Failed(why.clone()),
        };
        Self { stage }
    }

    /// Takes the keyboard `bytes`: text, Backspace, Enter, a lone Esc.
    /// A yes needs the whole consent text shown in a pane of `cols` x `rows`.
    pub fn keys(&mut self, bytes: &[u8], cols: usize, rows: usize) -> Step {
        // Ctrl-C cancels wherever it falls in a read; a lone Esc does (an Esc
        // with more bytes is a terminal sequence, such as an arrow key).
        if bytes == b"\x1b" || bytes.contains(&0x03) {
            return Step::Leave;
        }
        match &mut self.stage {
            Stage::Shown(_) | Stage::Failed(_) => Step::Leave,
            Stage::Ask(typed) => {
                let mut entered = false;
                for &b in bytes {
                    match b {
                        b'\r' | b'\n' if principal_ok(typed) => {
                            entered = true;
                            break;
                        }
                        0x7f | 0x08 => {
                            typed.pop();
                        }
                        0x20..=0x7e if typed.len() < MAX_PRINCIPAL => typed.push(char::from(b)),
                        _ => {}
                    }
                }
                if entered {
                    self.stage = Stage::Consent(std::mem::take(typed));
                }
                Step::Open
            }
            Stage::Consent(principal) => match bytes {
                // Only a distinct y confirms: Enter already submitted the
                // principal, so it must not also admit it.
                b"y" | b"Y" if consent_rows(principal, cols).len() + 1 > rows => Step::Open,
                b"y" | b"Y" => Step::Mint(std::mem::take(principal)),
                b"n" | b"N" => Step::Leave,
                _ => Step::Open,
            },
        }
    }

    /// Takes the result of making the token.
    pub fn made(&mut self, result: Result<Vec<String>, String>) {
        self.stage = match result {
            Ok(lines) => Stage::Shown(lines),
            Err(why) => Stage::Failed(why),
        };
    }

    /// Whether the overlay holds a token (for the caller to scrub on close).
    #[must_use]
    pub fn holds_token(&self) -> bool {
        matches!(self.stage, Stage::Shown(_))
    }
}

/// `text` broken into lines of at most `width` cells, at spaces where it can
/// be and inside a word where it cannot, so nothing is cut off.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for word in text.split(' ') {
        let need = word.chars().map(char_width).sum::<usize>();
        if !line.is_empty() && used + 1 + need > width {
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        if !line.is_empty() {
            line.push(' ');
            used += 1;
        }
        for c in word.chars() {
            let w = char_width(c);
            if used + w > width {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push(c);
            used += w;
        }
    }
    lines.push(line);
    lines
}

/// The consent screen for `principal` in `cols` columns: the title is not
/// part of it. Approval needs every one of these rows (and the title) shown.
fn consent_rows(principal: &str, cols: usize) -> Vec<String> {
    let mut rows = wrap(&consent(principal), cols);
    rows.extend(wrap("make a 5 minute, one-use token? y / n", cols));
    rows
}

/// `line` cut to `width` cells.
fn clip(line: &str, width: usize) -> String {
    let mut used = 0;
    line.chars()
        .take_while(|c| {
            used += char_width(*c);
            used <= width
        })
        .collect()
}

/// The overlay's rows for a pane of `cols` x `rows`; the first is the title.
/// A QR code cut by a small pane cannot be scanned, so it says to enlarge it.
#[must_use]
pub fn render(pair: &Pair, cols: usize, rows: usize) -> Vec<String> {
    let mut lines = vec!["pair a device (Esc closes)".to_owned()];
    match &pair.stage {
        Stage::Ask(typed) => {
            lines.push("principal to admit, ts:LOGIN or ts-node:NAME:".into());
            lines.push(format!("> {typed}"));
        }
        Stage::Consent(principal) => {
            let shown = consent_rows(principal, cols);
            if shown.len() + 1 > rows {
                lines.push(format!(
                    "the pane is too small to show what this admits: needs {} rows",
                    shown.len() + 1
                ));
            } else {
                lines.extend(shown);
            }
        }
        Stage::Failed(why) => lines.push(why.clone()),
        Stage::Shown(shown) => {
            // The QR code is every line but the link and the expiry.
            let code = shown.len().saturating_sub(2);
            let wide = shown[..code]
                .iter()
                .map(|l| l.chars().map(char_width).sum::<usize>())
                .max()
                .unwrap_or(0);
            if wide > cols || shown.len() + 1 > rows {
                lines.push(format!(
                    "the pane is too small for the code: needs {wide} x {} cells",
                    shown.len() + 1
                ));
            } else {
                lines.extend(shown.iter().cloned());
            }
        }
    }
    lines.iter().map(|l| clip(l, cols)).take(rows).collect()
}

#[cfg(test)]
mod tests;
