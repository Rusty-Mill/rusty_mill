//! What a client needs to make a pairing token with `rusty-mux-ctl pair` on
//! this host (C57, docs/projects/mux/PAIRING.md): where the server's pairing
//! file is, the address a device reaches it at, the principal check and the
//! consent text. Shared by the TUI and GUI overlays so both ask the same
//! thing and run the same command. No wire message: ctl edits the file.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Longest principal typed (`ts-node:` plus a node name, or a login).
pub const MAX_PRINCIPAL: usize = 128;

/// Where and how ctl makes tokens, from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub(crate) ctl: String,
    pub(crate) file: String,
    pub(crate) address: String,
    pub(crate) fingerprint: Option<String>,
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

impl Settings {
    /// Settings from explicit parts, for a caller that does not read the
    /// environment (tests, a config).
    #[must_use]
    pub fn new(ctl: String, file: String, address: String, fingerprint: Option<String>) -> Self {
        Self {
            ctl,
            file,
            address,
            fingerprint,
        }
    }
}

/// Whether `text` is a principal to admit: `ts:LOGIN` or `ts-node:NAME`; ctl checks the rest.
pub fn principal_ok(text: &str) -> bool {
    let rest = text
        .strip_prefix("ts-node:")
        .or_else(|| text.strip_prefix("ts:"));
    rest.is_some_and(|r| !r.is_empty()) && !text.contains(char::is_whitespace)
}

/// What admitting `principal` grants, as `rusty-mux-ctl pair` says it.
pub fn consent(principal: &str) -> String {
    let scope = if principal.starts_with("ts-node:") {
        "this node only"
    } else {
        "all devices of this login"
    };
    format!(
        "admits {principal} ({scope}), with account-level power: its blocks run as the server's account"
    )
}

#[cfg(test)]
mod tests;
