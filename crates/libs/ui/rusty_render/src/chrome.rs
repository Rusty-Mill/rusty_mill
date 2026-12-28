//! Chrome colour tokens: the design pack's fixed surfaces and text, the
//! terminal theme's accent, and fixed status colours.
//!
//! Pack rows (`docs/projects/term/gui-design/DECISIONS.md`): surfaces and text
//! are the D5 (dark) or D25 (light) tokens (D34); the accent is the theme's
//! cursor colour unless it fails the legibility floor, when the pack verdigris
//! stands in (D35); success and failure are always verdigris and oxide (D36).
//! Program output is not chrome: the grid keeps the theme's own colours.

use rusty_term_core::{Theme, contrast_ratio, ensure_contrast};

use crate::motion::Flags;
use crate::paint::mix;
use crate::scene::Material;
use crate::tree::Node;

/// Contrast the accent must keep against the surface it marks (D27 floor).
const ACCENT_MIN: f32 = 3.0;
/// Contrast text needs against its surface, including text on an accent fill.
const TEXT_MIN: f32 = 4.5;

/// One mode's fixed pack tokens (D5 dark, D25 light).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pack {
    frame: u32,
    base: u32,
    raised: u32,
    sunk: u32,
    line: u32,
    bone: u32,
    slate: u32,
    dim: u32,
    verdigris: u32,
    oxide: u32,
    /// Thumbnail cells on an unselected and the selected tab (gui-design D46).
    thumb: [u32; 2],
    /// A raised control hovered and pressed (gui-design D26, D49).
    hover: u32,
    press: u32,
}

/// D5: the dark palette.
const DARK: Pack = Pack {
    frame: 0x171C1F,
    base: 0x1C2226,
    raised: 0x262F34,
    sunk: 0x13171A,
    line: 0x2F393E,
    bone: 0xDCE2E1,
    slate: 0x8A979C,
    dim: 0x6E7B80,
    verdigris: 0x5FB8A5,
    oxide: 0xD9773A,
    thumb: [0x2C363B, 0x3A464C],
    hover: 0x2D383E,
    press: 0x364249,
};

/// D25: the light palette (tinted ground, darker accents).
const LIGHT: Pack = Pack {
    frame: 0xD3DBDA,
    base: 0xEEF2F1,
    raised: 0xF8FAF9,
    sunk: 0xE1E8E7,
    line: 0xB9C4C3,
    bone: 0x182024,
    slate: 0x4A585D,
    dim: 0x76848A,
    verdigris: 0x176B5A,
    oxide: 0xA8460F,
    thumb: [0xB9C4C3, 0x9FACAB],
    hover: 0xE4EAE9,
    press: 0xD6DFDE,
};

/// Every colour the chrome draws with, resolved once per theme.
///
/// A surface and the text on it are used as a pair; see the field docs for
/// which pairs hold [`TEXT_MIN`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chrome {
    /// Tab strip band.
    pub frame: u32,
    /// Active tab, overlay pages.
    pub base: u32,
    /// Hover, menus, search bar, selected rows: one step up from `base`.
    pub raised: u32,
    /// Status ribbon and command dock.
    pub sunk: u32,
    /// Dividers and hairlines.
    pub line: u32,
    /// Primary text, on any surface.
    pub text: u32,
    /// Secondary text, on any surface.
    pub muted: u32,
    /// Non-text icons only (D17): fails the text floor on purpose.
    pub dim: u32,
    /// Focus, active tab, selection bar, running mark (D34, D35).
    pub accent: u32,
    /// Text drawn on an `accent` fill.
    pub on_accent: u32,
    /// Success (D36).
    pub success: u32,
    /// Failure (D36). Never as text on `raised` (D17).
    pub failure: u32,
    /// A bare icon control on `frame`, such as the strip's "+": `dim` where
    /// it holds the 3:1 control floor there, else `muted` (gui-design D46).
    pub control: u32,
    /// Thumbnail cells on an unselected and the selected tab (gui-design D46).
    pub thumb: [u32; 2],
    /// A raised control (a block's zoom button) hovered and pressed
    /// (gui-design D26, D49).
    pub hover: u32,
    pub press: u32,
}

/// How much of the tint covers the backdrop on chrome glass. Text on it
/// holds [`TEXT_MIN`] against the worst backdrop (black or white) in both
/// modes only for `text`, never `muted` or `accent`: see the tests.
const GLASS_OPACITY: f32 = 0.85;

/// The least opacity a content panel may be given on the blurred (GPU) path:
/// `text` holds [`TEXT_MIN`] against the worst backdrop down to 0.74 in dark
/// and 0.54 in light, so 0.75 is the tested floor (D1142).
pub const PANEL_FLOOR: f32 = 0.75;
/// The same on the CPU path, which has no blur, so text sits on a sharper
/// backdrop and the floor is higher.
pub const PANEL_FLOOR_CPU: f32 = 0.9;

impl Chrome {
    /// The glass material for chrome bars (tab chrome, sheets, popovers,
    /// toasts) under `flags`: the `raised` surface as tint, the `line` as rim,
    /// no colour of its own (D1132). Reduced transparency or increased
    /// contrast make it opaque. Text on it must be `text`.
    pub fn glass(&self, flags: Flags) -> Material {
        Material {
            tint: self.raised,
            opacity: GLASS_OPACITY,
            rim: self.line,
            blur: 12.0,
            refraction: 6.0,
        }
        .resolved(flags)
    }

    /// The material for an opted-in content panel (D1142): chrome glass at
    /// `opacity`, clamped up to the tested floor (`blurred` is the GPU path,
    /// else the CPU one). `None` where the panel stays a plain opaque surface:
    /// opacity of 1.0 or more, or flags that force opaque.
    pub fn panel(&self, flags: Flags, opacity: f32, blurred: bool) -> Option<Material> {
        let floor = if blurred {
            PANEL_FLOOR
        } else {
            PANEL_FLOOR_CPU
        };
        let opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.max(floor)
        };
        (opacity < 1.0 && !flags.opaque()).then(|| Material {
            opacity,
            ..self.glass(flags)
        })
    }

    /// `panel` as `glass` allows it, for a painter given a panel material by
    /// its caller: none without glass flags, the flags applied to it, and none
    /// if that leaves it opaque. The one place a panel's accessibility
    /// flags are enforced (D1142).
    pub fn admit(panel: Option<Material>, glass: Option<Flags>) -> Option<Material> {
        panel
            .zip(glass)
            .map(|(m, f)| m.resolved(f))
            .filter(|m| m.opacity < 1.0)
    }

    /// Resolve the chrome colours for `theme`: the light pack for a light
    /// background, the dark pack otherwise.
    pub fn from_theme(theme: &Theme) -> Self {
        let pack = if is_light(theme.bg) { LIGHT } else { DARK };
        let (accent, on_accent) = accent_for(theme.cursor, &pack);
        Self {
            frame: pack.frame,
            base: pack.base,
            raised: pack.raised,
            sunk: pack.sunk,
            line: pack.line,
            text: pack.bone,
            muted: pack.slate,
            dim: pack.dim,
            accent,
            on_accent,
            success: pack.verdigris,
            failure: pack.oxide,
            control: if contrast_ratio(pack.dim, pack.frame) >= ACCENT_MIN {
                pack.dim
            } else {
                pack.slate
            },
            thumb: pack.thumb,
            hover: pack.hover,
            press: pack.press,
        }
    }
}

/// How many strips make the wash, and how much accent its brightest strip
/// holds (Nano, D1163: a soft accent wash behind the glass bars).
pub const WASH_STRIPS: usize = 64;
pub const WASH_PEAK: f32 = 0.8;

impl Chrome {
    /// A soft accent glow `w` by `h` px for glass to blur: opaque strips from
    /// the panel colour toward the accent, brightest a quarter of the way
    /// across, so the hard steps between them are what the blur softens.
    /// Drawn under a bar, which is the only place it shows.
    pub fn wash(&self, w: f32, h: f32) -> Node {
        let strip = w / WASH_STRIPS as f32;
        let peak = WASH_STRIPS as f32 * 0.25;
        let mut row = Node::row().height(h);
        for i in 0..WASH_STRIPS {
            let near = 1.0 - ((i as f32 + 0.5 - peak).abs() / (WASH_STRIPS as f32 - peak)).min(1.0);
            let color = mix(self.base, self.accent, WASH_PEAK * near);
            row = row.child(Node::row().width(strip).fill(color, 0.0));
        }
        row
    }

    /// `bar`, `w` by `h` px, as chrome glass over its wash (and `under`,
    /// drawn between them) when there is a material, else as it was. An
    /// opaque material (reduced transparency, increased contrast) hides the
    /// backdrop, so it gets no wash.
    pub fn on_glass(
        &self,
        bar: Node,
        glass: Option<Material>,
        radius: f32,
        (w, h): (f32, f32),
        under: Option<Node>,
    ) -> Node {
        match glass {
            Some(m) if m.opacity < 1.0 => Node::stack()
                .height(h)
                .child(self.wash(w, h))
                .children(under)
                .child(bar.glass(m, radius)),
            Some(m) => bar.glass(m, radius),
            None => bar,
        }
    }
}

/// Command gutter mark colours. A mark sits on whatever backs the pane's left
/// edge, not on a chrome surface: the theme background in the padding band,
/// or the divider between split panes. So they are resolved against that
/// backing (pack D41, D42).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marks {
    pub success: u32,
    pub failure: u32,
    pub running: u32,
}

impl Marks {
    /// Marks on `backing`. Success and failure: whichever pack mode's token
    /// stands out more from it. Running: the theme `cursor` when it is
    /// visible on it, else the chrome accent. Any of them still under
    /// [`ACCENT_MIN`] (a mid-grey backing no pack token can clear) is nudged
    /// until it holds.
    pub fn on(backing: u32, cursor: u32, chrome: &Chrome) -> Self {
        let best = |a: u32, b: u32| {
            if contrast_ratio(a, backing) >= contrast_ratio(b, backing) {
                a
            } else {
                b
            }
        };
        let running = if contrast_ratio(cursor, backing) >= ACCENT_MIN {
            cursor
        } else {
            chrome.accent
        };
        let hold = |c: u32| ensure_contrast(c, backing, ACCENT_MIN);
        Self {
            success: hold(best(DARK.verdigris, LIGHT.verdigris)),
            failure: hold(best(DARK.oxide, LIGHT.oxide)),
            running: hold(running),
        }
    }
}

/// Whether `bg` reads as a light background: dark text stands out more on it
/// than white does.
fn is_light(bg: u32) -> bool {
    contrast_ratio(bg, 0x000000) > contrast_ratio(bg, 0xFFFFFF)
}

/// The accent and the text on it (D35): the theme's colour when it holds
/// [`ACCENT_MIN`] on every chrome surface and one of the pack's text tokens
/// holds [`TEXT_MIN`] on it; otherwise the pack verdigris.
fn accent_for(themed: u32, pack: &Pack) -> (u32, u32) {
    let surfaces = [pack.frame, pack.base, pack.raised, pack.sunk];
    let visible = surfaces
        .iter()
        .all(|&s| contrast_ratio(themed, s) >= ACCENT_MIN);
    match on_fill(themed, pack) {
        Some(text) if visible => (themed, text),
        _ => (pack.verdigris, pack.sunk),
    }
}

/// The pack text token with the most contrast on `fill`, if it reaches
/// [`TEXT_MIN`]. Candidates are the darkest and lightest tokens.
fn on_fill(fill: u32, pack: &Pack) -> Option<u32> {
    let pick = [pack.sunk, pack.bone]
        .into_iter()
        .max_by(|&a, &b| contrast_ratio(a, fill).total_cmp(&contrast_ratio(b, fill)))?;
    (contrast_ratio(pick, fill) >= TEXT_MIN).then_some(pick)
}

/// Every way `theme`'s chrome falls under its legibility floors, empty when
/// it holds: text and the accent on each surface, text on the accent, and the
/// status colours on the base and sunk surfaces. Failure on raised stays
/// exempt (D17, D25 keep oxide text off the raised and light frame surfaces).
pub fn legibility_problems(theme: &Theme) -> Vec<String> {
    let c = Chrome::from_theme(theme);
    let mut out = Vec::new();
    let mut check = |label: &str, fg: u32, bg: u32, floor: f32| {
        let r = contrast_ratio(fg, bg);
        if r < floor {
            out.push(format!("{label} {fg:06x} on {bg:06x} = {r:.2}"));
        }
    };
    for s in [c.frame, c.base, c.raised, c.sunk] {
        check("text", c.text, s, TEXT_MIN);
        check("muted", c.muted, s, TEXT_MIN);
        check("accent", c.accent, s, ACCENT_MIN);
    }
    check("on-accent", c.on_accent, c.accent, TEXT_MIN);
    for s in [c.base, c.sunk] {
        check("success", c.success, s, TEXT_MIN);
        check("failure", c.failure, s, TEXT_MIN);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::mix;

    #[test]
    fn text_on_chrome_glass_holds_the_floor_over_the_worst_backdrop() {
        let flags = Flags::default();
        for bg in [0x000000, 0xFFFFFF] {
            let c = Chrome::from_theme(&Theme {
                bg,
                ..Theme::default()
            });
            let m = c.glass(flags);
            assert_eq!(m.tint, c.raised);
            // The darkest and lightest things the glass can sit over.
            for behind in [0x000000, 0xFFFFFF] {
                let surface = mix(behind, m.tint, m.opacity);
                let got = contrast_ratio(c.text, surface);
                assert!(got >= TEXT_MIN, "bg {bg:06X} over {behind:06X}: {got}");
            }
        }
    }

    /// Measured, not assumed (card #1874), for the default palette, the
    /// current chrome glass opacity and two sampled backdrops (black and white
    /// behind the glass): accent holds its own 3:1 floor in dark and light, but
    /// muted does not hold 4.5:1 in dark, because the white backdrop lifts the
    /// tinted surface. So glass bars carry `text`, and `accent` only where its
    /// 3:1 floor applies; `muted` stays on opaque surfaces. This pins today's
    /// numbers only: if the assertion ever flips, re-evaluate which text glass
    /// may carry; the flip is a signal to look again, not approval by itself.
    #[test]
    fn text_on_a_panel_holds_the_floor_at_every_opacity_the_setting_allows() {
        for bg in [0x000000, 0xFFFFFF] {
            let c = Chrome::from_theme(&Theme {
                bg,
                ..Theme::default()
            });
            for blurred in [true, false] {
                for step in 0..=100 {
                    let asked = step as f32 / 100.0;
                    let Some(m) = c.panel(Flags::default(), asked, blurred) else {
                        continue;
                    };
                    for behind in [0x000000, 0xFFFFFF] {
                        let got = contrast_ratio(c.text, mix(behind, m.tint, m.opacity));
                        assert!(got >= TEXT_MIN, "bg {bg:06X} asked {asked}: {got}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_panel_is_admitted_only_translucent_and_only_with_glass_flags() {
        let c = Chrome::from_theme(&Theme::default());
        let on = Flags::default();
        let m = c.panel(on, 0.8, true);
        assert_eq!(Chrome::admit(m, Some(on)), m);
        assert_eq!(Chrome::admit(m, None), None);
        assert_eq!(Chrome::admit(None, Some(on)), None);
        let any = Some(Material {
            opacity: 0.5,
            ..c.glass(on)
        });
        for f in [
            Flags {
                reduce_transparency: true,
                ..on
            },
            Flags {
                high_contrast: true,
                ..on
            },
        ] {
            assert_eq!(Chrome::admit(any, Some(f)), None);
        }
        assert_eq!(Chrome::admit(any, Some(on)), any);
    }

    #[test]
    fn a_panel_is_clamped_to_the_floor_and_opaque_by_default_or_on_request() {
        let c = Chrome::from_theme(&Theme::default());
        let on = Flags::default();
        assert_eq!(c.panel(on, 0.1, true).map(|m| m.opacity), Some(PANEL_FLOOR));
        assert_eq!(
            c.panel(on, 0.1, false).map(|m| m.opacity),
            Some(PANEL_FLOOR_CPU)
        );
        assert_eq!(c.panel(on, 0.8, true).map(|m| m.opacity), Some(0.8));
        assert_eq!(c.panel(on, f32::NAN, true), None);
        for asked in [1.0, 2.0] {
            assert_eq!(c.panel(on, asked, true), None);
        }
        for f in [
            Flags {
                reduce_transparency: true,
                ..on
            },
            Flags {
                high_contrast: true,
                ..on
            },
        ] {
            assert_eq!(c.panel(f, 0.8, true), None);
        }
    }

    #[test]
    fn accent_holds_its_floor_on_glass_and_muted_does_not() {
        let worst = |c: &Chrome, fg: u32| {
            let m = c.glass(Flags::default());
            [0x000000, 0xFFFFFF]
                .into_iter()
                .map(|behind| contrast_ratio(fg, mix(behind, m.tint, m.opacity)))
                .fold(f32::MAX, f32::min)
        };
        for bg in [0x000000, 0xFFFFFF] {
            let c = Chrome::from_theme(&Theme {
                bg,
                ..Theme::default()
            });
            assert!(worst(&c, c.accent) >= ACCENT_MIN, "accent, bg {bg:06X}");
        }
        let dark = Chrome::from_theme(&Theme {
            bg: 0x000000,
            ..Theme::default()
        });
        assert!(
            worst(&dark, dark.muted) < TEXT_MIN,
            "muted now holds on dark glass for these samples: re-evaluate before using it on bars"
        );
    }

    #[test]
    fn chrome_glass_uses_no_colour_of_its_own_and_goes_opaque_on_request() {
        let c = Chrome::from_theme(&Theme::default());
        let m = c.glass(Flags::default());
        assert_eq!((m.tint, m.rim), (c.raised, c.line));
        for f in [
            Flags {
                reduce_transparency: true,
                ..Flags::default()
            },
            Flags {
                high_contrast: true,
                ..Flags::default()
            },
        ] {
            let m = c.glass(f);
            assert_eq!((m.opacity, m.blur, m.refraction), (1.0, 0.0, 0.0));
        }
    }

    #[test]
    fn chrome_is_legible_for_a_sweep_of_custom_themes() {
        for step in 0..=16u32 {
            let v = (step * 255 / 16) & 0xFF;
            let grey = v << 16 | v << 8 | v;
            for cursor in [0x000000, 0xFFFFFF, 0xFFFF00, 0x0000FF, 0xFF00FF, grey] {
                let theme = Theme {
                    bg: grey,
                    cursor,
                    ..Theme::default()
                };
                assert_eq!(
                    legibility_problems(&theme),
                    Vec::<String>::new(),
                    "bg {grey:06x} cursor {cursor:06x}"
                );
            }
        }
    }

    /// Gutter marks hold 3:1 on both backings they can sit on (the theme
    /// background in the padding band, the divider between split panes),
    /// mid-grey included, and stay pack tokens on the padding of every preset.
    #[test]
    fn gutter_marks_are_visible_on_every_backing() {
        for step in 0..=32u32 {
            let v = (step * 255 / 32) & 0xFF;
            let bg = v << 16 | v << 8 | v;
            for cursor in [0x000000, 0xFFFFFF, 0x808080, bg] {
                let theme = Theme {
                    bg,
                    cursor,
                    ..Theme::default()
                };
                let chrome = Chrome::from_theme(&theme);
                for backing in [bg, chrome.line] {
                    let m = Marks::on(backing, cursor, &chrome);
                    for (label, c) in [
                        ("success", m.success),
                        ("failure", m.failure),
                        ("running", m.running),
                    ] {
                        let r = contrast_ratio(c, backing);
                        assert!(
                            r >= ACCENT_MIN,
                            "{label} {c:06x} on {backing:06x} (bg {bg:06x}) = {r:.2}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_visible_theme_cursor_marks_running_commands() {
        let theme = Theme {
            bg: 0x777777,
            cursor: 0xFFFFFF,
            ..Theme::default()
        };
        let m = Marks::on(theme.bg, theme.cursor, &Chrome::from_theme(&theme));
        assert_eq!(m.running, 0xFFFFFF);
    }

    /// The review case: a black cursor clears 3:1 on a #747474 background but
    /// not on the dark divider, so a split pane's running mark must differ.
    #[test]
    fn split_pane_marks_resolve_against_the_divider() {
        let theme = Theme {
            bg: 0x747474,
            cursor: 0x000000,
            ..Theme::default()
        };
        let chrome = Chrome::from_theme(&theme);
        let split = Marks::on(chrome.line, theme.cursor, &chrome);
        assert_ne!(split.running, 0x000000);
        assert!(contrast_ratio(split.running, chrome.line) >= ACCENT_MIN);
    }

    /// Pressed controls draw on `line` with full text (D43); slate would fail.
    #[test]
    fn pressed_text_is_legible_on_line() {
        for pack in [DARK, LIGHT] {
            let r = contrast_ratio(pack.bone, pack.line);
            assert!(r >= TEXT_MIN, "text on line {:06x} = {r:.2}", pack.line);
        }
    }

    #[test]
    fn a_bare_control_holds_three_to_one_on_the_strip() {
        for bg in [0x101010, 0xF0F0F0] {
            let c = Chrome::from_theme(&Theme {
                bg,
                ..Theme::default()
            });
            let r = contrast_ratio(c.control, c.frame);
            assert!(r >= ACCENT_MIN, "control on frame = {r:.2}");
        }
        assert_eq!(Chrome::from_theme(&Theme::default()).control, DARK.dim);
    }

    #[test]
    fn dark_and_light_backgrounds_pick_their_pack() {
        let dark = Chrome::from_theme(&Theme {
            bg: 0x101010,
            ..Theme::default()
        });
        let light = Chrome::from_theme(&Theme {
            bg: 0xF0F0F0,
            ..Theme::default()
        });
        assert_eq!(dark.frame, DARK.frame);
        assert_eq!(light.frame, LIGHT.frame);
    }

    #[test]
    fn a_legible_theme_accent_is_kept() {
        let theme = Theme {
            bg: 0x101010,
            cursor: 0xE0C060,
            ..Theme::default()
        };
        assert_eq!(Chrome::from_theme(&theme).accent, 0xE0C060);
    }

    #[test]
    fn an_illegible_theme_accent_falls_back_to_verdigris() {
        // Dark grey cursor on the dark pack: under 3:1 on every surface.
        let dark = Theme {
            bg: 0x101010,
            cursor: 0x303030,
            ..Theme::default()
        };
        assert_eq!(Chrome::from_theme(&dark).accent, DARK.verdigris);
        let light = Theme {
            bg: 0xF0F0F0,
            cursor: 0xF8F8F8,
            ..Theme::default()
        };
        assert_eq!(Chrome::from_theme(&light).accent, LIGHT.verdigris);
    }

    #[test]
    fn status_colours_ignore_the_theme_palette() {
        let mut theme = Theme {
            bg: 0x101010,
            ..Theme::default()
        };
        theme.palette16[1] = 0x00FF00;
        theme.palette16[2] = 0xFF0000;
        let c = Chrome::from_theme(&theme);
        assert_eq!((c.success, c.failure), (DARK.verdigris, DARK.oxide));
    }
}
