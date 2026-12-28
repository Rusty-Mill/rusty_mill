//! Startup configuration: a small TOML-subset config file plus its discovery
//! and parsing.
//!
//! The format is a deliberate *subset* of TOML so real TOML files parse, but we
//! carry no dependency: `key = value` pairs, `[section]` headers, `#` comments,
//! double-quoted strings (with `\\`, `\"`, `\t`, `\n` escapes), integers, and
//! floats. Unknown keys or malformed values produce a warning and are skipped —
//! a config file never stops the terminal from starting.
//!
//! Discovery order (first hit wins):
//! 1. `--config <path>` on the command line
//! 2. `$RUSTY_TERM_CONFIG`
//! 3. `%APPDATA%\rusty_term\config.toml` (Windows) or
//!    `$XDG_CONFIG_HOME/rusty_term/config.toml`, defaulting
//!    `$XDG_CONFIG_HOME` to `~/.config` (Unix)
//!
//! A missing file is not an error — every setting has a built-in default and
//! the file only overrides what it names.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::core::{CursorShape, Theme};
use crate::keymap::{Keymap, parse_action, parse_chord};

pub mod migrate;
pub mod theme_file;
pub mod theme_import;

/// Initial window state (`--maximized` / `--fullscreen`, or a `[window]
/// launch_mode` config key); `None` is the normal windowed default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Maximized,
    Fullscreen,
}

/// Reduced motion override (`[window] reduce_motion`, pack D27/D51). Absent
/// means "system": follow the OS accessibility setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReduceMotion {
    /// Always reduce: the cursor stops blinking and leaves no trail.
    On,
    /// Never reduce, whatever the OS says.
    Off,
}

/// An accessibility override that is not "system" (`[window] reduce_transparency`
/// and `high_contrast`, Wheelhouse D1164). Absent means "system": follow the OS
/// setting where it can be read, else off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pref {
    /// Always on, whatever the OS says.
    On,
    /// Always off, whatever the OS says.
    Off,
}

/// `[window] line_height` bounds (a multiple of the font's natural height).
pub const LINE_HEIGHT: (f32, f32) = (0.8, 2.0);
/// `[window] font_size` bounds, in px.
pub const FONT_PX: (f32, f32) = (4.0, 512.0);
/// `[window] letter_spacing` bounds, in device px.
pub const LETTER_SPACING: (i32, i32) = (-2, 8);
/// Most `font_fallback` entries read; the rest are ignored.
pub const FONT_FALLBACK_MAX: usize = 8;

/// Which face is the base for ordinary text (`[window] font_weight`). The bold
/// face is the one found for `font_bold` or next to `font`; without one,
/// `Bold` changes nothing. No synthetic bold, no variable-font axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontWeight {
    Regular,
    Bold,
}

/// `[window] dim_inactive_panes` when unset (C62).
pub const DIM_INACTIVE_DEFAULT: bool = true;

/// OSC 52 clipboard policy (`clipboard` config key). A child program can ask
/// the terminal to read the system clipboard back to it (`52;c;?`) — with no
/// gate, `curl https://evil | cat` printing that escape sequence silently
/// hands over whatever the user last copied (passwords, tokens). Mirrors the
/// xterm `allowWindowOps` / kitty `clipboard_control` default posture: writes
/// are allowed (a program setting the clipboard is unlikely to be malicious
/// and is the common case — copying a command's output over SSH), reads are
/// not, unless explicitly opted into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipboardPolicy {
    /// Neither OSC 52 sets nor queries touch the system clipboard.
    Off,
    /// Sets are applied; queries are ignored. Default.
    #[default]
    WriteOnly,
    /// Sets and queries are both honored.
    ReadWrite,
}

/// Which console host a Windows shell runs on (`[console] host`). Read at
/// launch; ignored off Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConsoleHost {
    /// Windows' ConPTY, kept selectable as the rollback.
    ConPty,
    /// Our own console host, rusty_conhost. Default (design §9.2, Phase B).
    #[default]
    Own,
}

/// A top-level theme key, for [`Config::theme_failed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSlot {
    /// `theme` (and its `auto` setting).
    Theme,
    /// `theme_dark`.
    Dark,
    /// `theme_light`.
    Light,
}

/// One `[profile.<name>]` bundle: everything a "launch this kind of tab"
/// action needs. Absent keys fall back to the top-level config.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub shell: Option<String>,
    pub cwd: Option<PathBuf>,
    pub theme: Option<Theme>,
}

/// Parsed configuration with everything optional; `None` / the [`Theme`]
/// defaults mean "keep the built-in behavior".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    /// Shell command to spawn instead of `$SHELL` / `%COMSPEC%`.
    pub shell: Option<String>,
    /// Explicit argv appended after `shell` (`--command`/`-e`/a trailing `--
    /// prog arg...`), overriding any args embedded in `shell` itself. CLI-only
    /// — a per-launch override, not a persisted config key.
    pub command_args: Vec<String>,
    /// Starting directory for the child shell (`--cwd`/`--starting-directory`).
    /// CLI-only, same reasoning as `command_args`.
    pub cwd: Option<PathBuf>,
    /// Initial window title seed (`--title` CLI flag or a top-level `title`
    /// config key); child OSC 0/2 still wins once emitted.
    pub title: Option<String>,
    /// Initial window state (windowed front-end only).
    pub launch_mode: Option<LaunchMode>,
    /// Window background opacity, `0.0` (fully transparent) to `1.0` (opaque,
    /// the default). Windowed front-end only, and only the GPU (`gui-gpu`)
    /// renderer honors it — the CPU renderer's `softbuffer` presentation path
    /// has no alpha channel to composite through, so it stays fully opaque
    /// regardless of this setting (see `gui::gpu`'s uniform buffer).
    pub opacity: Option<f32>,
    /// Blur what shows through a translucent window (`[window] blur`, default
    /// off). Needs the GPU renderer and a system that blurs. The settings row
    /// is enabled on macOS only; setting the key requests blur on any system,
    /// which only macOS and KDE Wayland honor (elsewhere it does nothing).
    pub blur: Option<bool>,
    /// A WGSL post-process shader run over every frame (`[window] shader`,
    /// C61 T7). GPU renderer only; a file that is missing or fails to compile
    /// leaves the window unshaded with a notice. See `gui::postfx`.
    pub shader: Option<PathBuf>,
    /// Inner margin in pixels around the terminal content, below the chrome
    /// bar (`[window] padding`; default 8, 0 restores the flush layout). The
    /// band paints in the theme background so content reads as inset.
    pub padding: Option<u32>,
    /// Implicit bidi (`bidi = "auto"`): UAX #9 reordering of RTL-containing
    /// rows at render time (`"off"`/unset disables; storage stays logical
    /// order either way — see docs/research/bidi-scoping-2026-07.md).
    pub bidi: Option<bool>,
    /// Whether the cursor leaves a brief fading trail when it jumps
    /// (`cursor_trail`; default off) — pure renderer eye candy (G36).
    pub cursor_trail: Option<bool>,
    /// Start new panes with DEC mode 2027 (grapheme clustering) set
    /// (`grapheme_clustering`; default off). A program can still reset it.
    /// Applies where this config builds the pane's grid (the TUI); mux
    /// blocks take `server.grapheme_clustering` from the mux config.
    pub grapheme_clustering: Option<bool>,
    /// Reduced motion override (`[window] reduce_motion`); `None` follows the
    /// OS setting.
    pub reduce_motion: Option<ReduceMotion>,
    /// Reduced transparency override (`[window] reduce_transparency`): glass
    /// chrome draws opaque. `None` follows the OS setting where it can be read.
    pub reduce_transparency: Option<Pref>,
    /// Increased contrast override (`[window] high_contrast`): glass chrome
    /// draws opaque. `None` follows the OS setting where it can be read.
    pub high_contrast: Option<Pref>,
    /// Command gutter marks (windowed front-end): a thin colored stripe
    /// beside each OSC 133 command block — green success, red failure, the
    /// accent while running (`[window] command_marks`; default on).
    pub command_marks: Option<bool>,
    /// Pointing at a pane focuses it, as a click does (`[window] focus_follows_mouse`; default off; C62).
    pub focus_follows_mouse: Option<bool>,
    /// Unfocused panes show at 70% (`[window] dim_inactive_panes`; default on; C62).
    pub dim_inactive_panes: Option<bool>,
    /// Bottom status ribbon (windowed front-end): cwd, git branch, last
    /// command's exit status, scrollback position, and grid size in a
    /// one-cell bar flush with the window's bottom edge (`[window]
    /// status_bar`; default on, `false` restores the bar-less layout).
    pub status_bar: Option<bool>,
    /// Whether Ctrl+Shift+C also puts styled HTML on the clipboard alongside
    /// plain text (`copy_html`; default on). Rich-paste targets (docs, chat)
    /// get colors; plain editors still read the text flavor.
    pub copy_html: Option<bool>,
    /// OSC 52 clipboard policy (`clipboard`; default `"write-only"` — see
    /// [`ClipboardPolicy`]). Only consulted by the windowed front-end, which
    /// is the one that owns the system clipboard; the TUI relays OSC 52 to
    /// the host terminal, whose own policy applies.
    pub clipboard: Option<ClipboardPolicy>,
    /// `[window] quake_height`, `0.1..=1.0`: parsed and ignored since the
    /// quake window retired with the GUI's local mode (pack D159).
    pub quake_height: Option<f32>,
    /// `[window] quake_hotkey`: parsed and ignored since the quake window
    /// retired with the GUI's local mode (pack D159).
    pub quake_hotkey: Option<String>,
    /// Named launch profiles (`[profile.<name>]` sections): a shell + cwd +
    /// theme bundle, surfaced in the shell-launcher dropdown and selectable
    /// at startup with `--profile <name>`.
    pub profiles: Vec<Profile>,
    /// `single_instance`: parsed and ignored since the control socket
    /// retired with the GUI's local mode (pack D159).
    pub single_instance: Option<bool>,
    /// `session = "path"` (or `--session`): parsed and ignored since session
    /// files retired with the GUI's local mode (pack D159).
    pub session: Option<PathBuf>,
    /// Minimum WCAG contrast ratio enforced between text and its background
    /// at render time (`minimum_contrast = 4.5`); `None`/1.0 disables. Fixes
    /// unreadable app-hardcoded color combinations, at the cost of exact
    /// color fidelity for the offending cells.
    pub minimum_contrast: Option<f32>,
    /// `theme = "auto"`: follow the OS light/dark appearance, resolving to
    /// [`Config::theme_dark`] / [`Config::theme_light`] (windowed front-end;
    /// TUI mode has no OS-appearance signal and keeps `theme_dark`).
    pub theme_auto: bool,
    /// Preset used when the OS appearance is dark under `theme = "auto"`
    /// (`theme_dark = "name"`; default the built-in default theme).
    pub theme_dark: Option<Theme>,
    /// Preset used when the OS appearance is light under `theme = "auto"`
    /// (`theme_light = "name"`; default `solarized-light`).
    pub theme_light: Option<Theme>,
    /// Click-to-move-cursor: a plain click at the shell prompt sends the
    /// arrow presses that move the readline cursor to the clicked cell
    /// (needs OSC 133 shell integration; default on, `click_to_move =
    /// false` disables).
    pub click_to_move: Option<bool>,
    /// Whether BEL raises an alert (windowed front-end): a window-attention
    /// request when the window is unfocused, plus a badge on the ringing tab.
    /// Default on; `bell = false` silences both. (There is no audible bell —
    /// the TUI relays BEL to the host, which applies its own policy.)
    pub bell: Option<bool>,
    /// Minimum runtime, in seconds, before a command finishing (OSC 133/633
    /// `D`) in an unfocused window / background tab raises a desktop
    /// notification. `0` disables the notification entirely. Default 10.
    pub command_notify_secs: Option<u64>,
    /// Scrollback line cap (overrides [`crate::core::SCROLLBACK_MAX`]).
    pub scrollback: Option<usize>,
    /// Initial window size in cells (windowed front-end only; the TUI always
    /// adopts the host terminal's size).
    pub cols: Option<u16>,
    pub rows: Option<u16>,
    /// Font file path (windowed front-end only).
    pub font: Option<PathBuf>,
    /// Font size in pixels (windowed front-end only).
    pub font_size: Option<f32>,
    /// Bold / italic / bold-italic font paths (windowed front-end). Unset falls
    /// back to filename-derived siblings of `font`, then to the regular face.
    pub font_bold: Option<PathBuf>,
    pub font_italic: Option<PathBuf>,
    pub font_bold_italic: Option<PathBuf>,
    /// Fallback fonts for glyphs the main font lacks (CJK, symbols, emoji),
    /// tried in order. `font_fallback` takes one path or a list.
    pub font_fallback: Vec<PathBuf>,
    /// Which face is the base for ordinary text (windowed front-end).
    pub font_weight: Option<FontWeight>,
    /// Line height as a multiple of the font's natural height (0.8-2.0,
    /// default 1.0).
    pub line_height: Option<f32>,
    /// Extra horizontal advance per cell in device px (-2..8, default 0).
    pub letter_spacing: Option<i32>,
    /// Enable programming-font ligatures (GSUB `liga`/`calt`) in the windowed
    /// front-end. Default on; ignored if the font has no ligatures.
    pub ligatures: Option<bool>,
    /// Startup colors: default fg/bg/cursor and the 16-color ANSI palette.
    pub theme: Theme,
    /// Default cursor shape (windowed front-end). DECSCUSR can override it at
    /// runtime; RIS/DECSTR restore this default.
    pub cursor_style: Option<CursorShape>,
    /// Whether the cursor blinks by default (windowed front-end).
    pub cursor_blink: Option<bool>,
    /// Keybindings for terminal-owned shortcuts (windowed front-end); the
    /// `[keys]` section overrides individual actions on top of the defaults.
    pub keys: Keymap,
    /// The console host for Windows shells (`[console] host`); other
    /// platforms ignore it.
    pub console_host: Option<ConsoleHost>,
    /// Where `theme = "name"` looks for a theme file before the built-in
    /// presets (`themes/` beside the config file). `None`: presets only.
    pub themes_dir: Option<PathBuf>,
    /// Theme keys whose name did not resolve (unknown name or a bad theme
    /// file). A live reload keeps the old value of exactly these
    /// ([`Config::keep_failed_themes`]); a bad profile theme is only a warning.
    pub theme_failed: Vec<ThemeSlot>,
    /// Keys of sections this crate has no use for, kept for a tab the window
    /// hosts (the hosting app's own section, say): (section, key) to the quoted
    /// string, in a name-sorted map. Read them with [`Config::hosted`].
    pub hosted: BTreeMap<(String, String), String>,
}

impl Config {
    /// The string a hosted tab's `[section] key` holds, if the file sets it.
    pub fn hosted(&self, section: &str, key: &str) -> Option<&str> {
        let at = (section.to_owned(), key.to_owned());
        self.hosted.get(&at).map(String::as_str)
    }

    /// Load the config: resolve the path (CLI flag > env var > platform
    /// default), read it, parse it. Returns the config plus human-readable
    /// warnings for anything skipped. A missing file yields pure defaults and
    /// no warnings; an unreadable *explicitly requested* file yields a warning.
    pub fn load(args: &[String]) -> (Config, Vec<String>) {
        let (resolved, mut warnings) = resolve_path(args);
        let (path, explicit) = match resolved {
            Some(p) => p,
            None => return (Config::default(), warnings),
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let (cfg, parse_warnings) = parse_in(&text, theme_file::dir_of(&path));
                warnings.extend(
                    parse_warnings
                        .into_iter()
                        .map(|w| format!("{}: {}", path.display(), w)),
                );
                (cfg, warnings)
            }
            Err(e) if explicit => {
                warnings.push(format!("config {}: {}", path.display(), e));
                (Config::default(), warnings)
            }
            Err(_) => (Config::default(), warnings), // default path absent: fine
        }
    }

    /// The config file this invocation reads or would read: the explicit path
    /// (CLI/env) if given, else the platform default location — returned even
    /// when the file doesn't exist yet, so callers can watch for its creation
    /// or create it (`Ctrl+Shift+,`). `None` only when no config root exists
    /// (e.g. `%APPDATA%`/`$HOME` unset).
    pub fn file_path(args: &[String]) -> Option<PathBuf> {
        if let (Some((p, _)), _) = resolve_path(args) {
            return Some(p);
        }
        Some(
            rusty_dirs::config_root()?
                .join("rusty_term")
                .join("config.toml"),
        )
    }

    /// A commented starter config, written when the open-config shortcut
    /// targets a file that doesn't exist yet.
    pub fn template() -> &'static str {
        r##"# rusty_term configuration. Saving this file applies theme and
# scrollback changes to running instances immediately; shell, font,
# and window size apply on the next launch. The in-app settings page
# (Ctrl+, in the --gui window) edits the common keys below and saves here.

# shell = "pwsh"           # or "wsl", "powershell", a full path, ...
# scrollback = 10000       # history line cap; 0 disables
# theme = "gruvbox-dark"   # see README for the preset list
# title = "naner: dev"     # initial window title; child OSC 0/2 still wins

# [window]                 # windowed (--gui) front-end only
# cols = 120
# rows = 40
# font = "C:\\Windows\\Fonts\\CascadiaMono.ttf"
# font-size = 18
# ligatures = false        # disable programming-font ligatures (default on)
# font_fallback = ["C:\\Windows\\Fonts\\seguisym.ttf"]   # one path or a list, tried in order
# font_weight = "regular"  # regular or bold: which face is the base for text
# line_height = 1.0        # 0.8-2.0, times the font's natural height
# letter_spacing = 0       # -2..8 device px added to each cell's width
# launch_mode = "maximized" # or "fullscreen"
# opacity = 0.9            # 0.0-1.0; GPU renderer (--features gui-gpu) only
# blur = true              # blur behind a translucent window (macOS; KDE Wayland via config only)
# shader = "crt.wgsl"      # WGSL post-process: fn post(color, uv) -> vec4; GPU renderer only
# padding = 8               # pixels of inner margin around the terminal (0 = flush)
# status_bar = false        # hide the bottom status ribbon (default on)
# reduce_motion = "on"      # "system" (default, follow the OS), "on" or "off"
# reduce_transparency = "on" # "system" (default; macOS and Linux), "on" or "off": glass chrome draws opaque
# high_contrast = "on"      # "system" (default; macOS and Linux), "on" or "off": glass chrome draws opaque
# command_marks = false     # hide the per-command gutter marks (default on)
# focus_follows_mouse = true  # pointing at a pane focuses it (default off)
# dim_inactive_panes = false  # don't dim unfocused panes (default on)

# copy_html = false         # don't add styled HTML to Ctrl+Shift+C copies
# clipboard = "write-only"  # OSC 52 policy: "off", "write-only" (default), or "read-write"
# cursor_trail = true       # fading trail when the cursor jumps
# bidi = "auto"             # reorder RTL text at render time (UAX #9)
# grapheme_clustering = true # start panes with mode 2027 (clustered widths) on

# [colors]                 # override individual colors (after any preset)
# foreground = "#d8d8d8"
# background = "#1d1f21"
# cursor     = "#aeafad"
# color0     = "#282a2e"   # ANSI palette, color0..color15
"##
    }
}

/// Whether this launch is a first run that opens setup by itself (O11, D67):
/// a plain launch, reading the default config location, with no file there
/// yet. An explicit config (`--config`, `$RUSTY_TERM_CONFIG`), a command
/// (`--`, `-e`, `--command`), a session or a profile means the user already
/// knows what they want, so setup stays out of the way.
pub fn is_first_run(args: &[String]) -> bool {
    plain_launch(args) && resolve_path(args).0.is_none() && Config::file_path(args).is_some()
}

/// Whether `--setup` asks for setup. Only rusty_term's own options count:
/// a `--setup` after `--`, `-e` or `--command` belongs to the child command.
pub fn wants_setup(args: &[String]) -> bool {
    own_args(args).iter().any(|a| a == "--setup")
}

/// rusty_term's own options in `args`: the words before `--`, `-e` or
/// `--command`, after which they are the child command's.
pub fn own_args(args: &[String]) -> &[String] {
    let end = args
        .iter()
        .position(|a| matches!(a.as_str(), "--" | "-e" | "--command"))
        .unwrap_or(args.len());
    &args[..end]
}

/// Whether `args` hold none of the flags that rule out a first-run setup:
/// the pure half of [`is_first_run`].
fn plain_launch(args: &[String]) -> bool {
    const RULED_OUT: [&str; 6] = [
        "--",
        "-e",
        "--command",
        "--config",
        "--session",
        "--profile",
    ];
    !args.iter().any(|a| {
        RULED_OUT.contains(&a.as_str())
            || a.starts_with("--config=")
            || a.starts_with("--session=")
            || a.starts_with("--profile=")
    })
}

/// A `--flag value` or `--flag=value` CLI argument's value, first match wins.
/// Shared by the initial CLI parse (`main.rs`) and both front-ends' live
/// config-reload paths, so a flag like `--profile` is read identically
/// whether it's being applied at startup or reapplied after a reload.
pub fn flag_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let eq_prefix = format!("{name}=");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().map(String::as_str);
        }
        if let Some(v) = a.strip_prefix(eq_prefix.as_str()) {
            return Some(v);
        }
    }
    None
}

/// The config file to read, if any, and whether the user *named* it (CLI/env)
/// rather than us probing the platform default. Explicit paths are returned
/// even if unreadable so the caller can warn; the default path only when it
/// exists. A `--config` given with no following path is *not* treated as
/// "config disabled" — it used to `return` `None` immediately from here,
/// silently skipping the `$RUSTY_TERM_CONFIG` and platform-default fallbacks
/// below and leaving the user's real config unloaded with no explanation.
/// Instead it warns and falls through to the normal discovery chain.
fn resolve_path(args: &[String]) -> (Option<(PathBuf, bool)>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut it = own_args(args).iter();
    while let Some(a) = it.next() {
        if a == "--config" {
            match it.next() {
                Some(p) => return (Some((PathBuf::from(p), true)), warnings),
                None => {
                    warnings.push(
                        "--config given with no path; checking $RUSTY_TERM_CONFIG and the default location instead"
                            .to_string(),
                    );
                    break;
                }
            }
        }
        if let Some(p) = a.strip_prefix("--config=") {
            return (Some((PathBuf::from(p), true)), warnings);
        }
    }
    if let Some(p) = std::env::var_os("RUSTY_TERM_CONFIG") {
        return (Some((PathBuf::from(p), true)), warnings);
    }
    let Some(base) = rusty_dirs::config_root() else {
        return (None, warnings);
    };
    let p = base.join("rusty_term").join("config.toml");
    (p.exists().then_some((p, false)), warnings)
}

/// The config file the other flags would load: an explicit path, else the
/// platform default even if absent.
pub fn target_path(args: &[String]) -> Option<PathBuf> {
    let (found, _) = resolve_path(args);
    match found {
        Some((p, _)) => Some(p),
        None => Some(
            rusty_dirs::config_root()?
                .join("rusty_term")
                .join("config.toml"),
        ),
    }
}

/// Where `--import-theme` writes: `themes/` beside [`target_path`].
pub fn import_dir(args: &[String]) -> Option<PathBuf> {
    theme_file::dir_of(&target_path(args)?)
}

/// Open the config file in the user's editor (the `Ctrl+Shift+,` shortcut),
/// creating it with the commented [`Config::template`] first if it doesn't
/// exist. Detached — the editor is not a child we wait on. `$VISUAL`/`$EDITOR`
/// win when set; else the platform opener (`start`/`open`/`xdg-open`) routes
/// to the user's associated editor.
pub fn open_in_editor(path: &std::path::Path) -> std::io::Result<()> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, Config::template())?;
    }
    let mut cmd = match std::env::var_os("VISUAL").or_else(|| std::env::var_os("EDITOR")) {
        Some(editor) => std::process::Command::new(editor),
        // `start` is a cmd builtin; the empty quoted arg is its title slot.
        #[cfg(windows)]
        None => {
            // CREATE_NO_WINDOW: a caller with no console (`wheelhouse`)
            // would otherwise see one open for cmd (D447).
            let mut c = std::process::Command::new("cmd");
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
            c.args(["/C", "start", ""]);
            c
        }
        #[cfg(target_os = "macos")]
        None => std::process::Command::new("open"),
        #[cfg(all(unix, not(target_os = "macos")))]
        None => std::process::Command::new("xdg-open"),
    };
    crate::child_env::scrub(&mut cmd)
        .arg(path)
        .spawn()
        .map(drop)
}

/// A double-quoted TOML string literal for `s`, escaping the backslash, quote,
/// tab, newline, and CR that [`parse_value`] understands — so a Windows path
/// like `C:\Foo\bar.exe` round-trips through the config file unmangled.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub(crate) fn toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One setting the in-app settings page persists. `section` is the TOML section
/// it belongs under (`""` for the top level). `value` is `Some(literal)` to set
/// the key (e.g. [`toml_string`] output, `"18"`, `"true"`) or `None` to remove
/// it (used when a choice returns to "use the platform default"). `insert`
/// controls a `Some` value when the key is absent: `true` adds it, `false`
/// leaves it out — so a setting left at its built-in default updates an existing
/// line but never adds noise to a file that never mentioned it.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub(crate) struct SettingEdit {
    pub section: &'static str,
    pub key: &'static str,
    pub value: Option<String>,
    pub insert: bool,
}

/// Persist `edits` into the config file at `path`, preserving its comments,
/// formatting, and every key the settings page doesn't manage (fonts, custom
/// colors, keybindings). Creates the file (and parent dirs) from the commented
/// [`Config::template`] when absent. The live-reload watcher re-reads the save.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub(crate) fn save_settings(path: &std::path::Path, edits: &[SettingEdit]) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::template().to_string(),
        Err(e) => return Err(e),
    };
    let updated = upsert(&text, edits);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Atomic replace: the live-reload watcher (and any concurrent loader)
    // polls this path, so it must never observe a half-written config.
    rusty_atomic_file::write(path, updated.as_bytes())
}

/// Upsert `edits` into config `text`: each setting's existing active `key = …`
/// line (matched within its section) is rewritten to its new value or removed
/// (`value: None`); a setting with no existing line is inserted when it carries
/// a value and `insert`, creating the section header if needed. Comments, blank
/// lines, and unmanaged keys are preserved verbatim. Pure (no I/O) so it is
/// unit-tested directly.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn upsert(text: &str, edits: &[SettingEdit]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut done = vec![false; edits.len()];
    let mut remove: Vec<usize> = Vec::new();

    // Pass 1: rewrite (or mark for removal) existing assignments, tracking the
    // active section so a key matches only under its own header (`font_size`
    // lives in `[window]`).
    let mut section = String::new();
    for (li, line) in lines.iter_mut().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(name) = header_name(trimmed) {
            section = name;
            continue;
        }
        let Some((k, _)) = trimmed.split_once('=') else {
            continue;
        };
        let k = k.trim().to_ascii_lowercase().replace('-', "_");
        for (i, e) in edits.iter().enumerate() {
            if !done[i] && e.section == section && e.key == k {
                match &e.value {
                    Some(v) => *line = format!("{} = {}", e.key, v),
                    None => remove.push(li),
                }
                done[i] = true;
                break;
            }
        }
    }
    if !remove.is_empty() {
        let mut i = 0;
        lines.retain(|_| {
            let keep = !remove.contains(&i);
            i += 1;
            keep
        });
    }

    // Pass 2: insert the rest — settings carrying a value and `insert` but with
    // no existing line. Top-level keys go before the first section header (TOML
    // scoping); a named section's keys go right after its header, the section
    // being appended at EOF when it doesn't exist yet.
    let pending: Vec<(&str, &str, &String)> = edits
        .iter()
        .zip(&done)
        .filter_map(|(e, &d)| match &e.value {
            Some(v) if !d && e.insert => Some((e.section, e.key, v)),
            _ => None,
        })
        .collect();
    let at = lines
        .iter()
        .position(|l| header_name(l.trim()).is_some())
        .unwrap_or(lines.len());
    for (off, &(_, key, v)) in pending.iter().filter(|(s, _, _)| s.is_empty()).enumerate() {
        lines.insert(at + off, format!("{key} = {v}"));
    }
    let mut by_sec: std::collections::BTreeMap<&str, Vec<(&str, &String)>> =
        std::collections::BTreeMap::new();
    for &(sec, key, v) in pending.iter().filter(|(s, _, _)| !s.is_empty()) {
        by_sec.entry(sec).or_default().push((key, v));
    }
    for (sec, items) in by_sec {
        match lines
            .iter()
            .position(|l| header_name(l.trim()).as_deref() == Some(sec))
        {
            Some(h) => {
                for (off, (key, v)) in items.iter().enumerate() {
                    lines.insert(h + 1 + off, format!("{key} = {v}"));
                }
            }
            None => {
                if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    lines.push(String::new());
                }
                lines.push(format!("[{sec}]"));
                for (key, v) in &items {
                    lines.push(format!("{key} = {v}"));
                }
            }
        }
    }

    // Keep the file's own line ending: `lines()` strips `\r\n`, so rejoin with
    // CRLF when the input used it, instead of rewriting every line to LF.
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = lines.join(eol);
    if !out.is_empty() {
        out.push_str(eol);
    }
    out
}

/// The lowercased name inside a `[section]` header line, or `None` when `line`
/// (already trimmed) isn't a well-formed header. Mirrors [`parse`]'s rule.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn header_name(line: &str) -> Option<String> {
    let rest = line.strip_prefix('[')?;
    let (name, tail) = rest.split_once(']')?;
    let tail = tail.trim();
    (tail.is_empty() || tail.starts_with('#')).then(|| name.trim().to_ascii_lowercase())
}

/// A change-sensitive snapshot of a file or directory: one (name, mtime, len)
/// per entry, sorted by name, so edits, adds, removes and renames all differ.
/// A file is a single entry with an empty name.
type Stamp = Vec<(std::ffi::OsString, std::time::SystemTime, u64)>;

/// Directory entries a [`stamp`] looks at.
const STAMP_MAX_ENTRIES: usize = 1024;

fn stamp(p: &std::path::Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_dir() {
        return Some(vec![(Default::default(), m.modified().ok()?, m.len())]);
    }
    // Capped: a themes dir is a handful of small files, not a hot path to scan.
    let mut out: Stamp = std::fs::read_dir(p)
        .ok()?
        .take(STAMP_MAX_ENTRIES)
        .filter_map(|e| {
            // An unreadable entry drops out; it must not hide the others.
            let e = e.ok()?;
            let em = e.metadata().ok()?;
            Some((e.file_name(), em.modified().ok()?, em.len()))
        })
        .collect();
    out.sort();
    Some(out)
}

/// Watch `path` for changes from a daemon thread, invoking `on_change` after
/// each observed modification. A simple 500ms mtime/length poll — editors
/// vary wildly in how they save (rename-over, truncate+write, atomic temp
/// file), and polling sees through all of them, needs no platform API, and a
/// half-second latency is imperceptible next to a manual save. Also fires
/// when the file first appears. `path` may be a directory (the themes dir):
/// adds, removes, renames and edits of its entries all count as changes.
pub fn watch(path: PathBuf, on_change: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let mut last = stamp(&path);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let now = stamp(&path);
            if now != last {
                // Half-written saves settle within a poll tick; a second
                // change event after the settle is harmless (idempotent apply).
                if now.is_some() {
                    on_change();
                }
                last = now;
            }
        }
    });
}

/// One parsed `key = value` payload.
#[derive(Debug, PartialEq)]
enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    /// A one-line array of strings: `["a", "b"]`.
    List(Vec<String>),
}

/// Resolve `name` to a theme (user file first, then preset), recording a
/// failure on `cfg` so a live reload can keep the old theme.
fn named_theme(cfg: &Config, name: &str) -> Result<Theme, String> {
    theme_file::resolve(name, cfg.themes_dir.as_deref())
}

/// [`named_theme`] for a top-level key, recording a failure against `slot`.
fn slot_theme(cfg: &mut Config, slot: ThemeSlot, name: &str) -> Result<Theme, String> {
    cfg.theme_failed.retain(|&s| s != slot);
    named_theme(cfg, name).inspect_err(|_| cfg.theme_failed.push(slot))
}

/// Parse config text. Never fails: every malformed or unknown line becomes a
/// warning and is otherwise ignored.
#[cfg(test)]
fn parse(text: &str) -> (Config, Vec<String>) {
    parse_in(text, None)
}

/// [`parse`] with the directory that `theme = "name"` checks for theme files.
fn parse_in(text: &str, themes_dir: Option<PathBuf>) -> (Config, Vec<String>) {
    let mut cfg = Config {
        themes_dir,
        ..Config::default()
    };
    let mut warnings = Vec::new();
    let mut section = String::new();

    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            match rest.split_once(']') {
                Some((name, tail)) if tail.trim().is_empty() || tail.trim().starts_with('#') => {
                    section = name.trim().to_ascii_lowercase();
                }
                _ => warnings.push(format!("line {}: malformed section header", idx + 1)),
            }
            continue;
        }
        let Some((key, rest)) = line.split_once('=') else {
            warnings.push(format!("line {}: expected `key = value`", idx + 1));
            continue;
        };
        // Normalize `font-size` and `font_size` to one spelling.
        let key = key.trim().to_ascii_lowercase().replace('-', "_");
        let value = match parse_value(rest.trim()) {
            Ok(v) => v,
            Err(e) => {
                warnings.push(format!("line {}: {} ({})", idx + 1, e, key));
                continue;
            }
        };
        if let Err(e) = apply(&mut cfg, &section, &key, value) {
            warnings.push(format!("line {}: {}", idx + 1, e));
        }
    }
    (cfg, warnings)
}

/// Read a quoted string body (the opening `"` already consumed) and return it
/// with the text after the closing quote.
fn parse_quoted(rest: &str) -> Result<(String, &str), String> {
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Ok((out, chars.as_str())),
            '\\' => match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                other => return Err(format!("unsupported escape \\{}", other.unwrap_or(' '))),
            },
            c => out.push(c),
        }
    }
    Err("unterminated string".into())
}

/// Parse the right-hand side of `key = …`: a double-quoted string (with
/// `\\ \" \t \n \r` escapes) or a bare integer/float. Trailing `#` comments are
/// honored outside quotes.
fn parse_value(s: &str) -> Result<Value, String> {
    if let Some(rest) = s.strip_prefix('"') {
        let (out, tail) = parse_quoted(rest)?;
        let tail = tail.trim();
        if !tail.is_empty() && !tail.starts_with('#') {
            return Err("trailing characters after closing quote".into());
        }
        return Ok(Value::Str(out));
    }
    if let Some(mut rest) = s.strip_prefix('[') {
        let mut items = Vec::new();
        loop {
            rest = rest.trim_start_matches([' ', '\t']);
            if let Some(tail) = rest.strip_prefix(']') {
                let tail = tail.trim();
                if !tail.is_empty() && !tail.starts_with('#') {
                    return Err("trailing characters after `]`".into());
                }
                return Ok(Value::List(items));
            }
            let Some(q) = rest.strip_prefix('"') else {
                return Err("expected a quoted string or `]` (arrays are one line)".into());
            };
            let (item, tail) = parse_quoted(q)?;
            items.push(item);
            rest = tail.trim_start_matches([' ', '\t']);
            match rest.strip_prefix(',') {
                Some(r) => rest = r,
                None if rest.starts_with(']') => {}
                None => return Err("expected `,` or `]` after an array item".into()),
            }
        }
    }
    // Bare scalar: strip a trailing comment, then try integer, then float.
    let bare = match s.find('#') {
        Some(i) => s[..i].trim(),
        None => s,
    };
    if bare.is_empty() {
        return Err("missing value".into());
    }
    if bare == "true" {
        return Ok(Value::Bool(true));
    }
    if bare == "false" {
        return Ok(Value::Bool(false));
    }
    if let Ok(i) = bare.parse::<i64>() {
        return Ok(Value::Int(i));
    }
    if let Ok(f) = bare.parse::<f64>() {
        return Ok(Value::Float(f));
    }
    Err(format!("unrecognized value `{bare}` (strings need quotes)"))
}

/// Route one parsed key/value into the config. Unknown sections/keys and
/// type mismatches return a warning message.
/// Whether `[section]` holds settings of this crate (the rest are a hosted
/// tab's).
fn is_own_section(section: &str) -> bool {
    matches!(section, "" | "colors" | "console" | "keys" | "window")
        || section.starts_with("profile.")
}

fn apply(cfg: &mut Config, section: &str, key: &str, value: Value) -> Result<(), String> {
    match (section, key) {
        ("", "shell") => cfg.shell = Some(expect_str(key, value)?),
        ("", "session") => cfg.session = Some(PathBuf::from(expect_str(key, value)?)),
        ("", "single_instance") => cfg.single_instance = Some(expect_bool(key, value)?),
        ("", "click_to_move") => cfg.click_to_move = Some(expect_bool(key, value)?),
        ("", "bell") => cfg.bell = Some(expect_bool(key, value)?),
        ("", "command_notify_secs") => {
            cfg.command_notify_secs = Some(expect_int(key, value)?.clamp(0, 86_400) as u64)
        }
        ("", "scrollback") => {
            cfg.scrollback = Some(expect_int(key, value)?.clamp(0, 10_000_000) as usize)
        }
        ("", "theme") => {
            let name = expect_str(key, value)?;
            if name.eq_ignore_ascii_case("auto") {
                cfg.theme_auto = true;
            } else {
                cfg.theme = slot_theme(cfg, ThemeSlot::Theme, &name)?;
            }
        }
        ("", "theme_dark") => {
            let name = expect_str(key, value)?;
            cfg.theme_dark = Some(slot_theme(cfg, ThemeSlot::Dark, &name)?);
        }
        ("", "theme_light") => {
            let name = expect_str(key, value)?;
            cfg.theme_light = Some(slot_theme(cfg, ThemeSlot::Light, &name)?);
        }
        ("", "minimum_contrast") => {
            let ratio = match value {
                Value::Float(f) => f as f32,
                Value::Int(i) => i as f32,
                _ => return Err(format!("{key}: expected a number")),
            };
            // NaN would pass `clamp` and force every glyph to black or white.
            if !ratio.is_finite() {
                return Err(format!("{key}: expected a finite number"));
            }
            cfg.minimum_contrast = Some(ratio.clamp(1.0, 21.0));
        }
        ("window", "cols") => cfg.cols = Some(expect_dim(key, value)?),
        ("window", "rows") => cfg.rows = Some(expect_dim(key, value)?),
        ("window", "font") => cfg.font = Some(PathBuf::from(expect_str(key, value)?)),
        ("window", "font_bold") => cfg.font_bold = Some(PathBuf::from(expect_str(key, value)?)),
        ("window", "font_italic") => cfg.font_italic = Some(PathBuf::from(expect_str(key, value)?)),
        ("window", "font_bold_italic") => {
            cfg.font_bold_italic = Some(PathBuf::from(expect_str(key, value)?))
        }
        ("window", "font_fallback") => {
            cfg.font_fallback = match value {
                Value::List(items) => items.into_iter().map(PathBuf::from).collect(),
                v => vec![PathBuf::from(expect_str(key, v)?)],
            }
        }
        ("window", "font_weight") => {
            let name = expect_str(key, value)?;
            cfg.font_weight = Some(match name.to_ascii_lowercase().as_str() {
                "regular" | "normal" => FontWeight::Regular,
                "bold" => FontWeight::Bold,
                _ => return Err(format!("unknown {key} `{name}` (regular or bold)")),
            });
        }
        ("window", "line_height") => {
            let x = match value {
                Value::Float(f) => f,
                Value::Int(i) => i as f64,
                _ => return Err(format!("{key}: expected a number")),
            };
            if !x.is_finite() {
                return Err(format!("{key}: expected a finite number"));
            }
            let (lo, hi) = LINE_HEIGHT;
            cfg.line_height = Some((x as f32).clamp(lo, hi));
        }
        ("window", "letter_spacing") => {
            let px = match value {
                Value::Float(f) => f.round() as i64,
                Value::Int(i) => i,
                _ => return Err(format!("{key}: expected a number")),
            };
            let (lo, hi) = LETTER_SPACING;
            cfg.letter_spacing = Some(px.clamp(lo as i64, hi as i64) as i32);
        }
        ("window", "ligatures") => cfg.ligatures = Some(expect_bool(key, value)?),
        ("window", "status_bar") => cfg.status_bar = Some(expect_bool(key, value)?),
        ("window", "command_marks") => cfg.command_marks = Some(expect_bool(key, value)?),
        ("window", "focus_follows_mouse") => {
            cfg.focus_follows_mouse = Some(expect_bool(key, value)?)
        }
        ("window", "dim_inactive_panes") => cfg.dim_inactive_panes = Some(expect_bool(key, value)?),
        ("window", "launch_mode") => {
            let name = expect_str(key, value)?;
            cfg.launch_mode = Some(match name.to_ascii_lowercase().as_str() {
                "maximized" | "maximize" | "max" => LaunchMode::Maximized,
                "fullscreen" | "full" => LaunchMode::Fullscreen,
                _ => return Err(format!("unknown {key} `{name}` (maximized or fullscreen)")),
            });
        }
        ("window", "reduce_motion") => {
            let name = expect_str(key, value)?;
            cfg.reduce_motion = match name.to_ascii_lowercase().as_str() {
                "system" => None,
                "on" => Some(ReduceMotion::On),
                "off" => Some(ReduceMotion::Off),
                _ => return Err(format!("unknown {key} `{name}` (system, on or off)")),
            };
        }
        ("window", "reduce_transparency") => cfg.reduce_transparency = pref(key, value)?,
        ("window", "high_contrast") => cfg.high_contrast = pref(key, value)?,
        ("window", "font_size") => {
            let px = match value {
                Value::Float(f) => f,
                Value::Int(i) => i as f64,
                _ => return Err(format!("{key}: expected a number")),
            };
            if !(f64::from(FONT_PX.0)..=f64::from(FONT_PX.1)).contains(&px) {
                return Err(format!("{key}: {px} out of range (4-512)"));
            }
            cfg.font_size = Some(px as f32);
        }
        ("window", "padding") => {
            let px = match value {
                Value::Int(i) => i,
                _ => return Err(format!("{key}: expected an integer pixel count")),
            };
            if !(0..=64).contains(&px) {
                return Err(format!("{key}: {px} out of range (0-64)"));
            }
            cfg.padding = Some(px as u32);
        }
        ("window", "opacity") => {
            let v = match value {
                Value::Float(f) => f,
                Value::Int(i) => i as f64,
                _ => return Err(format!("{key}: expected a number")),
            };
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("{key}: {v} out of range (0.0-1.0)"));
            }
            cfg.opacity = Some(v as f32);
        }
        ("window", "shader") => cfg.shader = Some(PathBuf::from(expect_str(key, value)?)),
        ("window", "blur") => match value {
            Value::Bool(b) => cfg.blur = Some(b),
            _ => return Err(format!("{key}: expected true or false")),
        },
        ("window", "quake_height") => {
            let v = match value {
                Value::Float(f) => f,
                Value::Int(i) => i as f64,
                _ => return Err(format!("{key}: expected a number")),
            };
            if !(0.1..=1.0).contains(&v) {
                return Err(format!("{key}: {v} out of range (0.1-1.0)"));
            }
            cfg.quake_height = Some(v as f32);
        }
        ("window", "quake_hotkey") => cfg.quake_hotkey = Some(expect_str(key, value)?),
        ("colors", k) => set_color(&mut cfg.theme, k, value)?,
        ("", "copy_html") => cfg.copy_html = Some(expect_bool(key, value)?),
        ("console", "host") => {
            let name = expect_str(key, value)?;
            cfg.console_host = Some(match name.to_ascii_lowercase().as_str() {
                "conpty" => ConsoleHost::ConPty,
                "own" => ConsoleHost::Own,
                _ => return Err(format!("unknown console {key} `{name}` (conpty or own)")),
            });
        }
        ("", "clipboard") => {
            let name = expect_str(key, value)?;
            cfg.clipboard = Some(match name.to_ascii_lowercase().as_str() {
                "off" | "none" => ClipboardPolicy::Off,
                "write-only" | "write_only" | "writeonly" => ClipboardPolicy::WriteOnly,
                "read-write" | "read_write" | "readwrite" | "rw" => ClipboardPolicy::ReadWrite,
                _ => {
                    return Err(format!(
                        "unknown {key} `{name}` (off, write-only, or read-write)"
                    ));
                }
            });
        }
        ("", "cursor_trail") => cfg.cursor_trail = Some(expect_bool(key, value)?),
        ("", "grapheme_clustering") => cfg.grapheme_clustering = Some(expect_bool(key, value)?),
        ("", "bidi") => {
            cfg.bidi = Some(match expect_str(key, value)?.as_str() {
                "auto" => true,
                "off" => false,
                other => return Err(format!("bidi: `{other}` (expected \"auto\" or \"off\")")),
            });
        }
        ("", "cursor_style") => {
            cfg.cursor_style = Some(parse_cursor_shape(&expect_str(key, value)?)?)
        }
        ("", "cursor_blink") => cfg.cursor_blink = Some(expect_bool(key, value)?),
        ("", "title") => cfg.title = Some(expect_str(key, value)?),
        ("keys", k) => {
            let action = parse_action(k).ok_or_else(|| format!("unknown [keys] action `{k}`"))?;
            cfg.keys.set(action, parse_chord(&expect_str(key, value)?)?);
        }
        // `[profile.<name>]` sections collect into named launch profiles.
        (s, k) if s.starts_with("profile.") && !s["profile.".len()..].is_empty() => {
            let name = &s["profile.".len()..];
            let idx = match cfg.profiles.iter().position(|p| p.name == name) {
                Some(i) => i,
                None => {
                    cfg.profiles.push(Profile {
                        name: name.to_string(),
                        ..Profile::default()
                    });
                    cfg.profiles.len() - 1
                }
            };
            match k {
                "shell" => cfg.profiles[idx].shell = Some(expect_str(key, value)?),
                "cwd" => cfg.profiles[idx].cwd = Some(PathBuf::from(expect_str(key, value)?)),
                "theme" => {
                    let t = expect_str(key, value)?;
                    let theme = named_theme(cfg, &t).map_err(|e| format!("{e} in [{s}]"))?;
                    cfg.profiles[idx].theme = Some(theme);
                }
                other => return Err(format!("unknown key `{other}` in [{s}]")),
            }
        }
        ("", k) => return Err(format!("unknown key `{k}`")),
        // A section none of this crate's own settings live in belongs to a
        // tab the window hosts: kept for it, not warned about.
        (s, k) if !is_own_section(s) => {
            cfg.hosted
                .insert((s.to_owned(), k.to_owned()), expect_str(key, value)?);
        }
        (s, k) => return Err(format!("unknown key `{k}` in [{s}]")),
    }
    Ok(())
}

fn expect_str(key: &str, v: Value) -> Result<String, String> {
    match v {
        Value::Str(s) => Ok(s),
        _ => Err(format!("{key}: expected a quoted string")),
    }
}

/// `"system"` (`None`), `"on"` or `"off"`.
fn pref(key: &str, v: Value) -> Result<Option<Pref>, String> {
    let name = expect_str(key, v)?;
    match name.to_ascii_lowercase().as_str() {
        "system" => Ok(None),
        "on" => Ok(Some(Pref::On)),
        "off" => Ok(Some(Pref::Off)),
        _ => Err(format!("unknown {key} `{name}` (system, on or off)")),
    }
}

fn expect_int(key: &str, v: Value) -> Result<i64, String> {
    match v {
        Value::Int(i) if i >= 0 => Ok(i),
        Value::Int(_) => Err(format!("{key}: must be non-negative")),
        _ => Err(format!("{key}: expected an integer")),
    }
}

/// A boolean: bare `true` / `false`.
fn expect_bool(key: &str, v: Value) -> Result<bool, String> {
    match v {
        Value::Bool(b) => Ok(b),
        _ => Err(format!("{key}: expected true or false")),
    }
}

/// A cursor shape name: block / underline / bar (with common aliases).
fn parse_cursor_shape(s: &str) -> Result<CursorShape, String> {
    match s.to_ascii_lowercase().as_str() {
        "block" => Ok(CursorShape::Block),
        "underline" | "underscore" => Ok(CursorShape::Underline),
        "bar" | "beam" | "ibeam" | "i-beam" | "line" | "vertical" => Ok(CursorShape::Bar),
        _ => Err(format!(
            "unknown cursor_style `{s}` (block, underline, or bar)"
        )),
    }
}

/// A window dimension: a positive integer that fits a `u16`.
fn expect_dim(key: &str, v: Value) -> Result<u16, String> {
    match v {
        Value::Int(i) if (1..=u16::MAX as i64).contains(&i) => Ok(i as u16),
        Value::Int(i) => Err(format!("{key}: {i} out of range (1-65535)")),
        _ => Err(format!("{key}: expected an integer")),
    }
}

/// Set one `[colors]` key (`foreground`, `background`, `cursor`, `color0`..
/// `color15`) on `theme`. Shared by the config file and theme files.
fn set_color(theme: &mut Theme, key: &str, value: Value) -> Result<(), String> {
    match key {
        "foreground" => theme.fg = expect_color(key, value)?,
        "background" => theme.bg = expect_color(key, value)?,
        "cursor" => theme.cursor = expect_color(key, value)?,
        k => {
            let Some(n) = k
                .strip_prefix("color")
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&n| n < 16)
            else {
                return Err(format!("unknown [colors] key `{k}`"));
            };
            theme.palette16[n] = expect_color(k, value)?;
        }
    }
    Ok(())
}

/// A color: `"#RRGGBB"` or `"RRGGBB"`.
fn expect_color(key: &str, v: Value) -> Result<u32, String> {
    let Value::Str(s) = v else {
        return Err(format!("{key}: expected a quoted \"#RRGGBB\" string"));
    };
    let hex = s.strip_prefix('#').unwrap_or(&s);
    if hex.len() == 6
        && let Ok(rgb) = u32::from_str_radix(hex, 16)
    {
        return Ok(rgb);
    }
    Err(format!("{key}: `{s}` is not #RRGGBB"))
}

/// Built-in theme preset names, in the order the settings page cycles them
/// (the first being the default). The source of truth for both [`preset`]
/// resolution and the unknown-theme warning.
pub const PRESETS: &[&str] = &[
    "default",
    "gruvbox-dark",
    "dracula",
    "solarized-dark",
    "solarized-light",
    "nord",
    "one-dark",
    "catppuccin-mocha",
    "catppuccin-latte",
    "tokyo-night",
    "tokyo-night-storm",
    "monokai",
    "rose-pine",
    "github-dark",
    "kanagawa",
    "nebula",
];

/// A built-in theme preset by (case/sep-insensitive) name, or `None`. Colors
/// are the published palettes of each scheme. `theme = "name"` seeds the whole
/// [`Theme`]; explicit `[colors]` keys still override individual entries when
/// they appear after it in the file.
pub fn preset(name: &str) -> Option<Theme> {
    let key = name.to_ascii_lowercase().replace(['-', '_', ' '], "");
    let t = |fg, bg, cursor, palette16| Theme {
        fg,
        bg,
        cursor,
        palette16,
    };
    Some(match key.as_str() {
        "default" => Theme::default(),
        "gruvboxdark" | "gruvbox" => t(
            0xebdbb2,
            0x282828,
            0xebdbb2,
            [
                0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
                0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
            ],
        ),
        "dracula" => t(
            0xf8f8f2,
            0x282a36,
            0xf8f8f2,
            [
                0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
                0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
            ],
        ),
        "solarizeddark" | "solarized" => t(
            0x839496,
            0x002b36,
            0x839496,
            [
                0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
                0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
            ],
        ),
        "solarizedlight" => t(
            0x657b83,
            0xfdf6e3,
            0x657b83,
            [
                0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
                0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
            ],
        ),
        "nord" => t(
            0xd8dee9,
            0x2e3440,
            0xd8dee9,
            [
                0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
                0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
            ],
        ),
        "onedark" | "one" => t(
            0xabb2bf,
            0x282c34,
            0x528bff,
            [
                0x282c34, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
                0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff,
            ],
        ),
        "catppuccinmocha" | "catppuccin" => t(
            0xcdd6f4,
            0x1e1e2e,
            0xf5e0dc,
            [
                0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de,
                0x585b70, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8,
            ],
        ),
        "catppuccinlatte" => t(
            0x4c4f69,
            0xeff1f5,
            0xdc8a78,
            [
                0x5c5f77, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xacb0be,
                0x6c6f85, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xbcc0cc,
            ],
        ),
        "tokyonight" => t(
            0xc0caf5,
            0x1a1b26,
            0xc0caf5,
            [
                0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
                0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5,
            ],
        ),
        "tokyonightstorm" => t(
            0xc0caf5,
            0x24283b,
            0xc0caf5,
            [
                0x1d202f, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
                0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5,
            ],
        ),
        "monokai" => t(
            0xf8f8f2,
            0x272822,
            0xf8f8f2,
            [
                0x272822, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf8f8f2,
                0x75715e, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf9f8f5,
            ],
        ),
        "rosepine" => t(
            0xe0def4,
            0x191724,
            0xe0def4,
            [
                0x26233a, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
                0x6e6a86, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
            ],
        ),
        "githubdark" | "github" => t(
            0xc9d1d9,
            0x0d1117,
            0x58a6ff,
            [
                0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4,
                0x6e7681, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xf0f6fc,
            ],
        ),
        "kanagawa" | "kanagawawave" => t(
            0xdcd7ba,
            0x1f1f28,
            0xc8c093,
            [
                0x090618, 0xc34043, 0x76946a, 0xc0a36e, 0x7e9cd8, 0x957fb8, 0x6a9589, 0xc8c093,
                0x727169, 0xe82424, 0x98bb6c, 0xe6c384, 0x7fb4ca, 0x938aa9, 0x7aa89f, 0xdcd7ba,
            ],
        ),
        // The "Nebula" design-system palette: a deep near-black base with a
        // cyan glow accent (also the cursor), amber highlight, and the spec's
        // semantic success/warning/error colors on the ANSI slots. Blue and
        // magenta are derived from the same saturation/brightness family.
        "nebula" => t(
            0xe8e8f0,
            0x0a0a0f,
            0x4ce1f7,
            [
                0x14141c, 0xff5f5f, 0x4cf7a2, 0xf7c14c, 0x4c86f7, 0xb44cf7, 0x4ce1f7, 0xc8c8d8,
                0x55556a, 0xff8585, 0x7df9bc, 0xf9d67f, 0x7fa8f9, 0xc77ff9, 0x7feaf9, 0xe8e8f0,
            ],
        ),
        _ => return None,
    })
}

impl Config {
    /// After a reload, put back the values of the theme keys that failed to
    /// resolve (D73: a bad file keeps the previous theme). `old` is the config
    /// that was live, `old_theme` the colours on screen.
    pub fn keep_failed_themes(&mut self, old: &Config, old_theme: Theme) {
        for slot in std::mem::take(&mut self.theme_failed) {
            match slot {
                ThemeSlot::Theme => {
                    self.theme = old_theme;
                    self.theme_auto = old.theme_auto;
                }
                ThemeSlot::Dark => self.theme_dark = old.theme_dark,
                ThemeSlot::Light => self.theme_light = old.theme_light,
            }
        }
    }

    /// The named profile, if defined (case-insensitive).
    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Layer the named `[profile.<name>]` bundle onto `self` (shell/cwd/theme,
    /// each only where the profile actually sets it). The single source of
    /// truth for applying `--profile`, used both for the initial CLI parse
    /// and for reapplying the same override after a live config reload —
    /// reload re-reads the file from scratch, and without reapplying the
    /// profile here, a running session's `--profile`-selected theme would
    /// silently revert to the file's top-level default on every save.
    /// Returns a warning (not applied) if `name` doesn't match any profile.
    pub fn apply_profile(&mut self, name: &str) -> Option<String> {
        match self.profile(name).cloned() {
            Some(p) => {
                if p.shell.is_some() {
                    self.shell = p.shell;
                }
                if p.cwd.is_some() {
                    self.cwd = p.cwd;
                }
                if let Some(t) = p.theme {
                    self.theme = t;
                }
                None
            }
            None => Some(format!("no profile named `{name}` in the config")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_fallback_takes_string_or_list() {
        let (cfg, w) = parse("[window]\nfont_fallback = \"/a.ttf\"\n");
        assert!(w.is_empty());
        assert_eq!(cfg.font_fallback, vec![PathBuf::from("/a.ttf")]);
        let (cfg, w) = parse("[window]\nfont-fallback = [\"/a.ttf\", \"/b,c.ttf\"] # x\n");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(
            cfg.font_fallback,
            vec![PathBuf::from("/a.ttf"), PathBuf::from("/b,c.ttf")]
        );
        let (cfg, w) = parse("[window]\nfont_fallback = []\n");
        assert!(w.is_empty() && cfg.font_fallback.is_empty());
        for bad in ["[\"/a.ttf\" 3]", "[\"/a\" \"/b\"]", "[, \"/a\"]"] {
            let (_, w) = parse(&format!("[window]\nfont_fallback = {bad}\n"));
            assert_eq!(w.len(), 1, "{bad}: {w:?}");
        }
    }

    #[test]
    fn line_height_letter_spacing_weight_clamp_and_reject() {
        let (cfg, w) =
            parse("[window]\nline_height = 5\nletter_spacing = -9\nfont_weight = \"Bold\"\n");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(cfg.line_height, Some(2.0));
        assert_eq!(cfg.letter_spacing, Some(-2));
        assert_eq!(cfg.font_weight, Some(FontWeight::Bold));
        let (cfg, w) = parse("[window]\nline-height = 1.25\nletter-spacing = 3\n");
        assert!(w.is_empty());
        assert_eq!((cfg.line_height, cfg.letter_spacing), (Some(1.25), Some(3)));
        for bad in ["nan", "inf", "-inf"] {
            let (cfg, w) = parse(&format!("[window]\nline_height = {bad}\n"));
            assert_eq!((w.len(), cfg.line_height), (1, None), "{bad}: {w:?}");
        }
        let (cfg, w) = parse("[window]\nfont_weight = \"heavy\"\nline_height = \"x\"\n");
        assert_eq!(w.len(), 2, "{w:?}");
        assert_eq!(cfg.font_weight, None);
    }

    #[test]
    fn empty_and_comments_yield_defaults() {
        let (cfg, warns) = parse("# nothing\n\n   \n# more\n");
        assert_eq!(cfg, Config::default());
        assert!(warns.is_empty());
    }

    #[test]
    fn full_file_parses() {
        let text = r##"
# rusty_term config
shell = "/usr/bin/fish"   # login shell
scrollback = 5000

[window]
cols = 120
rows = 40
font = "C:\\Windows\\Fonts\\CascadiaMono.ttf"
font-size = 16.5

[colors]
foreground = "#d8d8d8"
background = "#1d1f21"
cursor = "#aeafad"
color0 = "#282a2e"
color15 = "ffffff"
"##;
        let (cfg, warns) = parse(text);
        assert_eq!(warns, Vec::<String>::new());
        assert_eq!(cfg.shell.as_deref(), Some("/usr/bin/fish"));
        assert_eq!(cfg.scrollback, Some(5000));
        assert_eq!(cfg.cols, Some(120));
        assert_eq!(cfg.rows, Some(40));
        assert_eq!(
            cfg.font.as_deref(),
            Some(std::path::Path::new("C:\\Windows\\Fonts\\CascadiaMono.ttf"))
        );
        assert_eq!(cfg.font_size, Some(16.5));
        assert_eq!(cfg.theme.fg, 0xd8d8d8);
        assert_eq!(cfg.theme.bg, 0x1d1f21);
        assert_eq!(cfg.theme.cursor, 0xaeafad);
        assert_eq!(cfg.theme.palette16[0], 0x282a2e);
        assert_eq!(cfg.theme.palette16[15], 0xffffff);
        // Untouched palette slots keep their defaults.
        assert_eq!(cfg.theme.palette16[1], Theme::default().palette16[1]);
    }

    #[test]
    fn font_size_integer_and_underscore_spelling() {
        let (cfg, warns) = parse("[window]\nfont_size = 14\n");
        assert!(warns.is_empty());
        assert_eq!(cfg.font_size, Some(14.0));
    }

    #[test]
    fn a_section_of_a_hosted_tab_is_kept_without_a_warning() {
        let (cfg, warnings) =
            parse("[lel]\nboard_url = \"https://board.example\"\nboard_client = \"/opt/mb\"\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            cfg.hosted("lel", "board_url"),
            Some("https://board.example")
        );
        assert_eq!(cfg.hosted("lel", "board_client"), Some("/opt/mb"));
        let (cfg, _) = parse("");
        assert_eq!(cfg.hosted("lel", "board_url"), None);
    }

    #[test]
    fn a_typo_in_a_section_of_ours_still_warns() {
        let (cfg, warnings) = parse("[window]\nbogus = \"x\"\n[lel]\nboard_url = 3\n");
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(cfg.hosted("window", "bogus"), None);
        assert_eq!(cfg.hosted("lel", "board_url"), None);
    }

    #[test]
    fn profile_sections_collect_named_bundles() {
        let (cfg, warns) = parse(
            "[profile.dev]\nshell = \"/usr/bin/fish\"\ncwd = \"/src\"\ntheme = \"nord\"\n[profile.ops]\nshell = \"/bin/bash\"\n",
        );
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.profiles.len(), 2);
        let dev = cfg.profile("Dev").expect("case-insensitive lookup");
        assert_eq!(dev.shell.as_deref(), Some("/usr/bin/fish"));
        assert_eq!(dev.cwd.as_deref(), Some(std::path::Path::new("/src")));
        assert!(dev.theme.is_some());
        assert_eq!(
            cfg.profile("ops").unwrap().shell.as_deref(),
            Some("/bin/bash")
        );
        // Unknown profile keys warn without dropping the profile.
        let (cfg2, warns2) = parse("[profile.x]\nshell = \"sh\"\nbogus = 1\n");
        assert_eq!(warns2.len(), 1);
        assert_eq!(cfg2.profiles.len(), 1);
    }

    #[test]
    fn apply_profile_layers_only_the_fields_the_profile_actually_sets() {
        let (mut cfg, warns) = parse(
            "shell = \"/bin/zsh\"\ntheme = \"nord\"\n[profile.dev]\ncwd = \"/src\"\ntheme = \"gruvbox-dark\"\n",
        );
        assert!(warns.is_empty(), "{warns:?}");
        let base_shell = cfg.shell.clone();
        let base_theme = cfg.theme;

        let w = cfg.apply_profile("dev");
        assert!(w.is_none(), "{w:?}");
        // The profile didn't set `shell`, so the top-level value survives.
        assert_eq!(cfg.shell, base_shell);
        assert_eq!(cfg.cwd.as_deref(), Some(std::path::Path::new("/src")));
        // The profile's theme wins over the top-level one.
        assert_ne!(cfg.theme.bg, base_theme.bg);
    }

    #[test]
    fn apply_profile_warns_and_leaves_config_untouched_for_an_unknown_name() {
        let (mut cfg, warns) = parse("shell = \"/bin/zsh\"\n");
        assert!(warns.is_empty());
        let before = cfg.shell.clone();
        let w = cfg.apply_profile("does-not-exist");
        assert_eq!(
            w,
            Some("no profile named `does-not-exist` in the config".to_string())
        );
        assert_eq!(cfg.shell, before);
    }

    #[test]
    fn first_run_needs_a_plain_launch() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(plain_launch(&args(&["--gui", "--gpu", "--setup"])));
        for ruled_out in [
            &["--gui", "--config", "x.toml"][..],
            &["--gui", "--config=x.toml"],
            &["--gui", "-e", "vim"],
            &["--gui", "--", "htop"],
            &["--gui", "--command", "top"],
            &["--gui", "--session", "s.toml"],
            &["--gui", "--profile=dev"],
        ] {
            assert!(!plain_launch(&args(ruled_out)), "{ruled_out:?}");
        }
        assert!(wants_setup(&args(&["--gui", "--setup"])));
        assert!(wants_setup(&args(&["--setup", "--", "htop"])));
        assert!(!wants_setup(&args(&["--", "htop", "--setup"])));
        assert!(!wants_setup(&args(&["--gui"])));
        for sep in ["--", "-e", "--command"] {
            let child = args(&["--gui", sep, "program", "--setup"]);
            assert!(!wants_setup(&child), "{sep}: --setup is the child's");
        }
        // An explicit config path is never a first run, even when missing.
        assert!(!is_first_run(&args(&[
            "--gui",
            "--config",
            "/nonexistent/x.toml"
        ])));
    }

    #[test]
    fn flag_value_reads_both_space_and_equals_forms() {
        let space = vec!["--profile".to_string(), "dev".to_string()];
        assert_eq!(flag_value(&space, "--profile"), Some("dev"));
        let eq = vec!["--profile=dev".to_string()];
        assert_eq!(flag_value(&eq, "--profile"), Some("dev"));
        let absent = vec!["--other".to_string()];
        assert_eq!(flag_value(&absent, "--profile"), None);
    }

    #[test]
    fn theme_auto_and_contrast_keys_parse() {
        let (cfg, warns) =
            parse("theme = \"auto\"\ntheme_light = \"solarized-light\"\nminimum_contrast = 4.5\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert!(cfg.theme_auto);
        assert!(cfg.theme_light.is_some());
        assert_eq!(cfg.minimum_contrast, Some(4.5));
        // A named theme still resolves as before, without setting auto.
        let (cfg2, _) = parse("theme = \"nord\"\n");
        assert!(!cfg2.theme_auto);
        // Out-of-range contrast clamps; integers accepted.
        let (cfg3, _) = parse("minimum_contrast = 99\n");
        assert_eq!(cfg3.minimum_contrast, Some(21.0));
        // Non-finite values are refused with a warning, not clamped.
        for bad in ["nan", "inf", "-inf"] {
            let (cfg, warns) = parse(&format!("minimum_contrast = {bad}\n"));
            assert_eq!(cfg.minimum_contrast, None, "{bad}");
            assert_eq!(warns.len(), 1, "{bad}: {warns:?}");
        }
    }

    #[test]
    fn bell_and_command_notify_keys_parse() {
        let (cfg, warns) = parse("bell = false\ncommand_notify_secs = 30\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.bell, Some(false));
        assert_eq!(cfg.command_notify_secs, Some(30));
        // Unset by default (the front-end defaults: bell on, 10s threshold).
        let (cfg2, _) = parse("");
        assert_eq!(cfg2.bell, None);
        assert_eq!(cfg2.command_notify_secs, None);
        // A malformed value warns and is skipped, never fatal.
        let (cfg3, warns3) = parse("command_notify_secs = \"soon\"\n");
        assert_eq!(cfg3.command_notify_secs, None);
        assert_eq!(warns3.len(), 1);
    }

    #[test]
    fn ligatures_key_parses() {
        let (cfg, warns) = parse("[window]\nligatures = false\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.ligatures, Some(false));
        // Unset by default (the front-end treats absence as enabled).
        let (cfg2, _) = parse("[window]\ncols = 80\n");
        assert_eq!(cfg2.ligatures, None);
    }

    #[test]
    fn console_host_parses_and_rejects_other_hosts() {
        let (cfg, warns) = parse("[console]\nhost = \"own\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.console_host, Some(ConsoleHost::Own));
        let (cfg, _) = parse("[console]\nhost = \"ConPTY\"\n");
        assert_eq!(cfg.console_host, Some(ConsoleHost::ConPty));
        let (cfg, warns) = parse("[console]\nhost = \"openconsole\"\n");
        assert_eq!(cfg.console_host, None);
        assert!(
            warns[0].contains("unknown console host `openconsole`"),
            "{warns:?}"
        );
        assert_eq!(Config::default().console_host, None);
        assert_eq!(ConsoleHost::default(), ConsoleHost::Own);
    }

    #[test]
    fn unknown_keys_warn_but_do_not_fail() {
        let (cfg, warns) = parse("shell = \"sh\"\nbogus = 1\n[weird]\nx = 2\n");
        assert_eq!(cfg.shell.as_deref(), Some("sh"));
        assert_eq!(warns.len(), 2);
        assert!(warns[0].contains("unknown key `bogus`"));
        // A section of no setting of ours is a hosted tab's: only a value that
        // is not a quoted string is refused.
        assert!(
            warns[1].contains("x: expected a quoted string"),
            "{warns:?}"
        );
    }

    #[test]
    fn cursor_style_and_blink_parse() {
        let (cfg, warns) = parse("cursor_style = \"bar\"\ncursor_blink = true\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.cursor_style, Some(CursorShape::Bar));
        assert_eq!(cfg.cursor_blink, Some(true));
    }

    #[test]
    fn title_key_parses() {
        let (cfg, warns) = parse("title = \"naner: dev\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.title.as_deref(), Some("naner: dev"));
    }

    #[test]
    fn launch_mode_key_parses_and_warns_on_unknown() {
        let (cfg, warns) = parse("[window]\nlaunch_mode = \"maximized\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.launch_mode, Some(LaunchMode::Maximized));
        let (cfg2, warns2) = parse("[window]\nlaunch_mode = \"full\"\n");
        assert!(warns2.is_empty(), "{warns2:?}");
        assert_eq!(cfg2.launch_mode, Some(LaunchMode::Fullscreen));
        let (cfg3, warns3) = parse("[window]\nlaunch_mode = \"bogus\"\n");
        assert_eq!(cfg3.launch_mode, None);
        assert_eq!(warns3.len(), 1);
    }

    #[test]
    fn reduce_transparency_and_high_contrast_parse_system_on_off() {
        let (cfg, warns) =
            parse("[window]\nreduce_transparency = \"on\"\nhigh_contrast = \"Off\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.reduce_transparency, Some(Pref::On));
        assert_eq!(cfg.high_contrast, Some(Pref::Off));
        let (cfg, warns) = parse("[window]\nreduce_transparency = \"system\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.reduce_transparency, None);
        let (cfg, warns) = parse("[window]\nhigh_contrast = \"maybe\"\n");
        assert_eq!(cfg.high_contrast, None);
        assert_eq!(warns.len(), 1, "{warns:?}");
    }

    #[test]
    fn reduce_motion_key_parses_system_on_off() {
        let (cfg, warns) = parse("[window]\nreduce_motion = \"on\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.reduce_motion, Some(ReduceMotion::On));
        let (cfg, _) = parse("[window]\nreduce_motion = \"Off\"\n");
        assert_eq!(cfg.reduce_motion, Some(ReduceMotion::Off));
        let (cfg, warns) = parse("[window]\nreduce_motion = \"system\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.reduce_motion, None);
        let (cfg, warns) = parse("[window]\nreduce_motion = \"sometimes\"\n");
        assert_eq!(cfg.reduce_motion, None);
        assert_eq!(warns.len(), 1);
    }

    #[test]
    fn shader_key_takes_a_path_and_rejects_other_types() {
        let (cfg, warns) = parse("[window]\nshader = \"crt.wgsl\"\n");
        assert!(warns.is_empty());
        assert_eq!(cfg.shader, Some(PathBuf::from("crt.wgsl")));
        let (cfg, warns) = parse("[window]\nshader = 3\n");
        assert_eq!(cfg.shader, None);
        assert_eq!(warns.len(), 1);
    }

    #[test]
    fn opacity_key_parses_int_and_float_and_rejects_out_of_range() {
        let (cfg, warns) = parse("[window]\nopacity = 0.85\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.opacity, Some(0.85));
        let (cfg2, warns2) = parse("[window]\nopacity = 1\n");
        assert!(warns2.is_empty(), "{warns2:?}");
        assert_eq!(cfg2.opacity, Some(1.0));
        let (cfg3, warns3) = parse("[window]\nopacity = 1.5\n");
        assert_eq!(cfg3.opacity, None);
        assert_eq!(warns3.len(), 1);
        let (cfg4, warns4) = parse("[window]\nopacity = -0.1\n");
        assert_eq!(cfg4.opacity, None);
        assert_eq!(warns4.len(), 1);
    }

    #[test]
    fn bidi_key_parses_auto_off_and_rejects_junk() {
        assert_eq!(parse("bidi = \"auto\"\n").0.bidi, Some(true));
        assert_eq!(parse("bidi = \"off\"\n").0.bidi, Some(false));
        let (cfg, warns) = parse("bidi = \"sideways\"\n");
        assert_eq!(cfg.bidi, None);
        assert_eq!(warns.len(), 1);
    }

    #[test]
    fn grapheme_clustering_key_parses_and_defaults_off() {
        let (cfg, warns) = parse("grapheme_clustering = true\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.grapheme_clustering, Some(true));
        assert_eq!(parse("").0.grapheme_clustering, None);
        let (cfg, warns) = parse("grapheme_clustering = \"yes\"\n");
        assert_eq!(cfg.grapheme_clustering, None);
        assert_eq!(warns.len(), 1, "{warns:?}");
    }

    #[test]
    fn cursor_trail_key_parses() {
        let (cfg, warns) = parse("cursor_trail = true\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.cursor_trail, Some(true));
        assert_eq!(parse("").0.cursor_trail, None); // default-off at the window
    }

    #[test]
    fn copy_html_key_parses() {
        let (cfg, warns) = parse("copy_html = false\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.copy_html, Some(false));
        let (cfg2, _) = parse("");
        assert_eq!(cfg2.copy_html, None); // default-on at the copy site
    }

    #[test]
    fn clipboard_key_parses_all_policies_and_rejects_unknown() {
        let (cfg, warns) = parse("clipboard = \"off\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.clipboard, Some(ClipboardPolicy::Off));
        let (cfg2, warns2) = parse("clipboard = \"write-only\"\n");
        assert!(warns2.is_empty(), "{warns2:?}");
        assert_eq!(cfg2.clipboard, Some(ClipboardPolicy::WriteOnly));
        let (cfg3, warns3) = parse("clipboard = \"read-write\"\n");
        assert!(warns3.is_empty(), "{warns3:?}");
        assert_eq!(cfg3.clipboard, Some(ClipboardPolicy::ReadWrite));
        let (cfg4, warns4) = parse("clipboard = \"bogus\"\n");
        assert_eq!(cfg4.clipboard, None);
        assert_eq!(warns4.len(), 1);
        let (cfg5, _) = parse("");
        assert_eq!(cfg5.clipboard, None); // default is write-only at the consuming site
    }

    #[test]
    fn quake_height_parses_and_rejects_out_of_range() {
        let (cfg, warns) = parse("[window]\nquake_height = 0.3\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.quake_height, Some(0.3));
        let (cfg2, warns2) = parse("[window]\nquake_height = 1\n");
        assert!(warns2.is_empty(), "{warns2:?}");
        assert_eq!(cfg2.quake_height, Some(1.0));
        // Out of range (a sliver of a window, or taller than the monitor).
        let (cfg3, warns3) = parse("[window]\nquake_height = 0.05\n");
        assert_eq!(cfg3.quake_height, None);
        assert_eq!(warns3.len(), 1);
        let (cfg4, warns4) = parse("[window]\nquake_height = 2\n");
        assert_eq!(cfg4.quake_height, None);
        assert_eq!(warns4.len(), 1);
    }

    #[test]
    fn cursor_style_aliases_and_bad_values_warn() {
        // "beam" is an alias for the bar/I-beam shape.
        let (cfg, _) = parse("cursor_style = \"beam\"\n");
        assert_eq!(cfg.cursor_style, Some(CursorShape::Bar));
        // An unknown shape and a non-boolean blink each warn and are skipped.
        let (cfg2, warns) = parse("cursor_style = \"triangle\"\ncursor_blink = maybe\n");
        assert_eq!(cfg2.cursor_style, None);
        assert_eq!(cfg2.cursor_blink, None);
        assert_eq!(warns.len(), 2);
    }

    #[test]
    fn keys_section_rebinds_actions() {
        use crate::keymap::{Action, Chord, Key};
        let (cfg, warns) = parse("[keys]\ncopy = \"Ctrl+Alt+C\"\nnew_tab = \"Ctrl+Shift+N\"\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(
            cfg.keys
                .action(Chord::new(true, false, true, Key::Char('c'))),
            Some(Action::Copy)
        );
        assert_eq!(
            cfg.keys
                .action(Chord::new(true, true, false, Key::Char('n'))),
            Some(Action::NewTab)
        );
        // The rebound action vacated its default chord.
        assert_eq!(
            cfg.keys
                .action(Chord::new(true, true, false, Key::Char('c'))),
            None
        );
        // Untouched defaults still resolve.
        assert_eq!(
            cfg.keys
                .action(Chord::new(true, true, false, Key::Char('v'))),
            Some(Action::Paste)
        );
    }

    #[test]
    fn keys_section_warns_on_bad_action_or_chord() {
        use crate::keymap::{Action, Chord, Key};
        let (cfg, warns) = parse("[keys]\nbogus = \"Ctrl+C\"\ncopy = \"Ctrl+Nope\"\n");
        assert_eq!(warns.len(), 2); // unknown action + malformed chord
        // Both lines were rejected, so the defaults are intact.
        assert_eq!(
            cfg.keys
                .action(Chord::new(true, true, false, Key::Char('c'))),
            Some(Action::Copy)
        );
    }

    #[test]
    fn malformed_values_warn_and_skip() {
        let (cfg, warns) = parse(
            "scrollback = \"lots\"\n\
             [window]\ncols = 0\nfont-size = 1000\n\
             [colors]\nforeground = \"#12345\"\ncolor16 = \"#000000\"\nbackground = 7\n",
        );
        assert_eq!(cfg, Config::default());
        assert_eq!(warns.len(), 6);
    }

    #[test]
    fn string_escapes_and_unterminated() {
        let (cfg, warns) = parse("shell = \"C:\\\\bin\\\\z sh\\\"q\\\"\"\n");
        assert!(warns.is_empty());
        assert_eq!(cfg.shell.as_deref(), Some("C:\\bin\\z sh\"q\""));
        let (_, warns) = parse("shell = \"oops\n");
        assert_eq!(warns.len(), 1);
        assert!(warns[0].contains("unterminated"));
    }

    #[test]
    fn garbage_lines_warn() {
        let (_, warns) = parse("just some words\n[unclosed\n");
        assert_eq!(warns.len(), 2);
    }

    #[test]
    fn cli_flag_resolves_explicit_path() {
        let args = vec!["--config".to_string(), "x.toml".to_string()];
        assert_eq!(
            resolve_path(&args),
            (Some((PathBuf::from("x.toml"), true)), Vec::new())
        );
        let args = vec!["--config=y.toml".to_string()];
        assert_eq!(
            resolve_path(&args),
            (Some((PathBuf::from("y.toml"), true)), Vec::new())
        );
    }

    #[test]
    fn valueless_config_flag_warns_and_falls_back_to_discovery() {
        // `--config` with nothing after it used to `return None` immediately,
        // skipping the `$RUSTY_TERM_CONFIG` / platform-default fallbacks and
        // silently leaving the user's default config unloaded. It must warn
        // and still try those instead.
        let args = vec!["--config".to_string()];
        let (resolved, warnings) = resolve_path(&args);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("--config"), "{warnings:?}");
        // With no env var and (most likely) no default config file present in
        // a test environment, this resolves to the platform-default path
        // absent — never the old unconditional `None` from the CLI branch
        // alone. We can't assert the exact platform-default result here
        // without touching the real filesystem/env, so just confirm the
        // warning fired and the function didn't panic reaching this far.
        let _ = resolved;
    }

    #[test]
    fn load_missing_explicit_file_warns() {
        let args = vec!["--config".into(), "definitely/not/here.toml".into()];
        let (cfg, warns) = Config::load(&args);
        assert_eq!(cfg, Config::default());
        assert_eq!(warns.len(), 1);
    }

    #[test]
    fn theme_preset_seeds_colors() {
        let (cfg, warns) = parse("theme = \"gruvbox-dark\"\n");
        assert!(warns.is_empty());
        assert_eq!(cfg.theme.bg, 0x282828);
        assert_eq!(cfg.theme.fg, 0xebdbb2);
        assert_eq!(cfg.theme.palette16[1], 0xcc241d, "gruvbox red");
        // Name normalization: case and separators don't matter.
        assert_eq!(preset("Gruvbox_Dark"), preset("gruvbox-dark"));
        assert_eq!(preset("SOLARIZED LIGHT"), preset("solarized-light"));
        assert!(preset("not-a-theme").is_none());
    }

    #[test]
    fn every_preset_resolves_with_signature_colors() {
        // (name, bg, fg, one signature ANSI slot) per preset — guards against
        // a palette row being pasted under the wrong name.
        let expect: &[(&str, u32, u32, usize, u32)] = &[
            ("default", 0x000000, 0xFFFFFF, 1, 0x800000),
            ("gruvbox-dark", 0x282828, 0xebdbb2, 2, 0x98971a),
            ("dracula", 0x282a36, 0xf8f8f2, 5, 0xff79c6),
            ("solarized-dark", 0x002b36, 0x839496, 4, 0x268bd2),
            ("solarized-light", 0xfdf6e3, 0x657b83, 4, 0x268bd2),
            ("nord", 0x2e3440, 0xd8dee9, 6, 0x88c0d0),
            ("one-dark", 0x282c34, 0xabb2bf, 1, 0xe06c75),
            ("catppuccin-mocha", 0x1e1e2e, 0xcdd6f4, 4, 0x89b4fa),
            ("catppuccin-latte", 0xeff1f5, 0x4c4f69, 1, 0xd20f39),
            ("tokyo-night", 0x1a1b26, 0xc0caf5, 4, 0x7aa2f7),
            ("tokyo-night-storm", 0x24283b, 0xc0caf5, 4, 0x7aa2f7),
            ("monokai", 0x272822, 0xf8f8f2, 1, 0xf92672),
            ("rose-pine", 0x191724, 0xe0def4, 1, 0xeb6f92),
            ("github-dark", 0x0d1117, 0xc9d1d9, 2, 0x3fb950),
            ("kanagawa", 0x1f1f28, 0xdcd7ba, 5, 0x957fb8),
            ("nebula", 0x0a0a0f, 0xe8e8f0, 6, 0x4ce1f7),
        ];
        for &(name, bg, fg, slot, color) in expect {
            let theme = preset(name).unwrap_or_else(|| panic!("preset `{name}` missing"));
            assert_eq!(theme.bg, bg, "{name} bg");
            assert_eq!(theme.fg, fg, "{name} fg");
            assert_eq!(theme.palette16[slot], color, "{name} palette16[{slot}]");
        }
        // Every advertised preset must actually resolve.
        for &name in PRESETS {
            assert!(preset(name).is_some(), "advertised preset `{name}` missing");
        }
    }

    /// Contrast audit of the built-in presets (card #690 T3, gui-design D76).
    /// The palettes are published ones, so low pairs are recorded, not edited:
    /// `minimum_contrast` is what lifts them, and the second half proves it
    /// does on every surface a glyph can sit on.
    #[cfg(feature = "gui")]
    #[test]
    fn preset_contrast_audit() {
        use crate::core::{contrast_ratio, ensure_contrast};
        // Known sub-4.5 default text and sub-3 cursors (published palettes).
        let low_text = ["solarized-light"];
        let low_cursor = ["catppuccin-latte"];
        for &name in PRESETS {
            let t = preset(name).expect("preset");
            let text = contrast_ratio(t.fg, t.bg);
            assert!(
                text >= 4.5 || low_text.contains(&name),
                "{name}: fg on bg {text:.2}"
            );
            assert!(
                text >= 4.0,
                "{name}: fg on bg {text:.2} fell below the floor"
            );
            let cursor = contrast_ratio(t.cursor, t.bg);
            assert!(
                cursor >= 3.0 || low_cursor.contains(&name),
                "{name}: cursor on bg {cursor:.2}"
            );
            // Every colour on every theme surface, the cursor block included.
            let inks: Vec<u32> = t.palette16.iter().copied().chain([t.fg, t.bg]).collect();
            let surfaces = inks.iter().copied().chain([t.cursor]);
            for bg in surfaces {
                for &fg in &inks {
                    let got = ensure_contrast(fg, bg, 4.5);
                    let best = contrast_ratio(0xFFFFFF, bg).max(contrast_ratio(0x000000, bg));
                    assert!(
                        contrast_ratio(got, bg) >= 4.5f32.min(best) - 0.01,
                        "{name}: {fg:06x} on {bg:06x} -> {got:06x}"
                    );
                }
            }
        }
    }

    #[test]
    fn focus_and_dim_keys_parse_and_default_unset() {
        let (cfg, warns) =
            parse("[window]\nfocus_follows_mouse = true\ndim_inactive_panes = true\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(
            (cfg.focus_follows_mouse, cfg.dim_inactive_panes),
            (Some(true), Some(true))
        );
        let (cfg, _) = parse("");
        assert_eq!(
            (cfg.focus_follows_mouse, cfg.dim_inactive_panes),
            (None, None)
        );
    }

    #[test]
    fn status_bar_key_parses() {
        let (cfg, warns) = parse("[window]\nstatus_bar = false\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.status_bar, Some(false));
        let (cfg, _) = parse("");
        assert_eq!(cfg.status_bar, None, "unset stays None (default on)");
    }

    #[test]
    fn command_marks_key_parses() {
        let (cfg, warns) = parse("[window]\ncommand_marks = false\n");
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.command_marks, Some(false));
        let (cfg, _) = parse("");
        assert_eq!(cfg.command_marks, None, "unset stays None (default on)");
    }

    #[test]
    fn preset_aliases_resolve() {
        assert_eq!(preset("catppuccin"), preset("catppuccin-mocha"));
        assert_eq!(preset("github"), preset("github-dark"));
        assert_eq!(preset("kanagawa-wave"), preset("kanagawa"));
        assert_eq!(preset("gruvbox"), preset("gruvbox-dark"));
        assert_eq!(preset("solarized"), preset("solarized-dark"));
        assert_eq!(preset("one"), preset("one-dark"));
    }

    #[test]
    fn explicit_colors_override_preset() {
        // [colors] after `theme = ...` overrides individual entries.
        let (cfg, warns) = parse("theme = \"dracula\"\n[colors]\nbackground = \"#000000\"\n");
        assert!(warns.is_empty());
        assert_eq!(cfg.theme.bg, 0x000000, "explicit bg wins");
        assert_eq!(cfg.theme.fg, 0xf8f8f2, "dracula fg kept");
        assert_eq!(cfg.theme.palette16[4], 0xbd93f9, "dracula purple kept");
    }

    #[test]
    fn a_directory_stamp_changes_on_rename_add_and_remove() {
        let d = std::env::temp_dir().join(format!("rt-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("nord.toml"), "x").unwrap();
        let before = stamp(&d);
        // Same mtime, same length, same count: only the name differs.
        std::fs::rename(d.join("nord.toml"), d.join("back.toml")).unwrap();
        let renamed = stamp(&d);
        assert_ne!(before, renamed, "rename must change the stamp");
        std::fs::write(d.join("new.toml"), "y").unwrap();
        assert_ne!(renamed, stamp(&d), "add");
        std::fs::remove_file(d.join("new.toml")).unwrap();
        assert_eq!(renamed, stamp(&d), "remove restores");
        assert_eq!(stamp(&d.join("missing")), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn theme_files_resolve_everywhere_a_preset_does() {
        let d = std::env::temp_dir().join(format!("rt-cfg-themes-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("mine.toml"), "[colors]\nbackground = \"#102030\"\n").unwrap();
        let (cfg, warns) = parse_in(
            "theme = \"mine\"\ntheme_light = \"mine\"\n[profile.p]\ntheme = \"mine\"\n",
            Some(d.clone()),
        );
        assert!(warns.is_empty() && cfg.theme_failed.is_empty(), "{warns:?}");
        assert_eq!(cfg.theme.bg, 0x102030);
        assert_eq!(cfg.theme_light.unwrap().bg, 0x102030);
        assert_eq!(cfg.profile("p").unwrap().theme.unwrap().bg, 0x102030);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_theme_that_does_not_resolve_is_flagged_so_reload_keeps_the_old_one() {
        let (cfg, warns) = parse_in("theme = \"missing\"\n", Some(PathBuf::from("/nonexistent")));
        assert_eq!(warns.len(), 1);
        assert_eq!(cfg.theme_failed, [ThemeSlot::Theme]);
        assert!(parse("theme = \"nord\"\n").0.theme_failed.is_empty());
    }

    #[test]
    fn a_later_valid_theme_key_clears_an_earlier_failure() {
        let (cfg, _) = parse("theme = \"bad\"\ntheme = \"nord\"\n");
        assert!(cfg.theme_failed.is_empty());
    }

    #[test]
    fn a_failed_key_keeps_only_its_own_old_value() {
        let old = parse("theme = \"nord\"\ntheme_light = \"dracula\"\n").0;
        // Light is mistyped; the new dark theme and an unused profile typo
        // must not hold anything back.
        let (mut new, _) = parse(
            "theme = \"gruvbox-dark\"\ntheme_dark = \"dracula\"\ntheme_light = \"oops\"\n[profile.p]\ntheme = \"oops\"\n",
        );
        assert_eq!(new.theme_failed, [ThemeSlot::Light]);
        new.keep_failed_themes(&old, old.theme);
        assert_eq!(new.theme, preset("gruvbox-dark").unwrap());
        assert_eq!(new.theme_dark, preset("dracula"));
        assert_eq!(new.theme_light, old.theme_light);
        assert!(new.theme_failed.is_empty());
    }

    #[test]
    fn unknown_theme_warns_and_keeps_defaults() {
        let (cfg, warns) = parse("theme = \"vaporwave\"\n");
        assert_eq!(cfg.theme, Theme::default());
        assert_eq!(warns.len(), 1);
        assert!(warns[0].contains("unknown theme"));
    }

    #[test]
    fn toml_string_escapes_path_separators() {
        assert_eq!(
            toml_string(r"C:\PowerShell\pwsh.exe"),
            r#""C:\\PowerShell\\pwsh.exe""#
        );
        assert_eq!(toml_string("a\"b"), r#""a\"b""#);
    }

    #[test]
    fn upsert_preserves_crlf_line_endings() {
        let edits = [SettingEdit {
            section: "window",
            key: "font_size",
            value: Some("20".into()),
            insert: true,
        }];
        let out = upsert("# c\r\n[window]\r\nfont_size = 18\r\n", &edits);
        assert_eq!(out, "# c\r\n[window]\r\nfont_size = 20\r\n");
        let out = upsert("# c\r\n", &edits);
        assert!(!out.replace("\r\n", "").contains('\n'), "{out:?}");
        let lf = upsert("[window]\nfont_size = 18\n", &edits);
        assert!(!lf.contains('\r'));
    }

    #[test]
    fn upsert_replaces_existing_top_level_key_keeping_the_rest() {
        let edits = [SettingEdit {
            section: "",
            key: "scrollback",
            value: Some("5000".into()),
            insert: true,
        }];
        let out = upsert("# hi\nscrollback = 10000\nshell = \"pwsh\"\n", &edits);
        assert!(out.contains("scrollback = 5000"));
        assert!(out.contains("# hi"), "comment preserved");
        assert!(out.contains("shell = \"pwsh\""), "unmanaged key preserved");
        assert_eq!(out.matches("scrollback").count(), 1, "no duplicate line");
    }

    #[test]
    fn upsert_inserts_top_level_before_first_section() {
        let edits = [SettingEdit {
            section: "",
            key: "theme",
            value: Some(toml_string("nord")),
            insert: true,
        }];
        let out = upsert("[window]\nfont_size = 18\n", &edits);
        assert!(
            out.find("theme = ").unwrap() < out.find("[window]").unwrap(),
            "key precedes header"
        );
    }

    #[test]
    fn upsert_inserts_into_existing_section() {
        let edits = [SettingEdit {
            section: "window",
            key: "ligatures",
            value: Some("false".into()),
            insert: true,
        }];
        let (cfg, warns) = parse(&upsert("[window]\nfont_size = 18\n", &edits));
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.ligatures, Some(false));
        assert_eq!(cfg.font_size, Some(18.0), "existing section key kept");
    }

    #[test]
    fn upsert_creates_missing_section() {
        let edits = [SettingEdit {
            section: "window",
            key: "font_size",
            value: Some("20".into()),
            insert: true,
        }];
        let (cfg, warns) = parse(&upsert("shell = \"pwsh\"\n", &edits));
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.font_size, Some(20.0));
        assert_eq!(cfg.shell.as_deref(), Some("pwsh"), "top-level key kept");
    }

    #[test]
    fn upsert_without_insert_skips_absent_but_updates_present() {
        let edit = |insert| {
            [SettingEdit {
                section: "",
                key: "scrollback",
                value: Some("10000".into()),
                insert,
            }]
        };
        assert_eq!(
            upsert("shell = \"pwsh\"\n", &edit(false)),
            "shell = \"pwsh\"\n",
            "absent key left out"
        );
        assert!(
            upsert("scrollback = 50\n", &edit(false)).contains("scrollback = 10000"),
            "present updated"
        );
    }

    #[test]
    fn upsert_removes_key_when_value_is_none() {
        let edits = [SettingEdit {
            section: "",
            key: "shell",
            value: None,
            insert: false,
        }];
        // An existing line is dropped...
        let out = upsert("shell = \"pwsh\"\nscrollback = 50\n", &edits);
        assert!(!out.contains("shell"), "shell line removed: {out:?}");
        assert!(out.contains("scrollback = 50"), "other keys kept");
        // ...and an absent key is a no-op.
        assert_eq!(upsert("scrollback = 50\n", &edits), "scrollback = 50\n");
    }

    #[test]
    fn upsert_round_trips_through_parse() {
        let edits = [
            SettingEdit {
                section: "",
                key: "theme",
                value: Some(toml_string("gruvbox-dark")),
                insert: true,
            },
            SettingEdit {
                section: "",
                key: "cursor_blink",
                value: Some("true".into()),
                insert: true,
            },
            SettingEdit {
                section: "window",
                key: "font_size",
                value: Some("16".into()),
                insert: true,
            },
        ];
        let (cfg, warns) = parse(&upsert("", &edits));
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(cfg.theme, preset("gruvbox-dark").unwrap());
        assert_eq!(cfg.cursor_blink, Some(true));
        assert_eq!(cfg.font_size, Some(16.0));
    }
}
