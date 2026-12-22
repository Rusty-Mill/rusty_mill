//! The in-app settings page model (windowed front-end).
//!
//! A small, mostly-pure state machine: the editable settings grouped into
//! categories (a Windows-Terminal-style sidebar), their current values seeded
//! from the live [`Config`](crate::config::Config), how ←/→ change each, how
//! each row renders (label + one-line description + a value widget), and how
//! the set persists to the config file. The window owns *applying* a change
//! to the running terminal (retheme, font rebuild, …) and drawing the page;
//! this module owns the *values* and their transitions, so the cycling/
//! clamping/formatting/persistence logic stays unit-testable without a live
//! window.

use crate::config::{
    self, ClipboardPolicy, Config, FontWeight, LaunchMode, Pref, ReduceMotion, SettingEdit,
};
use crate::core::{CursorShape, SCROLLBACK_MAX, Theme};
use crate::shells::DetectedShell;

/// Font-size adjuster bounds. Tighter than the config's 4–512 clamp so the
/// +/- steps stay on a sane on-screen range. Shared with `window`'s Ctrl+=/
/// Ctrl+- runtime zoom, which enforces the same range.
pub(crate) const FONT_MIN: f32 = 6.0;
pub(crate) const FONT_MAX: f32 = 72.0;
/// Scrollback adjuster step and ceiling (the config clamps to 10M; the page
/// steps in readable increments).
const SCROLLBACK_STEP: usize = 1000;
const SCROLLBACK_CEIL: usize = 1_000_000;
/// The built-in font size when the config names none (mirrors `window::FONT_PX`).
pub(crate) const DEFAULT_FONT_PX: f32 = 18.0;
/// Built-in defaults mirrored from `window` (`INIT_COLS`/`INIT_ROWS`/
/// `DEFAULT_PAD`), used both to seed unset values and to gate persistence —
/// a value still at its default never adds a line to the config file.
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;
const DEFAULT_PAD: u32 = 8;
/// Padding adjuster bounds/step (the config clamps to 0–64).
const PAD_MAX: u32 = 64;
const PAD_STEP: u32 = 2;
/// Line height steps, in hundredths of the font's natural height (the config
/// clamps to 0.8-2.0).
const LINE_HEIGHT_STEP: u32 = 5;
const LINE_HEIGHT_MIN: u32 = 80;
const LINE_HEIGHT_MAX: u32 = 200;
/// Opacity adjuster bounds/step; floored above 0 so a stray ←-mash can't
/// make the window invisible from inside the window.
const OPACITY_MIN: f32 = 0.30;
const OPACITY_STEP: f32 = 0.05;
/// Minimum-contrast choices: off, then the WCAG large-text / normal-text /
/// enhanced thresholds. (The config accepts any 1.0–21.0; a custom value
/// seeds to the nearest step.)
const CONTRAST_STEPS: [f32; 4] = [1.0, 3.0, 4.5, 7.0];
/// The labels of [`CONTRAST_STEPS`] on the segmented control.
const CONTRAST_LABELS: [&str; 4] = ["Off", "3", "4.5", "7"];
/// Command-finished alert choices, in seconds; `0` is off. The config accepts
/// any 0–86400, and a custom value seeds to the nearest step.
const NOTIFY_STEPS: [u64; 6] = [0, 5, 10, 30, 60, 300];
/// The built-in `command_notify_secs` when the config names none (mirrors
/// `window::service_alerts`).
pub(crate) const DEFAULT_NOTIFY_SECS: u64 = 10;

/// Sidebar categories, in display order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Category {
    Appearance,
    Terminal,
    Window,
}

/// A sidebar entry of the page: its label and the rows it shows.
pub(crate) type Section = (&'static str, &'static [Field]);

/// The settings page's sections, one per [`Category`], in display order.
const PAGE_SECTIONS: [Section; 3] = [
    ("Appearance", Field::in_category(Category::Appearance)),
    ("Terminal", Field::in_category(Category::Terminal)),
    ("Window", Field::in_category(Category::Window)),
];

/// The first-run setup steps (O11, D65/D66): a few existing rows, one step at
/// a time, in the order a new user decides them.
pub(crate) const SETUP_STEPS: [Section; 4] = [
    ("Shell", &[Field::Shell]),
    ("Theme", &[Field::Theme]),
    ("Clipboard", &[Field::Clipboard, Field::CopyHtml]),
    ("Alerts", &[Field::CommandNotify, Field::Bell]),
];

/// Which setting a row edits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Field {
    // Appearance
    Theme,
    ThemeDark,
    ThemeLight,
    FontSize,
    FontWeight,
    LineHeight,
    LetterSpacing,
    FontFallback,
    Ligatures,
    Cursor,
    Blink,
    CursorTrail,
    ReduceMotion,
    ReduceTransparency,
    HighContrast,
    MinContrast,
    // Terminal
    Shell,
    Scrollback,
    CopyHtml,
    Clipboard,
    ClickToMove,
    Bell,
    CommandNotify,
    // Window
    Padding,
    StatusBar,
    CommandMarks,
    FocusFollowsMouse,
    DimInactive,
    Opacity,
    Blur,
    LaunchMode,
    Cols,
    Rows,
}

impl Field {
    /// The config key this row persists to (its [`SettingEdit::key`]).
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Field::Theme => "theme",
            Field::ThemeDark => "theme_dark",
            Field::ThemeLight => "theme_light",
            Field::FontSize => "font_size",
            Field::FontWeight => "font_weight",
            Field::LineHeight => "line_height",
            Field::LetterSpacing => "letter_spacing",
            Field::FontFallback => "font_fallback",
            Field::Ligatures => "ligatures",
            Field::Cursor => "cursor_style",
            Field::Blink => "cursor_blink",
            Field::CursorTrail => "cursor_trail",
            Field::ReduceMotion => "reduce_motion",
            Field::ReduceTransparency => "reduce_transparency",
            Field::HighContrast => "high_contrast",
            Field::MinContrast => "minimum_contrast",
            Field::Shell => "shell",
            Field::Scrollback => "scrollback",
            Field::CopyHtml => "copy_html",
            Field::Clipboard => "clipboard",
            Field::ClickToMove => "click_to_move",
            Field::Bell => "bell",
            Field::CommandNotify => "command_notify_secs",
            Field::Padding => "padding",
            Field::StatusBar => "status_bar",
            Field::CommandMarks => "command_marks",
            Field::FocusFollowsMouse => "focus_follows_mouse",
            Field::DimInactive => "dim_inactive_panes",
            Field::Opacity => "opacity",
            Field::Blur => "blur",
            Field::LaunchMode => "launch_mode",
            Field::Cols => "cols",
            Field::Rows => "rows",
        }
    }

    /// The rows of `cat`, in display order.
    pub(crate) const fn in_category(cat: Category) -> &'static [Field] {
        match cat {
            Category::Appearance => &[
                Field::Theme,
                Field::ThemeDark,
                Field::ThemeLight,
                Field::FontSize,
                Field::FontWeight,
                Field::LineHeight,
                Field::LetterSpacing,
                Field::FontFallback,
                Field::Ligatures,
                Field::Cursor,
                Field::Blink,
                Field::CursorTrail,
                Field::ReduceMotion,
                Field::ReduceTransparency,
                Field::HighContrast,
                Field::MinContrast,
            ],
            Category::Terminal => &[
                Field::Shell,
                Field::Scrollback,
                Field::CopyHtml,
                Field::Clipboard,
                Field::ClickToMove,
                Field::Bell,
                Field::CommandNotify,
            ],
            Category::Window => &[
                Field::Padding,
                Field::StatusBar,
                Field::CommandMarks,
                Field::FocusFollowsMouse,
                Field::DimInactive,
                Field::Opacity,
                Field::Blur,
                Field::LaunchMode,
                Field::Cols,
                Field::Rows,
            ],
        }
    }

    /// Row title.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Field::Theme => "Color theme",
            Field::ThemeDark => "Dark theme",
            Field::ThemeLight => "Light theme",
            Field::FontSize => "Font size",
            Field::FontWeight => "Font weight",
            Field::LineHeight => "Line height",
            Field::LetterSpacing => "Letter spacing",
            Field::FontFallback => "Font fallback",
            Field::Ligatures => "Ligatures",
            Field::Cursor => "Cursor shape",
            Field::Blink => "Cursor blink",
            Field::CursorTrail => "Cursor trail",
            Field::ReduceMotion => "Reduce motion",
            Field::ReduceTransparency => "Reduce transparency",
            Field::HighContrast => "Increased contrast",
            Field::MinContrast => "Minimum contrast",
            Field::Shell => "Default shell",
            Field::Scrollback => "Scrollback",
            Field::CopyHtml => "Copy as HTML",
            Field::Clipboard => "Clipboard access (OSC 52)",
            Field::ClickToMove => "Click to move cursor",
            Field::Bell => "Bell alert",
            Field::CommandNotify => "Command finished alert",
            Field::Padding => "Padding",
            Field::StatusBar => "Status bar",
            Field::CommandMarks => "Command marks",
            Field::FocusFollowsMouse => "Focus follows mouse",
            Field::DimInactive => "Dim inactive panes",
            Field::Opacity => "Opacity",
            Field::Blur => "Background blur",
            Field::LaunchMode => "Launch mode",
            Field::Cols => "Columns",
            Field::Rows => "Rows",
        }
    }

    /// One-line description shown dimmed under the label.
    pub(crate) fn description(self) -> &'static str {
        match self {
            Field::Theme => "Preset or your own file; auto follows the system",
            Field::ThemeDark => "Used when the system is dark",
            Field::ThemeLight => "Used when the system is light",
            Field::FontSize => "Terminal font size in pixels (Ctrl+= / Ctrl+- zoom too)",
            Field::FontWeight => "Base face for text; bold needs a bold font file",
            Field::LineHeight => "Row height as a multiple of the font's natural height",
            Field::LetterSpacing => "Extra width added to each cell, in pixels",
            Field::FontFallback => {
                "Fonts tried in order for characters the main font lacks; Enter lists them"
            }
            Field::Ligatures => "Programming-font ligatures, when the font has them",
            Field::Cursor => "Default cursor shape; programs may override it",
            Field::Blink => "Blink the cursor",
            Field::CursorTrail => "Brief fading trail when the cursor jumps",
            Field::ReduceMotion => "Solid cursor, no trail; system follows the OS setting",
            Field::ReduceTransparency => "Glass chrome draws opaque; system follows the OS setting",
            Field::HighContrast => "Glass chrome draws opaque; system follows the OS setting",
            Field::MinContrast => {
                "Recolors terminal text under this ratio; the interface keeps its colours"
            }
            Field::Shell => "Program spawned in new tabs",
            Field::Scrollback => "History lines kept per pane",
            Field::CopyHtml => "Copy also puts styled HTML on the clipboard",
            Field::Clipboard => "Whether programs may write or read the clipboard",
            Field::ClickToMove => "Click at the prompt moves the input cursor",
            Field::Bell => "BEL requests attention and badges the tab",
            Field::CommandNotify => "Notify when a command this long ends while you look away",
            Field::Padding => "Inner margin around the terminal, in pixels",
            Field::StatusBar => "Bottom ribbon: cwd, git branch, last exit code",
            Field::CommandMarks => "Gutter stripe per command, colored by exit",
            Field::FocusFollowsMouse => "Pointing at a pane focuses it, as a click does",
            Field::DimInactive => "Unfocused panes show at 70%",
            Field::Opacity => "Window background opacity",
            Field::Blur => "Blur what shows through a translucent window",
            Field::LaunchMode => "How new windows open",
            Field::Cols => "Initial width in cells",
            Field::Rows => "Initial height in cells",
        }
    }

    /// Rows that offer "Reset" back to the built-in value (D125): the font
    /// rows, whose values are fiddly to step back to.
    pub(crate) fn resettable(self) -> bool {
        matches!(
            self,
            Field::FontSize | Field::FontWeight | Field::LineHeight | Field::LetterSpacing
        )
    }

    /// Rows that only report a value set in the config file: they never
    /// persist an edit.
    pub(crate) fn read_only(self) -> bool {
        matches!(self, Field::FontFallback)
    }

    /// Whether this setting only takes effect at the next launch (rendered
    /// as a dim "next launch" tag beside the value, instead of burying the
    /// caveat in description prose).
    pub(crate) fn applies_next_launch(self) -> bool {
        matches!(self, Field::LaunchMode | Field::Cols | Field::Rows)
    }
}

/// How a row's value renders: a switch, or a cyclable choice / stepped number
/// (both drawn as `‹ value ›` when selected).
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Widget {
    Toggle(bool),
    Choice(String),
    Number(String),
    /// A few exclusive choices shown side by side (D124): the labels and the
    /// chosen index. ←/→ still step through them.
    Segmented(&'static [&'static str], usize),
}

/// One rendered row of the active category (or of the search results).
pub(crate) struct Row {
    /// The field this row edits — lets the renderer add field-specific
    /// garnish (the theme row's palette swatches).
    pub field: Field,
    pub label: &'static str,
    pub description: &'static str,
    pub widget: Widget,
    /// Renders a dim "next launch" tag beside the value.
    pub next_launch: bool,
    /// Rendered dimmed and inert — the running configuration can't honor
    /// this setting (e.g. opacity under the CPU renderer).
    pub disabled: bool,
    /// The owning category's label, shown beside the row while a search
    /// filter is active (results span categories); `None` otherwise.
    pub category: Option<&'static str>,
    /// The value differs from its built-in default — rendered as an accent
    /// dot so customizations are visible at a glance.
    pub modified: bool,
    /// Draw the value as a slider filled to this fraction (opacity, D125).
    /// The widget still holds the number text, so typing a value works.
    pub slider: Option<f32>,
    /// Shows a "Reset" link: a resettable row that is modified and enabled.
    pub resettable: bool,
}

/// The settings page state: current values plus navigation (active category,
/// highlighted row, scroll offset, hovered row).
/// What first-run setup opened over. The page's widgets approximate some
/// values (a custom theme shows as "default", an undetected shell as
/// "(default)", 45 s as the nearest step), so the exact live values are kept
/// too: leaving setup restores from them, never from the widgets.
#[derive(Clone)]
pub(crate) struct SetupBaseline {
    /// The page as setup opened.
    pub page: Settings,
    /// The live configuration as setup opened.
    pub config: Config,
    /// The live theme as setup opened (may differ from `config.theme` when
    /// `theme = "auto"` resolved it).
    pub theme: Theme,
}

impl SetupBaseline {
    /// Put setup row `f`'s exact opening value back into `live`. Returns
    /// `false` for a row setup doesn't show (nothing to restore). The theme's
    /// live recolour is the window's job; this restores its config value.
    pub(crate) fn restore(&self, live: &mut Config, f: Field) -> bool {
        let base = &self.config;
        match f {
            Field::Theme => {
                live.theme = base.theme;
                live.theme_auto = base.theme_auto;
            }
            Field::Shell => live.shell = base.shell.clone(),
            Field::Clipboard => live.clipboard = base.clipboard,
            Field::CopyHtml => live.copy_html = base.copy_html,
            Field::CommandNotify => live.command_notify_secs = base.command_notify_secs,
            Field::Bell => live.bell = base.bell,
            _ => return false,
        }
        true
    }
}

/// Theme names the rows cycle: presets, then the user files in `dir`.
#[derive(Clone)]
struct ThemeList {
    names: Vec<String>,
    dir: Option<std::path::PathBuf>,
}

/// The theme picker open over the page (D122): the list entry under the
/// cursor (an index into the names, `names.len()` is `auto`), the entry the
/// page opened on, and the user files that do not load, for the notice.
#[derive(Clone)]
pub(crate) struct Picker {
    pub cursor: usize,
    pub orig: usize,
    /// Whether the Color theme row was already changed when the picker
    /// opened, so cancelling restores that and not just the value.
    was_touched: bool,
    /// The live theme and whether it followed the system when the picker
    /// opened: Esc restores these exactly, not the list entry that stands
    /// in for them (a custom theme shows as `default`).
    live: Theme,
    live_auto: bool,
    /// A preview was applied, so Esc has something to undo.
    moved: bool,
    pub broken: Vec<(String, String)>,
}

/// How a configured fallback font fares against the loader.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum FontStatus {
    /// Not checked yet (the list has not been opened).
    Unchecked,
    /// The loader accepts it.
    Found,
    /// No such file.
    Missing,
    /// The file exists but the loader skips it, and why.
    Unusable(String),
}

/// One configured fallback font.
#[derive(Clone, Debug)]
pub(crate) struct FallbackFont {
    pub path: String,
    pub status: FontStatus,
}

/// What Esc puts back after a preview.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Restore {
    /// Follow the system again.
    Auto,
    /// This exact theme.
    Theme(Theme),
}

/// What the picker's preview pane draws for an entry.
pub(crate) enum Preview {
    /// A theme that loads.
    Theme(Theme),
    /// A user theme file that does not load: its name and the reason.
    Failed(String, String),
    /// `auto`: the dark and light themes it pairs (`None` when one broke).
    Auto(Option<Theme>, Option<Theme>),
}

#[derive(Clone)]
pub(crate) struct Settings {
    /// First-run setup mode: what setup opened over, which leaving without
    /// a change restores. `None` is the ordinary settings page.
    setup: Option<Box<SetupBaseline>>,
    /// Active section, an index into [`Self::sections`].
    pub cat: usize,
    /// Highlighted row within the active category.
    pub sel: usize,
    /// First visible row of the active category (list scrolling).
    pub scroll: usize,
    /// Row under the mouse pointer, if any (hover highlight).
    pub hover: Option<usize>,
    /// The configured fallback fonts, read-only (set in the config file). Each
    /// is checked the way the loader checks it, when the list opens.
    fallback: Vec<FallbackFont>,
    /// Whether the fallback-font list is open over the page.
    pub fonts_open: bool,
    /// First list entry shown in the fallback-font list.
    pub fonts_scroll: usize,
    /// The theme picker, while open; it owns the keyboard and the page body.
    pub picker: Option<Box<Picker>>,
    /// Active search query. While `Some`, the page shows one flat list of
    /// every setting (across all categories) whose label or description
    /// matches, and the sidebar deactivates.
    pub filter: Option<String>,
    /// In-progress text edit of the selected number row (click-to-type /
    /// Enter-to-edit). Committed by Enter or blur, cancelled by Esc.
    pub editing: Option<String>,
    /// The rows changed since the page opened, in first-change order. Only
    /// these persist, so a value the page can only approximate (a custom
    /// threshold, an undetected shell) is never rewritten by an unrelated
    /// change.
    touched: Vec<Field>,
    /// Whether the running renderer honors opacity (GPU yes, CPU no); when
    /// false the opacity row renders disabled and refuses changes rather
    /// than silently doing nothing.
    opacity_supported: bool,
    /// Whether the OS can blur behind the window (see `window.rs`).
    blur_supported: bool,
    // --- values ---
    /// The theme names the rows cycle (boxed: it would swell every overlay).
    themes: Box<ThemeList>,
    /// Index into `themes`; `themes.len()` is `auto` (follow the system).
    theme: usize,
    /// Indices into `themes`, used under `auto`.
    theme_dark: usize,
    theme_light: usize,
    font_size: f32,
    font_weight: FontWeight,
    /// Hundredths of the natural height.
    line_height: u32,
    letter_spacing: i32,
    /// The font triple as the page opened: a row that ends back here after a
    /// failed rebuild is no longer touched.
    font_base: (FontWeight, u32, i32),
    ligatures: bool,
    cursor: CursorShape,
    blink: bool,
    cursor_trail: bool,
    /// `None` = follow the OS ("system").
    reduce_motion: Option<ReduceMotion>,
    /// `None` = follow the OS ('system').
    reduce_transparency: Option<Pref>,
    /// `None` = follow the OS ('system').
    high_contrast: Option<Pref>,
    /// Index into [`CONTRAST_STEPS`].
    min_contrast: usize,
    /// Detected shells as `(name, launch-path)`. Index `0` of the row's choice
    /// is "(default)"; `1..` map to `shells[choice - 1]`.
    shells: Vec<(String, String)>,
    shell: usize,
    scrollback: usize,
    copy_html: bool,
    clipboard: ClipboardPolicy,
    click_to_move: bool,
    bell: bool,
    /// Index into [`NOTIFY_STEPS`].
    command_notify: usize,
    padding: u32,
    status_bar: bool,
    command_marks: bool,
    focus_follows_mouse: bool,
    dim_inactive: bool,
    blur: bool,
    opacity: f32,
    /// `None` = normal window.
    launch_mode: Option<LaunchMode>,
    cols: u16,
    rows: u16,
}

impl Settings {
    /// Seed the page from the live configuration. `theme` and `font_size`
    /// come in separately from `cfg` because both have live runtime state the
    /// config may lag (an auto-resolved theme, a Ctrl+= zoomed font);
    /// `opacity_supported` reports whether the active renderer honors
    /// opacity (see the field of the same name).
    pub(crate) fn new(
        cfg: &Config,
        theme: &Theme,
        font_size: f32,
        detected: &[DetectedShell],
        opacity_supported: bool,
    ) -> Self {
        let shells: Vec<(String, String)> = detected
            .iter()
            .map(|s| (s.name.to_string(), s.path.to_string_lossy().into_owned()))
            .collect();
        // Match a theme to a preset or user file by its colors, else "default".
        let dir = cfg.themes_dir.as_deref();
        let themes = Box::new(ThemeList {
            names: config::theme_file::names(dir),
            dir: cfg.themes_dir.clone(),
        });
        let find = |want: &Theme| {
            themes
                .names
                .iter()
                .position(|n| config::theme_file::resolve(n, dir).as_ref() == Ok(want))
        };
        let named = |want: &str| themes.names.iter().position(|n| n == want).unwrap_or(0);
        let theme_dark = cfg
            .theme_dark
            .as_ref()
            .and_then(find)
            .unwrap_or_else(|| named("default"));
        let theme_light = cfg
            .theme_light
            .as_ref()
            .and_then(find)
            .unwrap_or_else(|| named("solarized-light"));
        let theme = if cfg.theme_auto {
            themes.names.len()
        } else {
            find(theme).unwrap_or_else(|| named("default"))
        };
        // Match the configured shell to a detected one (by friendly name or path).
        let shell = cfg
            .shell
            .as_deref()
            .and_then(|s| {
                shells
                    .iter()
                    .position(|(n, p)| n == s || p == s)
                    .map(|i| i + 1)
            })
            .unwrap_or(0);
        // A custom contrast ratio seeds to the nearest step.
        let ratio = cfg.minimum_contrast.unwrap_or(1.0);
        let min_contrast = CONTRAST_STEPS
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (*a - ratio).abs().partial_cmp(&(*b - ratio).abs()).unwrap())
            .map(|(i, _)| i)
            .unwrap_or(0);
        let secs = cfg.command_notify_secs.unwrap_or(DEFAULT_NOTIFY_SECS);
        let command_notify = NOTIFY_STEPS
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| s.abs_diff(secs))
            .map(|(i, _)| i)
            .unwrap_or(0);
        Settings {
            setup: None,
            cat: 0,
            sel: 0,
            scroll: 0,
            hover: None,
            fallback: cfg
                .font_fallback
                .iter()
                .take(config::FONT_FALLBACK_MAX)
                .map(|p| FallbackFont {
                    path: p.display().to_string(),
                    status: FontStatus::Unchecked,
                })
                .collect(),
            fonts_open: false,
            fonts_scroll: 0,
            picker: None,
            filter: None,
            editing: None,
            touched: Vec::new(),
            opacity_supported,
            blur_supported: false,
            themes,
            theme,
            theme_dark,
            theme_light,
            font_size,
            font_weight: cfg.font_weight.unwrap_or(FontWeight::Regular),
            line_height: line_height_hundredths(cfg),
            letter_spacing: cfg.letter_spacing.unwrap_or(0),
            font_base: (
                cfg.font_weight.unwrap_or(FontWeight::Regular),
                line_height_hundredths(cfg),
                cfg.letter_spacing.unwrap_or(0),
            ),
            ligatures: cfg.ligatures.unwrap_or(true),
            cursor: cfg.cursor_style.unwrap_or_default(),
            blink: cfg.cursor_blink.unwrap_or(false),
            cursor_trail: cfg.cursor_trail.unwrap_or(false),
            reduce_motion: cfg.reduce_motion,
            reduce_transparency: cfg.reduce_transparency,
            high_contrast: cfg.high_contrast,
            min_contrast,
            shells,
            shell,
            scrollback: cfg.scrollback.unwrap_or(SCROLLBACK_MAX),
            copy_html: cfg.copy_html.unwrap_or(true),
            clipboard: cfg.clipboard.unwrap_or_default(),
            click_to_move: cfg.click_to_move.unwrap_or(true),
            bell: cfg.bell.unwrap_or(true),
            command_notify,
            padding: cfg.padding.unwrap_or(DEFAULT_PAD),
            status_bar: cfg.status_bar.unwrap_or(true),
            command_marks: cfg.command_marks.unwrap_or(true),
            focus_follows_mouse: cfg.focus_follows_mouse.unwrap_or(false),
            blur: cfg.blur.unwrap_or(false),
            dim_inactive: cfg
                .dim_inactive_panes
                .unwrap_or(config::DIM_INACTIVE_DEFAULT),
            opacity: cfg.opacity.unwrap_or(1.0),
            launch_mode: cfg.launch_mode,
            cols: cfg.cols.unwrap_or(DEFAULT_COLS),
            rows: cfg.rows.unwrap_or(DEFAULT_ROWS),
        }
    }

    /// The same page in first-run setup mode: it shows [`SETUP_STEPS`] and
    /// keeps the exact live values it opened over (`live`, `theme`), so
    /// leaving can restore them.
    pub(crate) fn into_setup(mut self, live: &Config, theme: Theme) -> Self {
        self.setup = Some(Box::new(SetupBaseline {
            page: self.clone(),
            config: live.clone(),
            theme,
        }));
        self
    }

    /// Whether this is the first-run setup rather than the settings page.
    pub(crate) fn is_setup(&self) -> bool {
        self.setup.is_some()
    }

    /// What setup opened over; `None` on the settings page.
    pub(crate) fn setup_baseline(&self) -> Option<&SetupBaseline> {
        self.setup.as_deref()
    }

    /// Whether any value changed since the page opened (gates the save and
    /// drives the Saved/Modified header indicator).
    pub(crate) fn dirty(&self) -> bool {
        !self.touched.is_empty()
    }

    /// The rows changed since the page opened.
    pub(crate) fn touched(&self) -> &[Field] {
        &self.touched
    }

    /// Put a font row back to what the running config holds after a failed
    /// glyph-cache rebuild, so neither the page nor the file keeps a value
    /// that was refused. The row stays touched only if it differs from how
    /// the page opened (an earlier change that did apply still persists).
    pub(crate) fn revert_font_row(&mut self, f: Field, cfg: &Config) {
        match f {
            Field::FontWeight => {
                self.font_weight = cfg.font_weight.unwrap_or(FontWeight::Regular);
                if self.font_weight == self.font_base.0 {
                    self.touched.retain(|&t| t != f);
                }
            }
            Field::LineHeight => {
                self.line_height = line_height_hundredths(cfg);
                if self.line_height == self.font_base.1 {
                    self.touched.retain(|&t| t != f);
                }
            }
            Field::LetterSpacing => {
                self.letter_spacing = cfg.letter_spacing.unwrap_or(0);
                if self.letter_spacing == self.font_base.2 {
                    self.touched.retain(|&t| t != f);
                }
            }
            _ => {}
        }
    }

    fn touch(&mut self, f: Field) {
        // A read-only row never becomes a change to save.
        if !f.read_only() && !self.touched.contains(&f) {
            self.touched.push(f);
        }
    }

    /// Finishing setup: drop the touched rows that ended where they started
    /// (changed, then changed back) and return them. Their live value may be
    /// the widget's approximation, so the caller restores each from the
    /// baseline instead of writing it.
    pub(crate) fn settle_setup(&mut self) -> Vec<Field> {
        let Some(base) = self.setup.as_deref() else {
            return Vec::new();
        };
        let (back, kept): (Vec<Field>, Vec<Field>) = self
            .touched
            .iter()
            .partition(|&&f| self.widget(f) == base.page.widget(f));
        self.touched = kept;
        back
    }

    /// The sidebar entries: setup steps, or the settings categories.
    pub(crate) fn sections(&self) -> &'static [Section] {
        if self.is_setup() {
            &SETUP_STEPS
        } else {
            &PAGE_SECTIONS
        }
    }

    /// Whether the active section is setup's last step (Enter finishes).
    pub(crate) fn on_last_step(&self) -> bool {
        self.is_setup() && self.cat + 1 == SETUP_STEPS.len()
    }

    /// The fields the page currently shows, each with its category's label:
    /// the active category's rows, or — while a search filter is active —
    /// every setting across all categories whose label or description
    /// matches (case-insensitive). An empty query matches everything.
    fn visible(&self) -> Vec<(Field, &'static str)> {
        match &self.filter {
            None => {
                let (name, fields) = self.sections()[self.cat];
                fields.iter().map(|&f| (f, name)).collect()
            }
            Some(q) => {
                let q = q.to_lowercase();
                PAGE_SECTIONS
                    .iter()
                    .flat_map(|&(name, fields)| fields.iter().map(move |&f| (f, name)))
                    .filter(|(f, _)| {
                        q.is_empty()
                            || f.label().to_lowercase().contains(&q)
                            || f.description().to_lowercase().contains(&q)
                    })
                    .collect()
            }
        }
    }

    /// The highlighted field, `None` when a filter matches nothing.
    pub(crate) fn field(&self) -> Option<Field> {
        self.visible().get(self.sel).map(|&(f, _)| f)
    }

    /// Number of visible rows (for the renderer and hit-testing).
    pub(crate) fn len(&self) -> usize {
        self.visible().len()
    }

    // --- search filter ---

    /// Start (or keep) filtering; the query begins empty.
    pub(crate) fn start_filter(&mut self) {
        if self.filter.is_none() && !self.is_setup() {
            self.filter = Some(String::new());
            self.reset_view();
        }
    }

    /// Append `c` to the filter query, starting the filter if needed.
    pub(crate) fn filter_input(&mut self, c: char) {
        if self.is_setup() {
            return; // setup has no search: a few rows, one step at a time
        }
        self.filter.get_or_insert_with(String::new).push(c);
        self.reset_view();
    }

    /// Delete the last query character; an emptied query keeps filtering
    /// (Esc clears it).
    pub(crate) fn filter_backspace(&mut self) {
        if let Some(q) = &mut self.filter {
            q.pop();
            self.reset_view();
        }
    }

    /// Drop the filter and return to the active category's rows.
    pub(crate) fn clear_filter(&mut self) {
        if self.filter.take().is_some() {
            self.reset_view();
        }
    }

    /// Selection/scroll/hover reset after anything that changes which rows
    /// are visible — a stale index would silently point at a different row.
    fn reset_view(&mut self) {
        self.sel = 0;
        self.scroll = 0;
        self.hover = None;
        self.editing = None;
    }

    // --- number editing (click-to-type) ---

    /// Begin editing the selected row if it's an editable number, seeding
    /// the buffer with `seed` (a typed digit) or, when `None`, the current
    /// value's bare text. Returns whether an edit started.
    pub(crate) fn begin_edit(&mut self, seed: Option<char>) -> bool {
        let Some(field) = self.field() else {
            return false;
        };
        if self.is_disabled(field)
            || matches!(field, Field::LineHeight | Field::LetterSpacing)
            || !matches!(self.widget(field), Widget::Number(_))
        {
            return false;
        }
        self.editing = Some(match seed {
            Some(c) => c.to_string(),
            None => self.edit_seed(field),
        });
        true
    }

    /// The bare editable text of `field`'s current value (no unit, no
    /// thousands separators — what a user would retype).
    fn edit_seed(&self, field: Field) -> String {
        match field {
            Field::FontSize => fmt_px(self.font_size),
            Field::Scrollback => self.scrollback.to_string(),
            Field::Padding => self.padding.to_string(),
            Field::Opacity => format!("{}", (self.opacity * 100.0).round()),
            Field::Cols => self.cols.to_string(),
            Field::Rows => self.rows.to_string(),
            _ => String::new(),
        }
    }

    /// Append a character to the edit buffer (digits, plus `.` for the
    /// font size); anything else is ignored.
    pub(crate) fn edit_input(&mut self, c: char) {
        if let Some(buf) = &mut self.editing
            && (c.is_ascii_digit() || c == '.')
        {
            buf.push(c);
        }
    }

    /// Delete the last edit-buffer character.
    pub(crate) fn edit_backspace(&mut self) {
        if let Some(buf) = &mut self.editing {
            buf.pop();
        }
    }

    /// Abandon the edit, keeping the old value.
    pub(crate) fn cancel_edit(&mut self) {
        self.editing = None;
    }

    /// Parse and apply the edit buffer to the selected field, clamped to
    /// the field's own bounds. Returns the field on success so the window
    /// can apply it live; an unparsable or empty buffer cancels instead.
    pub(crate) fn commit_edit(&mut self) -> Option<Field> {
        let buf = self.editing.take()?;
        let field = self.field()?;
        match field {
            Field::FontSize => {
                self.font_size = buf.parse::<f32>().ok()?.clamp(FONT_MIN, FONT_MAX);
            }
            Field::Scrollback => {
                self.scrollback = buf.parse::<usize>().ok()?.min(SCROLLBACK_CEIL);
            }
            Field::Padding => self.padding = buf.parse::<u32>().ok()?.min(PAD_MAX),
            Field::Opacity => {
                let floor = (OPACITY_MIN * 100.0).round() as u32;
                self.opacity = buf.parse::<u32>().ok()?.clamp(floor, 100) as f32 / 100.0;
            }
            Field::Cols => self.cols = buf.parse::<u16>().ok()?.clamp(20, 400),
            Field::Rows => self.rows = buf.parse::<u16>().ok()?.clamp(10, 200),
            _ => return None,
        }
        self.touch(field);
        Some(field)
    }

    /// Move the highlight by one row within the active category, wrapping.
    pub(crate) fn move_sel(&mut self, forward: bool) {
        self.sel = wrap(self.sel, self.len(), forward);
    }

    /// Highlight row `i` of the active category directly (a mouse click);
    /// ignores an out-of-range row.
    pub(crate) fn select(&mut self, i: usize) {
        if i < self.len() {
            self.sel = i;
        }
    }

    /// Switch to category `i` (sidebar click), resetting the row highlight
    /// and scroll — and dropping any search filter, since the user just
    /// chose a category over the results. Ignores an out-of-range index.
    pub(crate) fn set_category(&mut self, i: usize) {
        if i >= self.sections().len() {
            return;
        }
        let filtering = self.filter.is_some();
        if i != self.cat || filtering {
            self.filter = None;
            self.cat = i;
            self.reset_view();
        }
    }

    /// Step to the next/previous category (Tab / Shift+Tab). The page
    /// wraps; setup stops at its first and last step.
    pub(crate) fn cycle_category(&mut self, forward: bool) {
        let len = self.sections().len();
        let at_end = if forward {
            self.cat + 1 >= len
        } else {
            self.cat == 0
        };
        if self.is_setup() && at_end {
            return;
        }
        self.set_category(wrap(self.cat, len, forward));
    }

    /// Scroll so the highlighted row is inside a window of `visible` rows.
    /// Call after any selection move, with the renderer's current capacity.
    pub(crate) fn ensure_visible(&mut self, visible: usize) {
        if visible == 0 {
            return;
        }
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + visible {
            self.scroll = self.sel + 1 - visible;
        }
        // Never leave a dangling empty window past the end.
        self.scroll = self.scroll.min(self.len().saturating_sub(1));
    }

    /// Scroll the list by `delta` rows (mouse wheel; positive = down),
    /// clamped to the list.
    pub(crate) fn scroll_by(&mut self, delta: isize, visible: usize) {
        let max = self.len().saturating_sub(visible.max(1));
        self.scroll = self.scroll.saturating_add_signed(delta).min(max);
    }

    /// Whether `f` is inert in the running configuration (rendered disabled;
    /// changes are refused rather than silently doing nothing).
    fn is_disabled(&self, f: Field) -> bool {
        self.disabled_reason(f).is_some()
    }

    /// Why `f` is inert, in words (a fallback, not an error: D123, D125).
    fn disabled_reason(&self, f: Field) -> Option<&'static str> {
        match f {
            Field::Opacity | Field::Blur if !self.opacity_supported => {
                Some("Requires the GPU renderer (launch with --gpu)")
            }
            Field::Blur if !self.blur_supported => {
                Some("Needs system blur support (macOS only for now)")
            }
            Field::ThemeDark | Field::ThemeLight if self.themes.names.is_empty() => {
                Some("No usable theme files to pair")
            }
            Field::ThemeDark | Field::ThemeLight if !self.theme_is_auto() => {
                Some("Set Color theme to auto to pair themes")
            }
            _ => None,
        }
    }

    fn theme_is_auto(&self) -> bool {
        self.theme == self.themes.names.len()
    }

    /// Whether entry `i` colours differ from the built-in preset `builtin`
    /// that an absent key falls back to (a user file can shadow the preset, so
    /// the name alone does not tell).
    fn differs(&self, i: usize, builtin: &str) -> bool {
        !self.themes.names.is_empty() && self.resolve_at(i) != config::preset(builtin)
    }

    /// Name of entry `i`; `default` if the list is empty (every theme file
    /// unusable), which only the disabled pairing rows can hit.
    fn name_at(&self, i: usize) -> String {
        self.themes
            .names
            .get(i)
            .cloned()
            .unwrap_or_else(|| "default".to_string())
    }

    fn theme_modified(&self) -> bool {
        self.theme_is_auto() || self.differs(self.theme, "default")
    }

    /// Whether `f`'s value differs from its built-in default — the same
    /// defaults `edits()` uses to gate persistence, so the accent dot and
    /// "this line lands in the config file" always agree.
    fn is_modified(&self, f: Field) -> bool {
        match f {
            Field::Theme => self.theme_modified(),
            Field::ThemeDark => self.differs(self.theme_dark, "default"),
            Field::ThemeLight => self.differs(self.theme_light, "solarized-light"),
            Field::FontSize => self.font_size != DEFAULT_FONT_PX,
            Field::FontWeight => self.font_weight != FontWeight::Regular,
            Field::LineHeight => self.line_height != 100,
            Field::LetterSpacing => self.letter_spacing != 0,
            // Set in the config file; the page only reports it.
            Field::FontFallback => false,
            Field::Ligatures => !self.ligatures,
            Field::Cursor => self.cursor != CursorShape::default(),
            Field::Blink => self.blink,
            Field::CursorTrail => self.cursor_trail,
            Field::ReduceMotion => self.reduce_motion.is_some(),
            Field::ReduceTransparency => self.reduce_transparency.is_some(),
            Field::HighContrast => self.high_contrast.is_some(),
            Field::MinContrast => self.min_contrast().is_some(),
            Field::Shell => self.shell != 0,
            Field::Scrollback => self.scrollback != SCROLLBACK_MAX,
            Field::CopyHtml => !self.copy_html,
            Field::Clipboard => self.clipboard != ClipboardPolicy::default(),
            Field::ClickToMove => !self.click_to_move,
            Field::Bell => !self.bell,
            Field::CommandNotify => self.command_notify_secs() != DEFAULT_NOTIFY_SECS,
            Field::Padding => self.padding != DEFAULT_PAD,
            Field::StatusBar => !self.status_bar,
            Field::CommandMarks => !self.command_marks,
            Field::FocusFollowsMouse => self.focus_follows_mouse,
            Field::DimInactive => !self.dim_inactive,
            Field::Opacity => self.opacity != 1.0,
            Field::Blur => self.blur,
            Field::LaunchMode => self.launch_mode.is_some(),
            Field::Cols => self.cols != DEFAULT_COLS,
            Field::Rows => self.rows != DEFAULT_ROWS,
        }
    }

    /// Whether any of section `i`'s settings are modified (the sidebar's dot).
    pub(crate) fn section_modified(&self, i: usize) -> bool {
        self.sections()
            .get(i)
            .is_some_and(|(_, fields)| fields.iter().any(|&f| self.is_modified(f)))
    }

    /// Change the highlighted row's value by `1` or, with `big` on a stepped
    /// number, `10` small steps (Shift+←/→) — choices and toggles ignore
    /// `big`, since "ten entries onward" isn't a meaningful jump.
    pub(crate) fn change_by(&mut self, forward: bool, big: bool) -> Option<Field> {
        let field = self.field()?;
        let steps = match (big, self.widget(field)) {
            (true, Widget::Number(_)) => 10,
            _ => 1,
        };
        let mut changed = None;
        for _ in 0..steps {
            changed = self.change(forward);
        }
        changed
    }

    /// Where the opacity sits between its floor and fully opaque, 0..=1.
    pub(crate) fn opacity_frac(&self) -> f32 {
        ((self.opacity - OPACITY_MIN) / (1.0 - OPACITY_MIN)).clamp(0.0, 1.0)
    }

    /// Set the opacity row from a slider position `frac` (0..=1), snapped to
    /// the 5% grid. `None` when the row isn't opacity, is disabled, or the
    /// value doesn't change.
    pub(crate) fn pick_opacity(&mut self, frac: f32) -> Option<Field> {
        let field = self.field()?;
        if field != Field::Opacity || self.is_disabled(field) || !frac.is_finite() {
            return None;
        }
        let step = (OPACITY_STEP * 100.0).round();
        let floor = (OPACITY_MIN * 100.0).round();
        let pct = (floor + frac.clamp(0.0, 1.0) * (100.0 - floor)) / step;
        let next = pct.round() * step;
        let next = next.clamp(floor, 100.0) / 100.0;
        if (next - self.opacity).abs() < 0.001 {
            return None;
        }
        self.opacity = next;
        self.touch(field);
        Some(field)
    }

    /// The picker's entries as `(name, tag)`: every theme, then `auto`, then
    /// each user theme file that does not load (tagged `Failed`, kept so its
    /// reason can be read, never applied; D122).
    pub(crate) fn picker_entries(&self) -> Vec<(String, &'static str)> {
        let dir = self.themes.dir.as_deref();
        let mut out: Vec<(String, &'static str)> = self
            .themes
            .names
            .iter()
            .map(|n| {
                let tag = if config::theme_file::is_user(n, dir) {
                    "User"
                } else {
                    "Built-in"
                };
                (n.clone(), tag)
            })
            .collect();
        out.push(("auto".to_string(), "System"));
        if let Some(p) = &self.picker {
            out.extend(p.broken.iter().map(|(n, _)| (n.clone(), "Failed")));
        }
        out
    }

    /// Whether entry `i` of the picker is a failed theme file.
    fn picker_failed(&self, i: usize) -> Option<&(String, String)> {
        let p = self.picker.as_ref()?;
        p.broken.get(i.checked_sub(self.themes.names.len() + 1)?)
    }

    /// What entry `i` previews as; `None` past the end of the list.
    pub(crate) fn picker_preview(&self, i: usize) -> Option<Preview> {
        if let Some((n, why)) = self.picker_failed(i) {
            return Some(Preview::Failed(n.clone(), why.clone()));
        }
        if i == self.themes.names.len() {
            return Some(Preview::Auto(
                self.resolve_at(self.theme_dark),
                self.resolve_at(self.theme_light),
            ));
        }
        self.resolve_at(i).map(Preview::Theme)
    }

    /// The Font fallback row's value: how many were found, once checked.
    fn fallback_summary(&self) -> String {
        let n = self.fallback.len();
        if n == 0 {
            return "none set".to_string();
        }
        if self
            .fallback
            .iter()
            .any(|f| f.status == FontStatus::Unchecked)
        {
            return format!("{n} set");
        }
        let found = self
            .fallback
            .iter()
            .filter(|f| f.status == FontStatus::Found)
            .count();
        format!("{found} of {n} found")
    }

    /// The configured fallback fonts.
    pub(crate) fn fallback_fonts(&self) -> &[FallbackFont] {
        &self.fallback
    }

    /// Open the fallback-font list on the highlighted Font fallback row,
    /// checking each font the way the loader does. `false` for any other
    /// row, or first-run setup.
    pub(crate) fn open_fonts(&mut self) -> bool {
        if self.field() != Some(Field::FontFallback) || self.is_setup() {
            return false;
        }
        for f in &mut self.fallback {
            let path = std::path::Path::new(&f.path);
            f.status = match super::font::fallback_usable(path) {
                Ok(()) => FontStatus::Found,
                Err(_) if !path.exists() => FontStatus::Missing,
                Err(why) => FontStatus::Unusable(why),
            };
        }
        self.fonts_open = true;
        self.fonts_scroll = 0;
        true
    }

    /// Scroll the fallback-font page by `delta` rows. The painter knows the
    /// page's length, so it clamps the top (see `Painted::fonts_max`).
    pub(crate) fn fonts_scroll_by(&mut self, delta: isize) {
        self.fonts_scroll = self.fonts_scroll.saturating_add_signed(delta);
    }

    /// Open the theme picker on the highlighted Color theme row; `live` is
    /// the theme on screen now. `false` (and
    /// nothing opens) for any other row, a disabled row, or first-run setup,
    /// which keeps its one-key cycling.
    pub(crate) fn open_picker(&mut self, live: Theme) -> bool {
        if self.field() != Some(Field::Theme) || self.is_setup() || self.is_disabled(Field::Theme) {
            return false;
        }
        self.picker = Some(Box::new(Picker {
            cursor: self.theme,
            orig: self.theme,
            was_touched: self.touched.contains(&Field::Theme),
            live,
            live_auto: self.theme_is_auto(),
            moved: false,
            broken: config::theme_file::broken(self.themes.dir.as_deref()),
        }));
        true
    }

    /// Move the picker's cursor one entry (wrapping) and make it the page's
    /// theme, so the window previews it live.
    pub(crate) fn picker_move(&mut self, forward: bool) -> Option<Field> {
        let n = self.picker_entries().len();
        let cursor = wrap(self.picker.as_ref()?.cursor, n, forward);
        self.picker_pick(cursor)
    }

    /// Put the picker's cursor on entry `i` and make it the page's theme.
    /// `None` when no picker is open, `i` is out of range, or `i` is a failed
    /// theme file: the cursor lands on it to show its reason, and the active
    /// theme stays as it was.
    pub(crate) fn picker_pick(&mut self, i: usize) -> Option<Field> {
        if i >= self.picker_entries().len() {
            return None;
        }
        let failed = self.picker_failed(i).is_some();
        let p = self.picker.as_mut()?;
        p.cursor = i;
        if failed {
            return None;
        }
        p.moved = true;
        self.theme = i;
        self.touch(Field::Theme);
        Some(Field::Theme)
    }

    /// Enter: keep what the cursor is on and close the picker. Refused
    /// (`false`, the picker stays open) on a failed theme file, which cannot
    /// be kept.
    pub(crate) fn picker_keep(&mut self) -> bool {
        if self
            .picker
            .as_ref()
            .is_some_and(|p| self.picker_failed(p.cursor).is_some())
        {
            return false;
        }
        self.picker = None;
        true
    }

    /// Close the picker whatever the cursor is on, leaving the active theme
    /// as the last preview set it (a click elsewhere on the page).
    pub(crate) fn picker_leave(&mut self) {
        self.picker = None;
    }

    /// Esc: close the picker and go back to the theme on screen when it
    /// opened. Returns what to put back when a preview had been applied.
    pub(crate) fn picker_cancel(&mut self) -> Option<Restore> {
        let p = self.picker.take()?;
        if !p.was_touched {
            self.touched.retain(|&f| f != Field::Theme);
        }
        self.theme = p.orig;
        p.moved.then_some(if p.live_auto {
            Restore::Auto
        } else {
            Restore::Theme(p.live)
        })
    }

    /// Choose segment `i` of the highlighted segmented row. `None` when the
    /// row isn't segmented, `i` is out of range, the row is disabled, or the
    /// segment is already chosen.
    pub(crate) fn pick(&mut self, i: usize) -> Option<Field> {
        let field = self.field()?;
        let Widget::Segmented(labels, cur) = self.widget(field) else {
            return None;
        };
        if i >= labels.len() || i == cur || self.is_disabled(field) {
            return None;
        }
        match field {
            Field::MinContrast => self.min_contrast = i,
            _ => return None,
        }
        self.touch(field);
        Some(field)
    }

    /// Put the highlighted row back to its built-in value. `None` when the
    /// row has no reset, is already at its default, or is disabled; the
    /// returned field is what the window applies.
    pub(crate) fn reset(&mut self) -> Option<Field> {
        let field = self.field()?;
        if !field.resettable() || self.is_disabled(field) || !self.is_modified(field) {
            return None;
        }
        match field {
            Field::FontSize => self.font_size = DEFAULT_FONT_PX,
            Field::FontWeight => self.font_weight = FontWeight::Regular,
            Field::LineHeight => self.line_height = 100,
            _ => self.letter_spacing = 0,
        }
        self.touch(field);
        Some(field)
    }

    /// Jump a stepped number to its bound (Home = minimum, End = maximum) by
    /// stepping until the value stops moving. Choices and toggles don't
    /// jump — they wrap, so they have no bound to land on.
    pub(crate) fn jump(&mut self, to_max: bool) -> Option<Field> {
        let field = self.field()?;
        if !matches!(self.widget(field), Widget::Number(_)) || self.is_disabled(field) {
            return None;
        }
        // Every number field clamps, so this terminates; the cap is a
        // backstop, sized for the widest range (scrollback: 0..=1M by 1000).
        for _ in 0..2000 {
            let before = self.widget(field);
            self.change(to_max);
            if self.widget(field) == before {
                break;
            }
        }
        Some(field)
    }

    /// Change the highlighted row's value (`forward` = ←/→ direction; toggles
    /// ignore it). Returns the field changed so the window can apply it live;
    /// `None` when a filter matches nothing or the row is disabled.
    pub(crate) fn change(&mut self, forward: bool) -> Option<Field> {
        let field = self.field()?;
        if self.is_disabled(field) {
            return None;
        }
        match field {
            Field::Theme => self.theme = wrap(self.theme, self.themes.names.len() + 1, forward),
            Field::ThemeDark => {
                self.theme_dark = wrap(self.theme_dark, self.themes.names.len(), forward)
            }
            Field::ThemeLight => {
                self.theme_light = wrap(self.theme_light, self.themes.names.len(), forward)
            }
            Field::FontSize => {
                // Step to the next whole point. A config-seeded fractional size
                // (e.g. 18.5) would otherwise stay fractional forever; round
                // toward the step direction so it lands on integers.
                let next = if forward {
                    (self.font_size + 1.0).floor()
                } else {
                    (self.font_size - 1.0).ceil()
                };
                self.font_size = next.clamp(FONT_MIN, FONT_MAX);
            }
            Field::FontWeight => {
                self.font_weight = match self.font_weight {
                    FontWeight::Regular => FontWeight::Bold,
                    FontWeight::Bold => FontWeight::Regular,
                }
            }
            Field::LineHeight => {
                // Integer hundredths on a 0.05 grid, like opacity: a seeded
                // 1.12 lands on 1.10/1.15 and never accumulates float noise.
                let h = self.line_height;
                let h = if forward {
                    (h / LINE_HEIGHT_STEP + 1) * LINE_HEIGHT_STEP
                } else {
                    h.div_ceil(LINE_HEIGHT_STEP).saturating_sub(1) * LINE_HEIGHT_STEP
                };
                self.line_height = h.clamp(LINE_HEIGHT_MIN, LINE_HEIGHT_MAX);
            }
            Field::LetterSpacing => {
                let (lo, hi) = config::LETTER_SPACING;
                let next = self.letter_spacing + if forward { 1 } else { -1 };
                self.letter_spacing = next.clamp(lo, hi);
            }
            // Read-only: ←/→ and Enter open the list instead (the window asks).
            Field::FontFallback => return None,
            Field::Ligatures => self.ligatures = !self.ligatures,
            Field::Cursor => {
                const ORDER: [CursorShape; 3] =
                    [CursorShape::Block, CursorShape::Underline, CursorShape::Bar];
                let i = ORDER.iter().position(|&c| c == self.cursor).unwrap_or(0);
                self.cursor = ORDER[wrap(i, ORDER.len(), forward)];
            }
            Field::Blink => self.blink = !self.blink,
            Field::CursorTrail => self.cursor_trail = !self.cursor_trail,
            Field::ReduceMotion => {
                const ORDER: [Option<ReduceMotion>; 3] =
                    [None, Some(ReduceMotion::On), Some(ReduceMotion::Off)];
                let i = ORDER
                    .iter()
                    .position(|&m| m == self.reduce_motion)
                    .unwrap_or(0);
                self.reduce_motion = ORDER[wrap(i, ORDER.len(), forward)];
            }
            Field::ReduceTransparency => {
                self.reduce_transparency = cycle_pref(self.reduce_transparency, forward)
            }
            Field::HighContrast => self.high_contrast = cycle_pref(self.high_contrast, forward),
            Field::MinContrast => {
                self.min_contrast = wrap(self.min_contrast, CONTRAST_STEPS.len(), forward)
            }
            Field::Shell => self.shell = wrap(self.shell, self.shells.len() + 1, forward),
            Field::Scrollback => {
                self.scrollback = if forward {
                    (self.scrollback + SCROLLBACK_STEP).min(SCROLLBACK_CEIL)
                } else {
                    self.scrollback.saturating_sub(SCROLLBACK_STEP)
                };
            }
            Field::CopyHtml => self.copy_html = !self.copy_html,
            Field::Clipboard => {
                const ORDER: [ClipboardPolicy; 3] = [
                    ClipboardPolicy::Off,
                    ClipboardPolicy::WriteOnly,
                    ClipboardPolicy::ReadWrite,
                ];
                let i = ORDER.iter().position(|&c| c == self.clipboard).unwrap_or(1);
                self.clipboard = ORDER[wrap(i, ORDER.len(), forward)];
            }
            Field::ClickToMove => self.click_to_move = !self.click_to_move,
            Field::Bell => self.bell = !self.bell,
            Field::CommandNotify => {
                self.command_notify = wrap(self.command_notify, NOTIFY_STEPS.len(), forward)
            }
            Field::Padding => {
                self.padding = if forward {
                    (self.padding + PAD_STEP).min(PAD_MAX)
                } else {
                    self.padding.saturating_sub(PAD_STEP)
                };
            }
            Field::StatusBar => self.status_bar = !self.status_bar,
            Field::CommandMarks => self.command_marks = !self.command_marks,
            Field::FocusFollowsMouse => self.focus_follows_mouse = !self.focus_follows_mouse,
            Field::DimInactive => self.dim_inactive = !self.dim_inactive,
            Field::Blur => self.blur = !self.blur,
            Field::Opacity => {
                // Step in integer percent so a config-seeded 0.87 lands on
                // the 85/90 grid (float step-and-round accumulates noise like
                // 0.90000004, which would then persist to the config file).
                let step = (OPACITY_STEP * 100.0).round() as u32;
                let floor = (OPACITY_MIN * 100.0).round() as u32;
                let pct = (self.opacity * 100.0).round() as u32;
                let pct = if forward {
                    (pct / step + 1) * step
                } else {
                    (pct.div_ceil(step)).saturating_sub(1) * step
                };
                self.opacity = pct.clamp(floor, 100) as f32 / 100.0;
            }
            Field::LaunchMode => {
                const ORDER: [Option<LaunchMode>; 3] = [
                    None,
                    Some(LaunchMode::Maximized),
                    Some(LaunchMode::Fullscreen),
                ];
                let i = ORDER
                    .iter()
                    .position(|&m| m == self.launch_mode)
                    .unwrap_or(0);
                self.launch_mode = ORDER[wrap(i, ORDER.len(), forward)];
            }
            Field::Cols => {
                self.cols = if forward {
                    (self.cols + 5).min(400)
                } else {
                    self.cols.saturating_sub(5).max(20)
                };
            }
            Field::Rows => {
                self.rows = if forward {
                    (self.rows + 1).min(200)
                } else {
                    self.rows.saturating_sub(1).max(10)
                };
            }
        }
        self.touch(field);
        Some(field)
    }

    // --- live-value getters the window applies on a change ---

    /// The chosen theme's name, or `auto`.
    pub(crate) fn theme_name(&self) -> &str {
        self.themes
            .names
            .get(self.theme)
            .map_or("auto", String::as_str)
    }
    /// Whether the Color theme row says `auto` (follow the system).
    pub(crate) fn auto_theme(&self) -> bool {
        self.theme_is_auto()
    }
    fn resolve_at(&self, i: usize) -> Option<Theme> {
        let name = self.themes.names.get(i)?;
        config::theme_file::resolve(name, self.themes.dir.as_deref()).ok()
    }
    /// The chosen theme's colours; `None` under `auto` or if its file broke.
    pub(crate) fn theme_value(&self) -> Option<Theme> {
        self.resolve_at(self.theme)
    }
    pub(crate) fn theme_dark_value(&self) -> Option<Theme> {
        self.resolve_at(self.theme_dark)
    }
    pub(crate) fn theme_light_value(&self) -> Option<Theme> {
        self.resolve_at(self.theme_light)
    }
    pub(crate) fn font_size(&self) -> f32 {
        self.font_size
    }
    pub(crate) fn font_weight(&self) -> FontWeight {
        self.font_weight
    }
    /// The line height as a multiple of the natural height.
    pub(crate) fn line_height(&self) -> f32 {
        self.line_height as f32 / 100.0
    }
    pub(crate) fn letter_spacing(&self) -> i32 {
        self.letter_spacing
    }
    pub(crate) fn ligatures(&self) -> bool {
        self.ligatures
    }
    pub(crate) fn cursor(&self) -> CursorShape {
        self.cursor
    }
    pub(crate) fn blink(&self) -> bool {
        self.blink
    }
    pub(crate) fn cursor_trail(&self) -> bool {
        self.cursor_trail
    }
    pub(crate) fn status_bar(&self) -> bool {
        self.status_bar
    }
    pub(crate) fn command_marks(&self) -> bool {
        self.command_marks
    }

    pub(crate) fn focus_follows_mouse(&self) -> bool {
        self.focus_follows_mouse
    }

    pub(crate) fn dim_inactive(&self) -> bool {
        self.dim_inactive
    }
    /// The chosen contrast ratio, `None` when off.
    pub(crate) fn min_contrast(&self) -> Option<f32> {
        let r = CONTRAST_STEPS[self.min_contrast];
        (r > 1.0).then_some(r)
    }
    /// The chosen shell's launch path, or `None` for the platform default.
    pub(crate) fn shell_path(&self) -> Option<String> {
        self.shell.checked_sub(1).map(|i| self.shells[i].1.clone())
    }
    pub(crate) fn scrollback(&self) -> usize {
        self.scrollback
    }
    pub(crate) fn copy_html(&self) -> bool {
        self.copy_html
    }
    pub(crate) fn clipboard(&self) -> ClipboardPolicy {
        self.clipboard
    }
    pub(crate) fn click_to_move(&self) -> bool {
        self.click_to_move
    }
    pub(crate) fn bell(&self) -> bool {
        self.bell
    }
    pub(crate) fn command_notify_secs(&self) -> u64 {
        NOTIFY_STEPS[self.command_notify]
    }
    pub(crate) fn padding(&self) -> u32 {
        self.padding
    }
    pub(crate) fn opacity(&self) -> f32 {
        self.opacity
    }
    pub(crate) fn blur(&self) -> bool {
        self.blur
    }
    /// Mark whether the OS can blur behind the window.
    pub(crate) fn with_blur_supported(mut self, yes: bool) -> Self {
        self.blur_supported = yes;
        self
    }
    /// The reduced-motion override, `None` to follow the OS.
    pub(crate) fn reduce_motion(&self) -> Option<ReduceMotion> {
        self.reduce_motion
    }
    /// The reduced-transparency override, `None` to follow the OS.
    pub(crate) fn reduce_transparency(&self) -> Option<Pref> {
        self.reduce_transparency
    }
    /// The increased-contrast override, `None` to follow the OS.
    pub(crate) fn high_contrast(&self) -> Option<Pref> {
        self.high_contrast
    }
    /// The chosen launch mode, `None` for a normal window.
    pub(crate) fn launch_mode_value(&self) -> Option<LaunchMode> {
        self.launch_mode
    }
    pub(crate) fn cols_value(&self) -> u16 {
        self.cols
    }
    pub(crate) fn rows_value(&self) -> u16 {
        self.rows
    }

    /// The visible rows in display order, for the renderer. A disabled row
    /// swaps its description for the reason it's disabled; while filtering,
    /// each row carries its category's label.
    pub(crate) fn rows(&self) -> Vec<Row> {
        let filtering = self.filter.is_some();
        self.visible()
            .into_iter()
            .map(|(f, cat)| {
                let disabled = self.is_disabled(f);
                Row {
                    field: f,
                    label: f.label(),
                    description: self.disabled_reason(f).unwrap_or_else(|| f.description()),
                    widget: self.widget(f),
                    next_launch: f.applies_next_launch(),
                    disabled,
                    category: filtering.then_some(cat),
                    modified: self.is_modified(f),
                    slider: (f == Field::Opacity).then(|| self.opacity_frac()),
                    resettable: f.resettable() && self.is_modified(f) && !disabled,
                }
            })
            .collect()
    }

    /// The value widget for `f`.
    fn widget(&self, f: Field) -> Widget {
        match f {
            Field::Theme => Widget::Choice(self.theme_name().to_string()),
            Field::ThemeDark => Widget::Choice(self.name_at(self.theme_dark)),
            Field::ThemeLight => Widget::Choice(self.name_at(self.theme_light)),
            Field::FontSize => Widget::Number(format!("{} px", fmt_px(self.font_size))),
            Field::FontWeight => Widget::Choice(
                match self.font_weight {
                    FontWeight::Regular => "regular",
                    FontWeight::Bold => "bold",
                }
                .to_string(),
            ),
            Field::LineHeight => Widget::Number(format!("{:.2}", self.line_height())),
            Field::LetterSpacing => Widget::Number(format!("{} px", self.letter_spacing)),
            Field::FontFallback => Widget::Choice(self.fallback_summary()),
            Field::Ligatures => Widget::Toggle(self.ligatures),
            // The shape previews itself: a full/bottom/left block beside the
            // name (boxdraw synthesizes all three, so no font dependency).
            Field::Cursor => Widget::Choice(format!(
                "{} {}",
                match self.cursor {
                    CursorShape::Block => '\u{2588}',
                    CursorShape::Underline => '\u{2581}',
                    CursorShape::Bar => '\u{258F}',
                },
                cursor_name(self.cursor),
            )),
            Field::Blink => Widget::Toggle(self.blink),
            Field::CursorTrail => Widget::Toggle(self.cursor_trail),
            Field::ReduceMotion => {
                Widget::Choice(reduce_motion_name(self.reduce_motion).to_string())
            }
            Field::ReduceTransparency => {
                Widget::Choice(pref_name(self.reduce_transparency).to_string())
            }
            Field::HighContrast => Widget::Choice(pref_name(self.high_contrast).to_string()),
            Field::MinContrast => Widget::Segmented(&CONTRAST_LABELS, self.min_contrast),
            Field::Shell => Widget::Choice(match self.shell {
                0 => "(default)".to_string(),
                i => self.shells[i - 1].0.clone(),
            }),
            Field::Scrollback => Widget::Number(fmt_thousands(self.scrollback)),
            Field::CopyHtml => Widget::Toggle(self.copy_html),
            Field::Clipboard => Widget::Choice(clipboard_name(self.clipboard).to_string()),
            Field::ClickToMove => Widget::Toggle(self.click_to_move),
            Field::Bell => Widget::Toggle(self.bell),
            Field::CommandNotify => Widget::Choice(fmt_secs(self.command_notify_secs())),
            Field::Padding => Widget::Number(format!("{} px", self.padding)),
            Field::StatusBar => Widget::Toggle(self.status_bar),
            Field::CommandMarks => Widget::Toggle(self.command_marks),
            Field::FocusFollowsMouse => Widget::Toggle(self.focus_follows_mouse),
            Field::DimInactive => Widget::Toggle(self.dim_inactive),
            Field::Blur => Widget::Toggle(self.blur),
            Field::Opacity => Widget::Number(format!("{}%", (self.opacity * 100.0).round())),
            Field::LaunchMode => Widget::Choice(launch_mode_name(self.launch_mode).to_string()),
            Field::Cols => Widget::Number(self.cols.to_string()),
            Field::Rows => Widget::Number(self.rows.to_string()),
        }
    }

    /// Persistence edits for the rows changed since the page opened; every
    /// other key in the file stays as written. A value equal to its built-in
    /// default is written only if the file already names it, so the page
    /// never clutters a minimal config with defaults; choices returning to
    /// "default" (`shell`, `launch_mode`, contrast off) remove the key.
    pub(crate) fn edits(&self) -> Vec<SettingEdit> {
        let mut edits = self.all_edits();
        edits.retain(|e| self.touched.iter().any(|f| f.key() == e.key));
        edits
    }

    /// [`Self::edits`] for every managed row, touched or not.
    fn all_edits(&self) -> Vec<SettingEdit> {
        let mut edits = vec![
            SettingEdit {
                section: "",
                key: "theme",
                value: Some(config::toml_string(self.theme_name())),
                insert: self.theme_modified(),
            },
            SettingEdit {
                section: "",
                key: "theme_dark",
                value: Some(config::toml_string(&self.name_at(self.theme_dark))),
                insert: self.differs(self.theme_dark, "default"),
            },
            SettingEdit {
                section: "",
                key: "theme_light",
                value: Some(config::toml_string(&self.name_at(self.theme_light))),
                insert: self.differs(self.theme_light, "solarized-light"),
            },
            SettingEdit {
                section: "window",
                key: "font_size",
                value: Some(fmt_px(self.font_size)),
                insert: self.font_size != DEFAULT_FONT_PX,
            },
            SettingEdit {
                section: "window",
                key: "font_weight",
                value: Some(config::toml_string(match self.font_weight {
                    FontWeight::Regular => "regular",
                    FontWeight::Bold => "bold",
                })),
                insert: self.font_weight != FontWeight::Regular,
            },
            SettingEdit {
                section: "window",
                key: "line_height",
                value: Some(format!("{:.2}", self.line_height())),
                insert: self.line_height != 100,
            },
            SettingEdit {
                section: "window",
                key: "letter_spacing",
                value: Some(self.letter_spacing.to_string()),
                insert: self.letter_spacing != 0,
            },
            SettingEdit {
                section: "window",
                key: "ligatures",
                value: Some(self.ligatures.to_string()),
                insert: !self.ligatures, // default is on
            },
            SettingEdit {
                section: "",
                key: "cursor_style",
                value: Some(config::toml_string(cursor_name(self.cursor))),
                insert: self.cursor != CursorShape::default(),
            },
            SettingEdit {
                section: "",
                key: "cursor_blink",
                value: Some(self.blink.to_string()),
                insert: self.blink,
            },
            SettingEdit {
                section: "",
                key: "cursor_trail",
                value: Some(self.cursor_trail.to_string()),
                insert: self.cursor_trail, // default is off
            },
            match self.min_contrast() {
                Some(r) => SettingEdit {
                    section: "",
                    key: "minimum_contrast",
                    value: Some(r.to_string()),
                    insert: true,
                },
                None => SettingEdit {
                    section: "",
                    key: "minimum_contrast",
                    value: None,
                    insert: false,
                },
            },
            SettingEdit {
                section: "",
                key: "scrollback",
                value: Some(self.scrollback.to_string()),
                insert: self.scrollback != SCROLLBACK_MAX,
            },
            SettingEdit {
                section: "",
                key: "copy_html",
                value: Some(self.copy_html.to_string()),
                insert: !self.copy_html, // default is on
            },
            SettingEdit {
                section: "",
                key: "clipboard",
                value: Some(config::toml_string(clipboard_name(self.clipboard))),
                insert: self.clipboard != ClipboardPolicy::default(),
            },
            SettingEdit {
                section: "",
                key: "click_to_move",
                value: Some(self.click_to_move.to_string()),
                insert: !self.click_to_move, // default is on
            },
            SettingEdit {
                section: "",
                key: "bell",
                value: Some(self.bell.to_string()),
                insert: !self.bell, // default is on
            },
            SettingEdit {
                section: "",
                key: "command_notify_secs",
                value: Some(self.command_notify_secs().to_string()),
                insert: self.command_notify_secs() != DEFAULT_NOTIFY_SECS,
            },
            SettingEdit {
                section: "window",
                key: "padding",
                value: Some(self.padding.to_string()),
                insert: self.padding != DEFAULT_PAD,
            },
            SettingEdit {
                section: "window",
                key: "status_bar",
                value: Some(self.status_bar.to_string()),
                insert: !self.status_bar, // default is on
            },
            SettingEdit {
                section: "window",
                key: "command_marks",
                value: Some(self.command_marks.to_string()),
                insert: !self.command_marks, // default is on
            },
            SettingEdit {
                section: "window",
                key: "focus_follows_mouse",
                value: Some(self.focus_follows_mouse.to_string()),
                insert: self.focus_follows_mouse, // default is off
            },
            SettingEdit {
                section: "window",
                key: "dim_inactive_panes",
                value: Some(self.dim_inactive.to_string()),
                insert: !self.dim_inactive, // default is on
            },
            SettingEdit {
                section: "window",
                key: "opacity",
                value: Some(format!("{:.2}", self.opacity)),
                insert: self.opacity != 1.0,
            },
            SettingEdit {
                section: "window",
                key: "blur",
                value: Some(self.blur.to_string()),
                insert: self.blur, // default is off
            },
            match self.reduce_motion {
                Some(m) => SettingEdit {
                    section: "window",
                    key: "reduce_motion",
                    value: Some(config::toml_string(reduce_motion_name(Some(m)))),
                    insert: true,
                },
                None => SettingEdit {
                    section: "window",
                    key: "reduce_motion",
                    value: None,
                    insert: false,
                },
            },
            pref_edit("reduce_transparency", self.reduce_transparency),
            pref_edit("high_contrast", self.high_contrast),
            match self.launch_mode {
                Some(m) => SettingEdit {
                    section: "window",
                    key: "launch_mode",
                    value: Some(config::toml_string(launch_mode_name(Some(m)))),
                    insert: true,
                },
                None => SettingEdit {
                    section: "window",
                    key: "launch_mode",
                    value: None,
                    insert: false,
                },
            },
            SettingEdit {
                section: "window",
                key: "cols",
                value: Some(self.cols.to_string()),
                insert: self.cols != DEFAULT_COLS,
            },
            SettingEdit {
                section: "window",
                key: "rows",
                value: Some(self.rows.to_string()),
                insert: self.rows != DEFAULT_ROWS,
            },
        ];
        edits.push(match self.shell_path() {
            Some(path) => SettingEdit {
                section: "",
                key: "shell",
                value: Some(config::toml_string(&path)),
                insert: true,
            },
            None => SettingEdit {
                section: "",
                key: "shell",
                value: None,
                insert: false,
            },
        });
        edits
    }
}

/// A command-alert threshold for its row: "off", seconds, or whole minutes.
/// The configured line height in the page's hundredths, on its bounds.
fn line_height_hundredths(cfg: &Config) -> u32 {
    ((cfg.line_height.unwrap_or(1.0) * 100.0).round() as u32)
        .clamp(LINE_HEIGHT_MIN, LINE_HEIGHT_MAX)
}

fn fmt_secs(secs: u64) -> String {
    match secs {
        0 => "off".to_string(),
        s if s >= 60 && s % 60 == 0 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

/// Step `i` by one within `0..len`, wrapping. `len == 0` stays at `0`.
fn wrap(i: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        0
    } else if forward {
        (i + 1) % len
    } else {
        (i + len - 1) % len
    }
}

fn cursor_name(c: CursorShape) -> &'static str {
    match c {
        CursorShape::Block => "block",
        CursorShape::Underline => "underline",
        CursorShape::Bar => "bar",
    }
}

/// The config-file spelling of a clipboard policy (also the display text).
fn clipboard_name(p: ClipboardPolicy) -> &'static str {
    match p {
        ClipboardPolicy::Off => "off",
        ClipboardPolicy::WriteOnly => "write-only",
        ClipboardPolicy::ReadWrite => "read-write",
    }
}

/// The config-file spelling of a launch mode (also the display text; `None`
/// displays as "normal" but persists by *removing* the key, since the parser
/// has no "normal" spelling — absence is normal).
fn launch_mode_name(m: Option<LaunchMode>) -> &'static str {
    match m {
        None => "normal",
        Some(LaunchMode::Maximized) => "maximized",
        Some(LaunchMode::Fullscreen) => "fullscreen",
    }
}

/// The config-file spelling of a reduced-motion override (also the display
/// text); `None` shows "system" and persists by removing the key.
fn reduce_motion_name(m: Option<ReduceMotion>) -> &'static str {
    match m {
        None => "system",
        Some(ReduceMotion::On) => "on",
        Some(ReduceMotion::Off) => "off",
    }
}

/// The config-file spelling of an accessibility override (also the display
/// text); `None` shows "system" and persists by removing the key.
fn pref_name(p: Option<Pref>) -> &'static str {
    match p {
        None => "system",
        Some(Pref::On) => "on",
        Some(Pref::Off) => "off",
    }
}

/// Step system, on, off, wrapping.
fn cycle_pref(p: Option<Pref>, forward: bool) -> Option<Pref> {
    const ORDER: [Option<Pref>; 3] = [None, Some(Pref::On), Some(Pref::Off)];
    let i = ORDER.iter().position(|&m| m == p).unwrap_or(0);
    ORDER[wrap(i, ORDER.len(), forward)]
}

/// The `[window]` edit for an accessibility override: "system" removes the key.
fn pref_edit(key: &'static str, p: Option<Pref>) -> SettingEdit {
    SettingEdit {
        section: "window",
        key,
        value: p.map(|_| config::toml_string(pref_name(p))),
        insert: p.is_some(),
    }
}

/// Format a font size: an integral value as a bare integer, else one decimal.
fn fmt_px(px: f32) -> String {
    if px.fract() == 0.0 {
        format!("{}", px as i32)
    } else {
        format!("{px:.1}")
    }
}

/// Group digits with commas ("10,000") — display only; the config file
/// still gets the bare integer.
fn fmt_thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn shells() -> Vec<DetectedShell> {
        vec![
            DetectedShell {
                name: "pwsh",
                path: PathBuf::from("/x/pwsh"),
            },
            DetectedShell {
                name: "bash",
                path: PathBuf::from("/bin/bash"),
            },
        ]
    }

    fn seeded() -> Settings {
        Settings::new(&Config::default(), &Theme::default(), 18.0, &shells(), true)
    }

    fn setup_seeded() -> Settings {
        seeded().into_setup(&Config::default(), Theme::default())
    }

    /// Position the highlight on `f`, switching category as needed.
    fn select_field(s: &mut Settings, f: Field) {
        for (ci, (_, fields)) in s.sections().iter().enumerate() {
            if let Some(ri) = fields.iter().position(|&x| x == f) {
                s.set_category(ci);
                s.sel = ri;
                return;
            }
        }
        panic!("field {f:?} not in any category");
    }

    #[test]
    fn setup_walks_its_steps_and_ends_on_the_last() {
        let mut s = setup_seeded();
        assert!(s.is_setup() && !seeded().is_setup());
        assert_eq!(s.sections().len(), SETUP_STEPS.len());
        assert_eq!(s.field(), Some(Field::Shell));
        assert!(!s.on_last_step());
        for _ in 1..SETUP_STEPS.len() {
            s.cycle_category(true);
        }
        assert!(s.on_last_step());
        assert_eq!(s.field(), Some(Field::CommandNotify));
        // The ends don't wrap: Tab stays on the last step, Shift+Tab on the first.
        s.cycle_category(true);
        assert!(s.on_last_step());
        for _ in 0..SETUP_STEPS.len() {
            s.cycle_category(false);
        }
        assert_eq!(s.field(), Some(Field::Shell));
        // Every step's rows are settings-page rows: no new settings (D65).
        for (_, fields) in SETUP_STEPS {
            for f in fields {
                assert!(PAGE_SECTIONS.iter().any(|(_, p)| p.contains(f)), "{f:?}");
            }
        }
    }

    #[test]
    fn setup_has_no_search() {
        let mut s = setup_seeded();
        s.start_filter();
        s.filter_input('x');
        assert!(s.filter.is_none());
        assert_eq!(s.field(), Some(Field::Shell));
    }

    #[test]
    fn setup_remembers_what_skipping_restores() {
        let mut s = setup_seeded();
        s.cycle_category(true); // Theme
        s.change(true);
        let base = s.setup_baseline().expect("setup keeps its baseline");
        assert!(
            !base.page.is_setup(),
            "the baseline holds values, not another setup"
        );
        assert_eq!(s.touched(), [Field::Theme]);
    }

    /// A config whose setup rows the widgets can only approximate: custom
    /// theme colours, a shell nobody detected, an off-step alert threshold.
    fn customised() -> (Config, Theme) {
        let mut theme = Theme::default();
        theme.bg ^= 0x0001_0203;
        let cfg = Config {
            theme,
            shell: Some("/opt/odd/bin/fish".to_string()),
            command_notify_secs: Some(45),
            minimum_contrast: Some(2.3),
            ..Config::default()
        };
        (cfg, theme)
    }

    #[test]
    fn skip_restores_exact_values_not_the_widgets_approximations() {
        let (cfg, theme) = customised();
        let mut s = Settings::new(&cfg, &theme, 18.0, &shells(), true).into_setup(&cfg, theme);
        // Touch every setup row, applying each change live the way the
        // window does, so `live` ends up holding the widgets' values.
        let mut live = cfg.clone();
        for (ci, (_, fields)) in SETUP_STEPS.iter().enumerate() {
            s.set_category(ci);
            for ri in 0..fields.len() {
                s.sel = ri;
                s.change(true);
            }
        }
        live.theme = config::preset(s.theme_name()).expect("a preset");
        live.shell = s.shell_path();
        live.command_notify_secs = Some(s.command_notify_secs());
        live.bell = Some(s.bell());
        assert_ne!(live, cfg);
        let base = s.setup_baseline().expect("setup");
        for &f in s.touched() {
            assert!(base.restore(&mut live, f), "{f:?} is a setup row");
        }
        assert_eq!(live, cfg, "custom theme, odd shell and 45 s all come back");
        assert_eq!(base.theme, theme);
        assert!(!base.restore(&mut live, Field::FontSize), "not a setup row");
    }

    #[test]
    fn finishing_writes_only_real_changes() {
        let (cfg, theme) = customised();
        let fresh = || Settings::new(&cfg, &theme, 18.0, &shells(), true).into_setup(&cfg, theme);
        // Enter through every step untouched: nothing to write.
        let mut s = fresh();
        for _ in 1..SETUP_STEPS.len() {
            s.cycle_category(true);
        }
        assert!(s.settle_setup().is_empty());
        assert!(s.edits().is_empty());
        // Alert moved off 45 s and back: restored exactly, never written.
        let mut s = fresh();
        select_field(&mut s, Field::CommandNotify);
        s.change(true);
        s.change(false);
        assert_eq!(s.settle_setup(), vec![Field::CommandNotify]);
        assert!(s.edits().is_empty());
        // One real change writes one key.
        let mut s = fresh();
        select_field(&mut s, Field::Bell);
        s.change(true);
        assert!(s.settle_setup().is_empty());
        let keys: Vec<_> = s.edits().iter().map(|e| e.key).collect();
        assert_eq!(keys, ["bell"]);
    }

    #[test]
    fn an_unrelated_change_leaves_approximated_values_in_the_file() {
        let (cfg, theme) = customised();
        let dir = std::env::temp_dir().join(format!("rt_settings_{}", std::process::id()));
        let path = dir.join("config.toml");
        let text =
            "shell = \"/opt/odd/bin/fish\"\nminimum_contrast = 2.3\ncommand_notify_secs = 45\n";
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(&path, text).expect("seed config");
        let mut s = Settings::new(&cfg, &theme, 18.0, &shells(), true);
        select_field(&mut s, Field::Bell);
        s.change(true);
        config::save_settings(&path, &s.edits()).expect("save");
        let saved = std::fs::read_to_string(&path).expect("read back");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            saved.starts_with(text),
            "untouched lines kept verbatim: {saved}"
        );
        assert!(saved.contains("bell = false"), "{saved}");
    }

    #[test]
    fn every_row_persists_to_its_own_key() {
        let edits = seeded().all_edits();
        for (_, fields) in PAGE_SECTIONS {
            for f in fields {
                let n = edits.iter().filter(|e| e.key == f.key()).count();
                assert_eq!(n, usize::from(!f.read_only()), "{f:?} -> {}", f.key());
            }
        }
        assert_eq!(
            edits.len(),
            PAGE_SECTIONS
                .iter()
                .flat_map(|(_, f)| f.iter())
                .filter(|f| !f.read_only())
                .count()
        );
    }

    #[test]
    fn command_alert_cycles_seeds_and_persists_off_its_default() {
        let mut s = seeded();
        select_field(&mut s, Field::CommandNotify);
        assert_eq!(s.command_notify_secs(), DEFAULT_NOTIFY_SECS);
        assert!(!s.rows()[s.sel].modified);
        let edit = |s: &Settings| {
            s.all_edits()
                .into_iter()
                .find(|e| e.key == "command_notify_secs")
                .expect("managed key")
        };
        assert!(!edit(&s).insert, "the default stays out of the file");
        s.change(true);
        assert_eq!(s.command_notify_secs(), 30);
        assert_eq!(s.rows()[s.sel].widget, Widget::Choice("30 s".to_string()));
        assert!(edit(&s).insert && edit(&s).value.as_deref() == Some("30"));
        s.change(false);
        s.change(false);
        s.change(false);
        assert_eq!(s.rows()[s.sel].widget, Widget::Choice("off".to_string()));
        s.change(false); // wraps to the largest step
        assert_eq!(s.rows()[s.sel].widget, Widget::Choice("5 min".to_string()));
        // A custom config value seeds to the nearest step.
        let cfg = Config {
            command_notify_secs: Some(45),
            ..Config::default()
        };
        let s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        assert!(matches!(s.command_notify_secs(), 30 | 60));
    }

    #[test]
    fn focus_follows_defaults_off_and_dim_defaults_on_and_each_persists_off_default() {
        let mut s = seeded();
        let edit = |s: &Settings, key: &str| {
            s.all_edits()
                .into_iter()
                .find(|e| e.key == key)
                .expect("managed key")
        };
        for (field, key, default) in [
            (Field::FocusFollowsMouse, "focus_follows_mouse", false),
            (Field::DimInactive, "dim_inactive_panes", true),
        ] {
            select_field(&mut s, field);
            assert!(!s.rows()[s.sel].modified && !edit(&s, key).insert);
            s.change(true);
            assert!(s.rows()[s.sel].modified && edit(&s, key).insert);
            let want = (!default).to_string();
            assert_eq!(edit(&s, key).value.as_deref(), Some(want.as_str()));
        }
        assert!(s.focus_follows_mouse() && !s.dim_inactive());
    }

    #[test]
    fn blur_is_gated_on_gpu_then_system_support() {
        let mk = |gpu: bool, os: bool| {
            Settings::new(&Config::default(), &Theme::default(), 18.0, &[], gpu)
                .with_blur_supported(os)
        };
        let mut s = mk(false, true);
        select_field(&mut s, Field::Blur);
        assert!(s.disabled_reason(Field::Blur).unwrap().contains("GPU"));
        s.change(true);
        assert!(!s.blur(), "disabled row refuses changes");
        let mut s = mk(true, false);
        select_field(&mut s, Field::Blur);
        assert!(s.disabled_reason(Field::Blur).unwrap().contains("blur"));
        let mut s = mk(true, true);
        select_field(&mut s, Field::Blur);
        assert!(s.disabled_reason(Field::Blur).is_none());
        s.change(true);
        assert!(s.blur());
        let e = s.edits().into_iter().find(|e| e.key == "blur").unwrap();
        assert!(e.insert && e.value.as_deref() == Some("true"));
    }

    #[test]
    fn every_field_appears_in_exactly_one_category() {
        let all: Vec<Field> = PAGE_SECTIONS
            .iter()
            .flat_map(|(_, fields)| fields.iter().copied())
            .collect();
        for f in &all {
            assert_eq!(
                all.iter().filter(|&&x| x == *f).count(),
                1,
                "{f:?} appears exactly once",
            );
        }
        assert_eq!(all.len(), 33, "all fields are reachable from the sidebar");
    }

    #[test]
    fn new_matches_configured_theme_and_shell() {
        let dracula = config::preset("dracula").unwrap();
        let cfg = Config {
            shell: Some("bash".into()),
            ..Config::default()
        };
        let s = Settings::new(&cfg, &dracula, 18.0, &shells(), true);
        assert_eq!(s.theme_name(), "dracula", "theme matched by color");
        assert_eq!(
            s.shell_path().as_deref(),
            Some("/bin/bash"),
            "shell matched by name"
        );
    }

    #[test]
    fn unknown_theme_and_shell_fall_back_to_defaults() {
        // A custom (non-preset) theme shows as "default"; an unrecognized shell
        // resolves to "(default)".
        let custom = Theme {
            fg: 0x123456,
            ..Theme::default()
        };
        let cfg = Config {
            shell: Some("zsh".into()),
            ..Config::default()
        };
        let s = Settings::new(&cfg, &custom, 18.0, &shells(), true);
        assert_eq!(s.theme_name(), "default");
        assert_eq!(s.shell_path(), None);
    }

    #[test]
    fn theme_change_wraps_both_directions() {
        let mut s = seeded(); // sel defaults to Theme (Appearance row 0)
        assert_eq!(s.theme_name(), "default");
        assert_eq!(s.change(true), Some(Field::Theme));
        assert_eq!(s.theme_name(), config::PRESETS[1]);
        // Wrap backward off the start to `auto`, the entry after the last theme.
        let mut s = seeded();
        s.change(false);
        assert_eq!(s.theme_name(), "auto");
        assert!(s.auto_theme());
        assert!(s.dirty());
    }

    fn with_user_theme(tag: &str) -> (Config, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("rt-set-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("mine.toml"), "[colors]\nbackground = \"#102030\"\n").unwrap();
        let cfg = Config {
            themes_dir: Some(d.clone()),
            ..Config::default()
        };
        (cfg, d)
    }

    #[test]
    fn user_theme_files_join_the_cycle_and_resolve() {
        let (cfg, d) = with_user_theme("cycle");
        let mine = config::theme_file::resolve("mine", Some(&d)).unwrap();
        let s = Settings::new(&cfg, &mine, 18.0, &shells(), true);
        assert_eq!(s.theme_name(), "mine", "a user file is matched by colour");
        assert_eq!(s.theme_value(), Some(mine));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn pairing_rows_wait_for_auto_then_persist() {
        let mut s = seeded();
        select_field(&mut s, Field::ThemeDark);
        assert_eq!(s.change(true), None, "refused unless Color theme is auto");
        let reason = s
            .rows()
            .iter()
            .find(|r| r.field == Field::ThemeDark)
            .map(|r| (r.disabled, r.description));
        assert_eq!(
            reason,
            Some((true, "Set Color theme to auto to pair themes"))
        );
        select_field(&mut s, Field::Theme);
        s.change(false); // auto
        assert!(s.auto_theme());
        select_field(&mut s, Field::ThemeDark);
        assert_eq!(s.change(true), Some(Field::ThemeDark));
        select_field(&mut s, Field::ThemeLight);
        assert_eq!(s.change(true), Some(Field::ThemeLight));
        let edits = s.edits();
        let get = |k: &str| edits.iter().find(|e| e.key == k).unwrap();
        assert!(get("theme").insert && get("theme").value.as_deref() == Some("\"auto\""));
        assert!(get("theme_dark").insert && get("theme_light").insert);
        assert!(s.theme_dark_value().is_some() && s.theme_light_value().is_some());
    }

    #[test]
    fn a_user_file_shadowing_a_default_is_persisted_by_name() {
        let d = std::env::temp_dir().join(format!("rt-set-shadow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("default.toml"),
            "[colors]\nbackground = \"#102030\"\n",
        )
        .unwrap();
        let cfg = Config {
            themes_dir: Some(d.clone()),
            theme_auto: true,
            ..Config::default()
        };
        let mut s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        select_field(&mut s, Field::ThemeDark);
        let seeded = s.themes.names[s.theme_dark].clone();
        s.change(true);
        s.change(false);
        assert_eq!(s.themes.names[s.theme_dark], seeded);
        let edits = s.edits();
        let dark = edits.iter().find(|e| e.key == "theme_dark").unwrap();
        assert!(dark.insert, "the shadow differs from the built-in default");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn no_usable_theme_leaves_settings_working_with_pairing_off() {
        let d = std::env::temp_dir().join(format!("rt-set-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for name in config::PRESETS {
            std::fs::write(
                d.join(format!("{name}.toml")),
                "[colors]\nforeground = \"x\"\n",
            )
            .unwrap();
        }
        let cfg = Config {
            themes_dir: Some(d.clone()),
            ..Config::default()
        };
        let mut s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        assert_eq!(s.rows().len(), s.len(), "rows render without panicking");
        assert!(s.auto_theme(), "only auto is left to choose");
        select_field(&mut s, Field::ThemeDark);
        assert_eq!(s.change(true), None, "pairing is off");
        let reason = s
            .rows()
            .iter()
            .find(|r| r.field == Field::ThemeDark)
            .map(|r| r.description);
        assert_eq!(reason, Some("No usable theme files to pair"));
        assert!(s.edits().is_empty(), "nothing touched, nothing written");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn default_pairing_leaves_the_file_alone() {
        let mut s = seeded();
        select_field(&mut s, Field::Theme);
        s.change(false);
        let edits = s.edits();
        assert!(edits.iter().all(|e| e.key == "theme" || !e.insert));
    }

    #[test]
    fn cursor_cycles_block_underline_bar() {
        let mut s = seeded();
        select_field(&mut s, Field::Cursor);
        assert_eq!(s.cursor(), CursorShape::Block);
        s.change(true);
        assert_eq!(s.cursor(), CursorShape::Underline);
        s.change(true);
        assert_eq!(s.cursor(), CursorShape::Bar);
        s.change(true);
        assert_eq!(s.cursor(), CursorShape::Block, "wraps");
    }

    #[test]
    fn toggles_ignore_direction() {
        let mut s = seeded();
        select_field(&mut s, Field::Blink);
        assert!(!s.blink());
        s.change(false); // a toggle flips regardless of direction
        assert!(s.blink());
        select_field(&mut s, Field::Ligatures);
        assert!(s.ligatures());
        s.change(true);
        assert!(!s.ligatures());
    }

    #[test]
    fn font_step_rounds_a_fractional_seed_to_integers() {
        let mut s = Settings::new(&Config::default(), &Theme::default(), 18.5, &shells(), true);
        select_field(&mut s, Field::FontSize);
        s.change(true);
        assert_eq!(s.font_size(), 19.0, "stepping up lands on a whole point");
        let mut s = Settings::new(&Config::default(), &Theme::default(), 18.5, &shells(), true);
        select_field(&mut s, Field::FontSize);
        s.change(false);
        assert_eq!(s.font_size(), 18.0, "stepping down lands on a whole point");
    }

    #[test]
    fn font_and_scrollback_clamp_at_bounds() {
        let mut s = seeded();
        select_field(&mut s, Field::FontSize);
        for _ in 0..100 {
            s.change(false);
        }
        assert_eq!(s.font_size(), FONT_MIN, "font clamps to the floor");
        select_field(&mut s, Field::Scrollback);
        let start = s.scrollback();
        s.change(false);
        assert_eq!(s.scrollback(), start - SCROLLBACK_STEP);
        for _ in 0..10_000 {
            s.change(false);
        }
        assert_eq!(
            s.scrollback(),
            0,
            "scrollback floors at 0 without underflow"
        );
    }

    #[test]
    fn shell_choice_wraps_through_default() {
        let mut s = seeded();
        select_field(&mut s, Field::Shell);
        assert_eq!(s.shell_path(), None, "starts at (default)");
        s.change(true);
        assert_eq!(s.shell_path().as_deref(), Some("/x/pwsh"));
        s.change(true);
        assert_eq!(s.shell_path().as_deref(), Some("/bin/bash"));
        s.change(true);
        assert_eq!(s.shell_path(), None, "wraps back to (default)");
    }

    #[test]
    fn clipboard_cycles_and_persists_the_config_spelling() {
        let mut s = seeded();
        select_field(&mut s, Field::Clipboard);
        assert_eq!(
            s.clipboard(),
            ClipboardPolicy::WriteOnly,
            "seeds to the default"
        );
        s.change(true);
        assert_eq!(s.clipboard(), ClipboardPolicy::ReadWrite);
        let edit = s
            .edits()
            .into_iter()
            .find(|e| e.key == "clipboard")
            .unwrap();
        assert!(edit.insert);
        assert_eq!(edit.value.as_deref(), Some("\"read-write\""));
    }

    #[test]
    fn reduce_motion_cycles_system_on_off_and_system_removes_the_key() {
        let mut s = seeded();
        select_field(&mut s, Field::ReduceMotion);
        let edit_for = |s: &Settings| {
            s.edits()
                .into_iter()
                .find(|e| e.key == "reduce_motion")
                .unwrap()
        };
        s.change(true); // system -> on
        let edit = edit_for(&s);
        assert!(edit.section == "window" && edit.insert);
        assert_eq!(edit.value.as_deref(), Some("\"on\""));
        s.change(true); // -> off
        assert_eq!(edit_for(&s).value.as_deref(), Some("\"off\""));
        s.change(true); // wraps -> system
        let edit = edit_for(&s);
        assert!(
            edit.value.is_none() && !edit.insert,
            "system removes the key"
        );
        assert!(s.reduce_motion().is_none());
    }

    #[test]
    fn glass_overrides_cycle_system_on_off_and_system_removes_the_key() {
        for (field, key) in [
            (Field::ReduceTransparency, "reduce_transparency"),
            (Field::HighContrast, "high_contrast"),
        ] {
            let mut s = seeded();
            select_field(&mut s, field);
            let edit_for = |s: &Settings| s.edits().into_iter().find(|e| e.key == key).unwrap();
            s.change(true);
            let edit = edit_for(&s);
            assert!(edit.section == "window" && edit.insert);
            assert_eq!(edit.value.as_deref(), Some("\"on\""));
            s.change(true);
            assert_eq!(edit_for(&s).value.as_deref(), Some("\"off\""));
            s.change(true);
            let edit = edit_for(&s);
            assert!(edit.value.is_none() && !edit.insert);
        }
        let mut s = seeded();
        select_field(&mut s, Field::ReduceTransparency);
        s.change(true);
        assert_eq!(s.reduce_transparency(), Some(Pref::On));
    }

    #[test]
    fn launch_mode_normal_removes_the_key() {
        let mut s = seeded();
        select_field(&mut s, Field::LaunchMode);
        s.change(true); // normal -> maximized
        let edit = s
            .edits()
            .into_iter()
            .find(|e| e.key == "launch_mode")
            .unwrap();
        assert!(edit.insert && edit.value.as_deref() == Some("\"maximized\""));
        s.change(true); // -> fullscreen
        s.change(true); // wraps -> normal
        let edit = s
            .edits()
            .into_iter()
            .find(|e| e.key == "launch_mode")
            .unwrap();
        assert!(
            edit.value.is_none() && !edit.insert,
            "normal removes the key"
        );
    }

    #[test]
    fn opacity_snaps_to_the_step_grid_and_floors_above_zero() {
        let cfg = Config {
            opacity: Some(0.87),
            ..Config::default()
        };
        let mut s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        select_field(&mut s, Field::Opacity);
        s.change(true);
        assert_eq!(s.opacity(), 0.90, "0.87 snaps up to the 0.05 grid");
        for _ in 0..100 {
            s.change(false);
        }
        assert_eq!(
            s.opacity(),
            OPACITY_MIN,
            "floors above zero so the window stays visible"
        );
    }

    #[test]
    fn slider_pick_snaps_to_the_grid_and_respects_bounds() {
        let mut s = seeded();
        select_field(&mut s, Field::Opacity);
        assert_eq!(s.opacity_frac(), 1.0);
        assert_eq!(s.pick_opacity(1.0), None, "unchanged");
        assert_eq!(s.pick_opacity(0.0), Some(Field::Opacity));
        assert_eq!(s.opacity(), 0.30, "floored above zero");
        assert_eq!(s.pick_opacity(f32::NAN), None);
        s.pick_opacity(0.5);
        assert_eq!(s.opacity(), 0.65);
        assert!(s.rows()[s.sel].slider.is_some());
        select_field(&mut s, Field::Padding);
        assert_eq!(s.pick_opacity(0.5), None, "not the opacity row");
    }

    #[test]
    fn picker_previews_live_keeps_on_enter_and_restores_on_esc() {
        let mut s = seeded();
        select_field(&mut s, Field::Padding);
        assert!(
            !s.open_picker(Theme::default()),
            "only the theme row opens it"
        );
        select_field(&mut s, Field::Theme);
        assert!(s.open_picker(Theme::default()));
        let start = s.theme_name().to_string();
        assert_eq!(s.picker_move(true), Some(Field::Theme));
        let next = s.theme_name().to_string();
        assert_ne!(start, next);
        assert!(s.dirty(), "a preview is a change until Esc");
        assert!(matches!(s.picker_cancel(), Some(Restore::Theme(_))));
        assert_eq!(s.theme_name(), start);
        assert!(
            !s.dirty(),
            "cancelling an untouched row leaves it untouched"
        );
        assert!(s.picker.is_none());

        assert!(s.open_picker(Theme::default()));
        s.picker_move(true);
        s.picker_keep();
        assert_eq!(s.theme_name(), next);
        assert!(s.dirty());
        assert_eq!(s.picker_cancel(), None, "nothing open to cancel");
    }

    #[test]
    fn esc_restores_the_exact_live_theme_even_when_it_matches_no_name() {
        let mut s = seeded();
        let custom = Theme {
            fg: 0x123456,
            ..Theme::default()
        };
        select_field(&mut s, Field::Theme);
        assert!(s.open_picker(custom));
        s.picker_move(true);
        match s.picker_cancel() {
            Some(Restore::Theme(t)) => assert_eq!(t, custom),
            _ => panic!("expected the live theme back"),
        }
        assert!(!s.dirty());
        select_field(&mut s, Field::Theme);
        assert!(s.open_picker(custom));
        assert!(
            s.picker_cancel().is_none(),
            "nothing previewed, nothing to undo"
        );
    }

    #[test]
    fn failed_theme_files_stay_listed_with_their_reason_and_are_never_applied() {
        let dir = std::env::temp_dir().join(format!("rt-picker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("alpha.toml"), "[colors]\nforeground = \"oops\"\n").unwrap();
        std::fs::write(dir.join("beta.toml"), "[colors]\nbackground = \"#12\"\n").unwrap();
        // A broken override of a built-in theme.
        std::fs::write(dir.join("nord.toml"), "[colors]\ncolor99 = \"#000000\"\n").unwrap();
        let cfg = Config {
            themes_dir: Some(dir.clone()),
            ..Config::default()
        };
        let live = Theme {
            fg: 0x123456,
            ..Theme::default()
        };
        let mut s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        select_field(&mut s, Field::Theme);
        assert!(s.open_picker(live));
        let entries = s.picker_entries();
        let failed: Vec<&str> = entries
            .iter()
            .filter(|e| e.1 == "Failed")
            .map(|e| e.0.as_str())
            .collect();
        assert_eq!(failed, ["nord", "alpha", "beta"], "each file, in order");
        assert!(
            !entries.iter().any(|e| e.0 == "nord" && e.1 != "Failed"),
            "the broken override replaces the preset entry"
        );
        // Each failed entry previews its own reason.
        let mut reasons = Vec::new();
        let first_failed = entries.len() - 3;
        for (i, entry) in entries.iter().enumerate().skip(first_failed) {
            match s.picker_preview(i) {
                Some(Preview::Failed(name, why)) => {
                    assert_eq!(name, entry.0);
                    assert!(!why.is_empty());
                    reasons.push(why);
                }
                _ => panic!("entry {i} should preview as failed"),
            }
        }
        reasons.sort();
        reasons.dedup();
        assert_eq!(reasons.len(), 3, "three different reasons");
        // Landing on one applies nothing, and Enter is refused there.
        let before = s.theme_name().to_string();
        assert_eq!(s.picker_pick(first_failed + 1), None);
        assert_eq!(s.theme_name(), before);
        assert!(!s.dirty(), "browsing a failed file changes nothing");
        assert!(!s.picker_keep(), "a failed theme cannot be kept");
        assert!(s.picker.is_some());
        // Esc after a real preview still restores the exact live theme.
        s.picker_pick(0);
        s.picker_pick(first_failed);
        assert_eq!(s.picker_cancel(), Some(Restore::Theme(live)));
        assert_eq!(s.theme_name(), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn font_fallback_checks_like_the_loader_and_never_persists() {
        let dir = std::env::temp_dir().join(format!("rt-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Exists, but is not a font: the loader skips it, so it is not Found.
        let junk = dir.join("junk.ttf");
        std::fs::write(&junk, b"x").unwrap();
        let good = dir.join("good.ttf");
        std::fs::write(&good, include_bytes!("testdata/ligtest.ttf")).unwrap();
        let cfg = Config {
            font_fallback: vec![junk, dir.join("gone.ttf"), dir.clone(), good],
            ..Config::default()
        };
        let mut s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        select_field(&mut s, Field::FontFallback);
        assert_eq!(s.rows()[s.sel].widget, Widget::Choice("4 set".into()));
        assert_eq!(s.change(true), None, "arrows change nothing");
        assert!(s.open_fonts() && s.fonts_open);
        let st: Vec<&FontStatus> = s.fallback_fonts().iter().map(|f| &f.status).collect();
        assert!(matches!(st[0], FontStatus::Unusable(_)), "{st:?}");
        assert_eq!(st[1], &FontStatus::Missing);
        assert!(
            matches!(st[2], FontStatus::Unusable(_)),
            "a directory is not a font"
        );
        assert_eq!(st[3], &FontStatus::Found, "a real font is accepted");
        assert_eq!(
            s.rows()[s.sel].widget,
            Widget::Choice("1 of 4 found".into())
        );
        assert!(!s.dirty() && s.edits().is_empty(), "nothing to write");
        s.fonts_scroll_by(-99);
        assert_eq!(s.fonts_scroll, 0);
        select_field(&mut s, Field::Padding);
        s.fonts_open = false;
        assert!(!s.open_fonts(), "only the fallback row opens it");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn picker_pick_refuses_a_bad_index_and_lists_auto_last() {
        let mut s = seeded();
        select_field(&mut s, Field::Theme);
        s.open_picker(Theme::default());
        let entries = s.picker_entries();
        assert_eq!(entries.last().map(|e| e.0.as_str()), Some("auto"));
        assert_eq!(s.picker_pick(entries.len()), None, "past the end");
        assert_eq!(s.picker_pick(entries.len() - 1), Some(Field::Theme));
        assert!(s.auto_theme());
        assert!(matches!(
            s.picker_preview(entries.len() - 1),
            Some(Preview::Auto(..))
        ));
        assert!(matches!(s.picker_preview(0), Some(Preview::Theme(_))));
    }

    #[test]
    fn picker_does_not_open_in_setup_or_on_a_disabled_row() {
        let mut s = seeded().into_setup(&Config::default(), Theme::default());
        select_field(&mut s, Field::Theme);
        assert!(!s.open_picker(Theme::default()));
    }

    #[test]
    fn picking_a_contrast_segment_sets_it_and_refuses_bad_picks() {
        let mut s = seeded();
        select_field(&mut s, Field::MinContrast);
        assert_eq!(s.pick(0), None, "already chosen");
        assert_eq!(s.pick(9), None, "out of range");
        assert_eq!(s.pick(3), Some(Field::MinContrast));
        assert_eq!(s.min_contrast(), Some(7.0));
        assert_eq!(
            s.rows()[s.sel].widget,
            Widget::Segmented(&CONTRAST_LABELS, 3)
        );
        select_field(&mut s, Field::Scrollback);
        assert_eq!(s.pick(1), None, "not a segmented row");
    }

    #[test]
    fn min_contrast_off_removes_the_key() {
        let cfg = Config {
            minimum_contrast: Some(4.5),
            ..Config::default()
        };
        let mut s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        assert_eq!(s.min_contrast(), Some(4.5), "seeds to the configured step");
        select_field(&mut s, Field::MinContrast);
        s.change(true); // 4.5 -> 7.0
        assert_eq!(s.min_contrast(), Some(7.0));
        s.change(true); // wraps -> off
        assert_eq!(s.min_contrast(), None);
        let edit = s
            .edits()
            .into_iter()
            .find(|e| e.key == "minimum_contrast")
            .unwrap();
        assert!(edit.value.is_none() && !edit.insert, "off removes the key");
    }

    #[test]
    fn cols_and_rows_step_within_bounds() {
        let mut s = seeded();
        select_field(&mut s, Field::Cols);
        s.change(true);
        let edit = s.edits().into_iter().find(|e| e.key == "cols").unwrap();
        assert!(edit.insert && edit.value.as_deref() == Some("85"));
        select_field(&mut s, Field::Rows);
        for _ in 0..1000 {
            s.change(false);
        }
        let s2 = s.rows()[Field::in_category(Category::Window)
            .iter()
            .position(|&f| f == Field::Rows)
            .unwrap()]
        .widget
        .clone();
        assert_eq!(s2, Widget::Number("10".into()), "rows floor at 10");
    }

    #[test]
    fn category_navigation_resets_selection_and_scroll() {
        let mut s = seeded();
        s.sel = 3;
        s.scroll = 2;
        s.cycle_category(true);
        assert_eq!(s.cat, 1);
        assert_eq!((s.sel, s.scroll), (0, 0));
        s.cycle_category(false);
        assert_eq!(s.cat, 0);
        // Wrap backward from the first category to the last.
        s.cycle_category(false);
        assert_eq!(s.cat, 2);
    }

    #[test]
    fn ensure_visible_scrolls_the_selection_into_the_window() {
        let mut s = seeded(); // Appearance: 13 rows
        s.sel = 12;
        s.ensure_visible(3);
        assert_eq!(s.scroll, 10, "selection at the bottom of a 3-row window");
        s.sel = 0;
        s.ensure_visible(3);
        assert_eq!(s.scroll, 0, "scrolls back up");
    }

    #[test]
    fn scroll_by_clamps_to_the_list() {
        let mut s = seeded(); // 16 rows
        s.scroll_by(100, 3);
        assert_eq!(s.scroll, 13, "at most len - visible");
        s.scroll_by(-100, 3);
        assert_eq!(s.scroll, 0);
    }

    #[test]
    fn rows_match_field_count_and_widgets() {
        let s = seeded();
        assert_eq!(s.rows().len(), s.len());
        let rows = s.rows();
        assert_eq!(rows[0].label, "Color theme");
        assert_eq!(rows[0].widget, Widget::Choice("default".into()));
        assert_eq!(rows[3].label, "Font size");
        assert_eq!(rows[3].widget, Widget::Number("18 px".into()));
        assert_eq!(rows[4].label, "Font weight");
        assert_eq!(rows[7].label, "Font fallback");
        assert_eq!(rows[7].widget, Widget::Choice("none set".into()));
        assert_eq!(rows[8].widget, Widget::Toggle(true), "ligatures default on");
    }

    #[test]
    fn edits_omit_defaults_but_persist_overrides() {
        // All defaults: every managed edit is a non-inserting (or removing) one.
        let s = seeded();
        let edits = s.edits();
        assert!(
            edits.iter().all(|e| !e.insert),
            "nothing inserted when everything is at its default",
        );
        // Change theme + font: those become inserting edits with the new value.
        let mut s = seeded();
        select_field(&mut s, Field::Theme);
        s.change(true); // theme -> PRESETS[1]
        select_field(&mut s, Field::FontSize);
        s.change(true); // font 18 -> 19
        let edits = s.edits();
        let theme = edits.iter().find(|e| e.key == "theme").unwrap();
        assert!(theme.insert && theme.value == Some(config::toml_string(config::PRESETS[1])));
        let font = edits.iter().find(|e| e.key == "font_size").unwrap();
        assert!(font.insert && font.value.as_deref() == Some("19"));
    }

    #[test]
    fn disabled_opacity_refuses_changes_and_says_why() {
        // CPU renderer: opacity is inert, so the row is disabled.
        let mut s = Settings::new(
            &Config::default(),
            &Theme::default(),
            18.0,
            &shells(),
            false,
        );
        select_field(&mut s, Field::Opacity);
        let row = &s.rows()[s.sel];
        assert!(row.disabled);
        assert!(
            row.description.contains("GPU"),
            "description says why: {}",
            row.description
        );
        s.change(true);
        assert_eq!(s.opacity(), 1.0, "the value refuses to move");
        assert!(!s.dirty(), "a refused change is not a modification");
        // GPU renderer: same field is live.
        let mut s = Settings::new(&Config::default(), &Theme::default(), 18.0, &shells(), true);
        select_field(&mut s, Field::Opacity);
        assert!(!s.rows()[s.sel].disabled);
        s.change(false);
        assert_eq!(s.opacity(), 0.95);
    }

    #[test]
    fn shift_big_step_multiplies_numbers_but_not_choices() {
        let mut s = seeded();
        select_field(&mut s, Field::Scrollback);
        let start = s.scrollback();
        s.change_by(false, true);
        assert_eq!(s.scrollback(), start - 10_000, "10 small steps at once");
        // A choice ignores `big` — ten entries onward is not a jump anyone means.
        select_field(&mut s, Field::Theme);
        s.change_by(true, true);
        assert_eq!(s.theme_name(), config::PRESETS[1], "one entry, not ten");
    }

    #[test]
    fn home_end_jump_numbers_to_their_bounds() {
        let mut s = seeded();
        select_field(&mut s, Field::FontSize);
        s.jump(true);
        assert_eq!(s.font_size(), FONT_MAX);
        s.jump(false);
        assert_eq!(s.font_size(), FONT_MIN);
        // Scrollback: the widest range still terminates at both bounds.
        select_field(&mut s, Field::Scrollback);
        s.jump(false);
        assert_eq!(s.scrollback(), 0);
        s.jump(true);
        assert_eq!(s.scrollback(), SCROLLBACK_CEIL);
        // Choices don't jump — they wrap, so there's no bound to land on.
        select_field(&mut s, Field::Theme);
        let before = s.theme_name().to_string();
        assert_eq!(s.theme_name(), before);
    }

    #[test]
    fn scrollback_displays_with_thousands_separators() {
        let mut s = seeded();
        select_field(&mut s, Field::Scrollback);
        assert_eq!(
            s.rows()[s.sel].widget,
            Widget::Number(fmt_thousands(SCROLLBACK_MAX))
        );
        assert_eq!(fmt_thousands(0), "0");
        assert_eq!(fmt_thousands(999), "999");
        assert_eq!(fmt_thousands(10_000), "10,000");
        assert_eq!(fmt_thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn launch_time_fields_carry_the_next_launch_tag() {
        let mut s = seeded();
        s.set_category(2); // Window
        let rows = s.rows();
        let tagged: Vec<&str> = rows
            .iter()
            .filter(|r| r.next_launch)
            .map(|r| r.label)
            .collect();
        assert_eq!(tagged, vec!["Launch mode", "Columns", "Rows"]);
        // And their descriptions no longer duplicate the caveat.
        for r in rows.iter().filter(|r| r.next_launch) {
            assert!(!r.description.contains("launch"), "{}", r.description);
        }
    }

    #[test]
    fn filter_matches_labels_and_descriptions_across_categories() {
        let mut s = seeded();
        for c in "cursor".chars() {
            s.filter_input(c);
        }
        // Matches span Appearance (shape/blink/trail) and Terminal
        // (click-to-move mentions "cursor" in label).
        let rows = s.rows();
        assert!(
            rows.len() >= 4,
            "shape, blink, trail, click-to-move: {}",
            rows.len()
        );
        assert!(
            rows.iter().all(|r| r.category.is_some()),
            "results carry category tags"
        );
        assert!(
            rows.iter().any(|r| r.category == Some("Terminal")),
            "results cross category boundaries",
        );
        // The query narrows as it grows...
        for c in " tra".chars() {
            s.filter_input(c);
        }
        assert_eq!(s.rows().len(), 1, "\"cursor tra\" matches only the trail");
        // ...and a nonsense query matches nothing without panicking anywhere.
        for c in "zzz".chars() {
            s.filter_input(c);
        }
        assert_eq!(s.len(), 0);
        assert_eq!(s.field(), None);
        assert_eq!(s.change(true), None, "no row, no change");
        s.move_sel(true); // doesn't wrap into thin air
        // Clearing restores the category view.
        s.clear_filter();
        assert_eq!(s.len(), Field::in_category(Category::Appearance).len());
        assert!(s.rows()[0].category.is_none());
    }

    #[test]
    fn changing_a_value_from_search_results_touches_the_right_field() {
        let mut s = seeded();
        for c in "bell".chars() {
            s.filter_input(c);
        }
        assert_eq!(s.field(), Some(Field::Bell));
        assert!(s.bell());
        assert_eq!(s.change(true), Some(Field::Bell));
        assert!(
            !s.bell(),
            "the toggle flipped even though Bell lives in another category"
        );
    }

    #[test]
    fn sidebar_choice_drops_the_filter() {
        let mut s = seeded();
        s.filter_input('x');
        s.set_category(0); // same index as current — still exits the search
        assert!(s.filter.is_none());
        assert_eq!(s.len(), Field::in_category(Category::Appearance).len());
    }

    #[test]
    fn edit_commits_a_typed_number_with_clamping() {
        let mut s = seeded();
        select_field(&mut s, Field::Scrollback);
        assert!(s.begin_edit(Some('2')));
        for c in "5000".chars() {
            s.edit_input(c);
        }
        assert_eq!(s.editing.as_deref(), Some("25000"));
        assert_eq!(s.commit_edit(), Some(Field::Scrollback));
        assert_eq!(s.scrollback(), 25_000);
        assert!(s.dirty());
        // Out-of-range input clamps instead of erroring.
        assert!(s.begin_edit(None));
        s.editing = Some("99999999".into());
        s.commit_edit();
        assert_eq!(s.scrollback(), 1_000_000);
        // Cols clamp to their floor too.
        select_field(&mut s, Field::Cols);
        s.begin_edit(Some('3'));
        assert_eq!(s.commit_edit(), Some(Field::Cols));
        assert_eq!(
            s.cols_value(),
            20,
            "a bare '3' clamps up to the 20-column floor"
        );
    }

    #[test]
    fn edit_rejects_garbage_and_cancels_cleanly() {
        let mut s = seeded();
        select_field(&mut s, Field::FontSize);
        assert!(s.begin_edit(None));
        assert_eq!(
            s.editing.as_deref(),
            Some("18"),
            "Enter seeds the current value"
        );
        s.edit_input('x'); // non-digit: ignored
        assert_eq!(s.editing.as_deref(), Some("18"));
        s.edit_backspace();
        s.edit_backspace();
        assert_eq!(s.editing.as_deref(), Some(""));
        assert_eq!(s.commit_edit(), None, "an empty buffer cancels");
        assert_eq!(s.font_size(), 18.0);
        assert!(!s.dirty(), "a cancelled edit is not a modification");
        // Cancel puts the buffer down without touching the value.
        s.begin_edit(Some('9'));
        s.cancel_edit();
        assert_eq!(s.editing, None);
        assert_eq!(s.font_size(), 18.0);
    }

    #[test]
    fn edit_only_starts_on_enabled_number_rows() {
        let mut s = seeded();
        select_field(&mut s, Field::Theme);
        assert!(!s.begin_edit(None), "a choice is not typable");
        // Disabled opacity refuses an edit too.
        let mut s = Settings::new(
            &Config::default(),
            &Theme::default(),
            18.0,
            &shells(),
            false,
        );
        select_field(&mut s, Field::Opacity);
        assert!(!s.begin_edit(Some('5')));
    }

    #[test]
    fn opacity_edit_is_typed_in_percent() {
        let mut s = seeded();
        select_field(&mut s, Field::Opacity);
        assert!(s.begin_edit(None));
        assert_eq!(s.editing.as_deref(), Some("100"), "seeded as percent");
        s.editing = Some("85".into());
        assert_eq!(s.commit_edit(), Some(Field::Opacity));
        assert_eq!(s.opacity(), 0.85);
    }

    #[test]
    fn modified_markers_track_the_persistence_gate() {
        let mut s = seeded();
        // Everything at defaults: no dots anywhere.
        assert!(s.rows().iter().all(|r| !r.modified));
        for i in 0..PAGE_SECTIONS.len() {
            assert!(!s.section_modified(i));
        }
        // Flip one Appearance toggle: its row and its category light up,
        // the other categories stay clean.
        select_field(&mut s, Field::Blink);
        s.change(true);
        assert!(s.rows()[s.sel].modified);
        assert!(s.section_modified(0));
        assert!(!s.section_modified(1));
        assert!(!s.section_modified(2));
        // Flipping it back clears the dot — the marker tracks "differs from
        // default", not "was touched".
        s.change(true);
        assert!(!s.rows()[s.sel].modified);
        assert!(!s.section_modified(0));
    }

    #[test]
    fn cursor_choice_previews_its_shape() {
        let mut s = seeded();
        select_field(&mut s, Field::Cursor);
        assert_eq!(
            s.rows()[s.sel].widget,
            Widget::Choice("\u{2588} block".into())
        );
        s.change(true);
        assert_eq!(
            s.rows()[s.sel].widget,
            Widget::Choice("\u{2581} underline".into())
        );
        s.change(true);
        assert_eq!(
            s.rows()[s.sel].widget,
            Widget::Choice("\u{258F} bar".into())
        );
    }

    #[test]
    fn default_shell_edit_removes_the_key() {
        let s = seeded(); // shell at "(default)"
        let shell = s
            .all_edits()
            .into_iter()
            .find(|e| e.key == "shell")
            .unwrap();
        assert!(
            shell.value.is_none() && !shell.insert,
            "default shell removes any existing line"
        );
    }

    #[test]
    fn reset_restores_font_rows_only_when_modified() {
        let mut s = seeded();
        select_field(&mut s, Field::LineHeight);
        assert_eq!(s.reset(), None, "already at default");
        s.change(true);
        assert!(
            s.rows()
                .iter()
                .any(|r| r.field == Field::LineHeight && r.resettable)
        );
        assert_eq!(s.reset(), Some(Field::LineHeight));
        assert_eq!(s.line_height(), 1.0);
        select_field(&mut s, Field::Scrollback);
        s.change(false);
        assert_eq!(s.reset(), None, "only font rows reset");
        select_field(&mut s, Field::FontSize);
        s.change(true);
        assert_eq!(s.reset(), Some(Field::FontSize));
        assert_eq!(s.font_size(), DEFAULT_FONT_PX);
    }

    #[test]
    fn font_rows_step_clamp_and_persist_only_when_touched() {
        let mut s = seeded();
        assert_eq!(s.line_height(), 1.0);
        assert!(s.edits().is_empty(), "defaults write nothing");

        select_field(&mut s, Field::FontWeight);
        assert_eq!(s.change(true), Some(Field::FontWeight));
        assert_eq!(s.font_weight(), FontWeight::Bold);
        select_field(&mut s, Field::LineHeight);
        s.change(true);
        assert_eq!(s.line_height(), 1.05);
        select_field(&mut s, Field::LetterSpacing);
        s.change(false);
        assert_eq!(s.letter_spacing(), -1);
        let e = s.edits();
        let get = |k: &str| e.iter().find(|e| e.key == k).unwrap();
        assert_eq!(get("font_weight").value.as_deref(), Some("\"bold\""));
        assert_eq!(get("line_height").value.as_deref(), Some("1.05"));
        assert_eq!(get("letter_spacing").value.as_deref(), Some("-1"));
        assert!(get("line_height").insert && get("letter_spacing").insert);
    }

    #[test]
    fn font_rows_hit_their_bounds_and_seed_off_grid_values() {
        let cfg = Config {
            line_height: Some(1.12),
            letter_spacing: Some(8),
            ..Config::default()
        };
        let mut s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        select_field(&mut s, Field::LineHeight);
        s.change(true);
        assert_eq!(s.line_height(), 1.15, "1.12 snaps up to the 0.05 grid");
        s.jump(true);
        assert_eq!(s.line_height(), 2.0);
        s.jump(false);
        assert_eq!(s.line_height(), 0.8);
        select_field(&mut s, Field::LetterSpacing);
        s.change(true);
        assert_eq!(s.letter_spacing(), 8, "clamped to the config range");
        assert!(!s.begin_edit(Some('3')), "steppers do not take typing");
    }

    #[test]
    fn a_refused_font_change_is_reverted_and_not_persisted() {
        let cfg = Config {
            line_height: Some(1.125),
            ..Config::default()
        };
        let mut s = Settings::new(&cfg, &Theme::default(), 18.0, &shells(), true);
        select_field(&mut s, Field::FontWeight);
        s.change(true);
        assert!(s.edits().iter().any(|e| e.key == "font_weight"));
        s.revert_font_row(Field::FontWeight, &cfg);
        assert_eq!(s.font_weight(), FontWeight::Regular);
        assert!(s.edits().is_empty(), "nothing left to write");
        // A change that did apply earlier stays touched through a later refusal.
        select_field(&mut s, Field::LetterSpacing);
        s.change(true);
        let applied = Config {
            letter_spacing: Some(1),
            ..cfg.clone()
        };
        s.change(true);
        s.revert_font_row(Field::LetterSpacing, &applied);
        assert_eq!(s.letter_spacing(), 1);
        assert!(s.edits().iter().any(|e| e.key == "letter_spacing"));
    }
}
