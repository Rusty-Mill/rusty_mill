//! Reduced transparency and increased contrast (Wheelhouse D1132, D1164): the
//! two accessibility settings that make glass chrome draw opaque.
//!
//! `[window] reduce_transparency` and `high_contrast` decide: `on` or `off`
//! force them, and absent ("system") follows the OS where it can be read,
//! once per process. No OS signal (a missing tool, an error, odd output, an OS
//! with no probe) means off. Windows has no probe yet (a registry value or a
//! `windows-sys` feature is the owner's call, D1164): set the keys by hand.

use std::sync::OnceLock;

use rusty_render::Flags;

use super::motion;
use crate::config::{Config, Pref};

/// Whether a setting is on, given the configured override and a probe of the
/// OS setting (only called for "system").
fn resolve(pref: Option<Pref>, os: impl FnOnce() -> bool) -> bool {
    match pref {
        Some(Pref::On) => true,
        Some(Pref::Off) => false,
        None => os(),
    }
}

/// The accessibility flags `config` and the OS ask for, read for a painter of
/// glass chrome.
pub fn flags(config: &Config) -> Flags {
    Flags {
        reduce_motion: motion::resolve(config.reduce_motion, motion::os_reduces_motion),
        reduce_transparency: resolve(config.reduce_transparency, os_reduces_transparency),
        high_contrast: resolve(config.high_contrast, os_high_contrast),
    }
}

fn os_reduces_transparency() -> bool {
    static OS: OnceLock<bool> = OnceLock::new();
    *OS.get_or_init(probe_transparency)
}

fn os_high_contrast() -> bool {
    static OS: OnceLock<bool> = OnceLock::new();
    *OS.get_or_init(probe_contrast)
}

#[cfg(target_os = "macos")]
fn probe_transparency() -> bool {
    universalaccess("reduceTransparency")
}

#[cfg(target_os = "macos")]
fn probe_contrast() -> bool {
    universalaccess("increaseContrast")
}

#[cfg(target_os = "macos")]
fn universalaccess(key: &str) -> bool {
    motion::command_output("defaults", &["read", "com.apple.universalaccess", key])
        .and_then(|out| motion::parse_defaults(&out))
        .unwrap_or(false)
}

/// GNOME has no reduced-transparency setting.
#[cfg(not(target_os = "macos"))]
fn probe_transparency() -> bool {
    false
}

#[cfg(all(unix, not(target_os = "macos")))]
fn probe_contrast() -> bool {
    motion::command_output(
        "gsettings",
        &["get", "org.gnome.desktop.a11y.interface", "high-contrast"],
    )
    .and_then(|out| parse_gsettings_flag(&out))
    .unwrap_or(false)
}

#[cfg(not(any(unix, target_os = "macos")))]
fn probe_contrast() -> bool {
    false
}

/// `gsettings get ... high-contrast` prints `true` or `false`.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn parse_gsettings_flag(out: &str) -> Option<bool> {
    match out.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_wins_and_system_asks_the_os() {
        let never = || panic!("an override must not probe the OS");
        assert!(resolve(Some(Pref::On), never));
        assert!(!resolve(Some(Pref::Off), never));
        assert!(resolve(None, || true));
        assert!(!resolve(None, || false));
    }

    #[test]
    fn gsettings_high_contrast_reads_true_and_false_only() {
        assert_eq!(parse_gsettings_flag("true\n"), Some(true));
        assert_eq!(parse_gsettings_flag("false\n"), Some(false));
        assert_eq!(parse_gsettings_flag(""), None);
        assert_eq!(parse_gsettings_flag("No such schema"), None);
    }

    #[test]
    fn forced_settings_become_flags_without_probing() {
        let config = Config {
            reduce_motion: Some(crate::config::ReduceMotion::Off),
            reduce_transparency: Some(Pref::On),
            high_contrast: Some(Pref::On),
            ..Config::default()
        };
        let f = flags(&config);
        assert!(f.reduce_transparency && f.high_contrast && !f.reduce_motion);
        assert!(f.opaque());
    }
}
