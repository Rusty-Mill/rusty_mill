//! How a hosted tab's scene becomes pixels: the CPU backend, or, with the
//! `gpu` feature, the wgpu one with the CPU backend as the fallback (card
//! #1833). Shared by every tab that draws glass chrome (cards #1833, #1947).

use rusty_board_ui::Flags;
use rusty_term::gui::{Chrome, Material, Pixmap, Scene, UiText};

/// Set to `0` to keep the CPU backend even where a GPU is found.
#[cfg(feature = "gpu")]
const SWITCH: &str = "WHEELHOUSE_GPU";

/// Set to `0` for plain opaque tabs (no glass chrome).
const GLASS: &str = "WHEELHOUSE_GLASS";

/// Set to `1` to make the glass chrome opaque (reduced transparency), on top
/// of what the config and the OS ask for (`rusty_term::gui::glass_flags`).
const REDUCE_TRANSPARENCY: &str = "WHEELHOUSE_REDUCE_TRANSPARENCY";

/// How much of the wash the fill of a glass bar hides. `Chrome::glass` holds
/// 4.5:1 over pure white, which these bars never sit on (their backdrop is the
/// wash), so their fill is thinner and the wash shows (Nano, 2026-12-26: glass
/// "has never looked like anything"). Text on them is `text` ink.
const BAR_OPACITY: f32 = 0.7;

/// The material of a glass bar of `chrome` under `flags`: `Chrome::glass`
/// with a thinner fill, and still opaque where the flags ask for it.
pub(crate) fn bar_material(chrome: &Chrome, flags: Flags) -> Material {
    let m = chrome.glass(flags);
    // Opaque (reduced transparency, high contrast) stays opaque.
    if m.opacity >= 1.0 {
        return m;
    }
    Material {
        opacity: m.opacity.min(BAR_OPACITY),
        ..m
    }
}

/// The glass chrome flags for a tab, or `None` for the plain opaque tab:
/// `base` (from the config and the OS) plus what the environment asks for.
/// Glass is the tabs' look (D1131) unless switched off.
pub(crate) fn glass_flags(base: Flags, get: impl Fn(&str) -> Option<String>) -> Option<Flags> {
    let is = |name: &str, want: &str| get(name).is_some_and(|v| v == want);
    (!is(GLASS, "0")).then(|| Flags {
        reduce_transparency: base.reduce_transparency || is(REDUCE_TRANSPARENCY, "1"),
        ..base
    })
}

/// The `[wheelhouse]` section and the key an opted-in content panel's opacity
/// is set under, there for every tab or in a tab's own section (`[board]`,
/// `[portfolio]`, `[lel]`) for that tab (D1142). Absent means opaque.
const PANEL_SECTION: &str = "wheelhouse";
const PANEL_KEY: &str = "panel_opacity";

/// The opacity `tab`'s content panel is asked to have, from `get(section,
/// key)` over the config's hosted sections: the tab's own `panel_opacity`,
/// else the `[wheelhouse]` one, else 1.0 (opaque, the default of D1132). The
/// value is a quoted number from 0.0 to 1.0. It is the request: the painter
/// clamps it to the tested floor (`Chrome::panel`), so a value below the floor
/// reads as the floor. A bad value is an error naming its section, for the
/// caller to say once and then keep the panel opaque.
pub fn panel_opacity<'a>(
    get: impl Fn(&str, &str) -> Option<&'a str>,
    tab: &str,
) -> Result<f32, String> {
    let Some((section, text)) = [tab, PANEL_SECTION]
        .into_iter()
        .find_map(|s| get(s, PANEL_KEY).map(|v| (s, v)))
    else {
        return Ok(1.0);
    };
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|v| (0.0..=1.0).contains(v))
        .ok_or_else(|| format!("[{section}] {PANEL_KEY}: `{text}` is not a number from 0 to 1"))
}

/// A GPU painter of a scene. Its draw is bounded (the real one gives up
/// after a time limit), so a stalled driver costs one frame, not the window.
#[cfg(feature = "gpu")]
trait Draw {
    fn draw(
        &mut self,
        scene: &Scene,
        size: (usize, usize),
        font: &mut UiText,
    ) -> Result<Pixmap, String>;

    /// The adapter is a software rasteriser: the CPU still does the drawing.
    fn software(&self) -> bool {
        false
    }

    /// Note how long a frame took, so the renderer can step its quality down.
    fn took(&mut self, _: std::time::Duration) {}

    /// Whether an opted-in content panel may still be glass (the quality step
    /// gives panels up before chrome).
    fn panels(&self) -> bool {
        true
    }
}

#[cfg(feature = "gpu")]
impl Draw for rusty_render_wgpu::Gpu {
    fn draw(
        &mut self,
        scene: &Scene,
        size: (usize, usize),
        font: &mut UiText,
    ) -> Result<Pixmap, String> {
        self.paint(scene, font, size, None)
            .map_err(|e| e.to_string())
    }

    fn software(&self) -> bool {
        self.is_software()
    }

    fn took(&mut self, took: std::time::Duration) {
        self.frame_took(took);
    }

    fn panels(&self) -> bool {
        self.quality().panels()
    }
}

/// Whether the GPU has been tried, and with what result.
#[cfg(feature = "gpu")]
enum Gpu {
    Untried,
    Ready(Box<dyn Draw>),
    /// No adapter, or one that failed: draw on the CPU from here on.
    Off,
}

/// How whoever paints a tab draws its opted-in content panel (D1142).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "gpu"), allow(dead_code))]
pub(crate) enum Panel {
    /// On the GPU with the backdrop blurred: the lowest floor.
    Blurred,
    /// With a translucent fill and no blur (the CPU path): a higher floor.
    Plain,
    /// Opaque: the quality step has given panels up.
    Off,
}

impl Panel {
    /// The panel material for a panel asked to be `asked` opaque under
    /// `glass`, or `None` for the plain opaque panel.
    pub fn material(self, chrome: &Chrome, glass: Option<Flags>, asked: f32) -> Option<Material> {
        let blurred = match self {
            Self::Off => return None,
            Self::Blurred => true,
            Self::Plain => false,
        };
        glass.and_then(|f| chrome.panel(f, asked, blurred))
    }
}

/// Paints scenes for one tab, on the GPU where there is one.
pub(crate) struct Raster {
    /// What the tab names itself in its notes ("board", "portfolio").
    #[cfg(feature = "gpu")]
    tab: &'static str,
    /// Glass chrome and how it is shaped; `None` is the plain opaque tab.
    glass: Option<Flags>,
    #[cfg(feature = "gpu")]
    gpu: Gpu,
}

impl Raster {
    pub fn new(tab: &'static str, base: Flags) -> Self {
        #[cfg(not(feature = "gpu"))]
        let _ = tab;
        Self {
            #[cfg(feature = "gpu")]
            tab,
            glass: glass_flags(base, |k| std::env::var(k).ok()),
            #[cfg(feature = "gpu")]
            gpu: if std::env::var(SWITCH).is_ok_and(|v| v == "0") {
                Gpu::Off
            } else {
                Gpu::Untried
            },
        }
    }

    /// This raster with `glass` as its chrome flags (tests).
    #[cfg(test)]
    pub(crate) fn with_glass(mut self, glass: Option<Flags>) -> Self {
        self.glass = glass;
        self
    }

    /// This raster never opening a GPU (tests).
    #[cfg(test)]
    pub(crate) fn without_gpu(self) -> Self {
        #[cfg(feature = "gpu")]
        return Self {
            gpu: Gpu::Off,
            ..self
        };
        #[cfg(not(feature = "gpu"))]
        self
    }

    /// This raster with a GPU that fails every draw (tests of the fallback).
    #[cfg(all(test, feature = "gpu"))]
    pub(crate) fn with_failing_gpu(self) -> Self {
        struct Failing;
        impl Draw for Failing {
            fn draw(
                &mut self,
                _: &Scene,
                _: (usize, usize),
                _: &mut UiText,
            ) -> Result<Pixmap, String> {
                Err("device lost".into())
            }
        }
        Self {
            gpu: Gpu::Ready(Box::new(Failing)),
            ..self
        }
    }

    /// This raster with a GPU that draws blank and counts the frames it is
    /// told the time of (tests of which frames feed the quality step).
    #[cfg(all(test, feature = "gpu"))]
    pub(crate) fn with_timing_gpu(
        self,
        timed: std::sync::Arc<std::sync::atomic::AtomicU32>,
    ) -> Self {
        struct Timing(std::sync::Arc<std::sync::atomic::AtomicU32>);
        impl Draw for Timing {
            fn draw(
                &mut self,
                _: &Scene,
                size: (usize, usize),
                _: &mut UiText,
            ) -> Result<Pixmap, String> {
                Ok(Pixmap::clear(size.0, size.1))
            }
            fn took(&mut self, _: std::time::Duration) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
        Self {
            gpu: Gpu::Ready(Box::new(Timing(timed))),
            ..self
        }
    }

    /// The glass chrome flags, `None` for the plain tab.
    pub fn glass(&self) -> Option<Flags> {
        self.glass
    }

    /// What draws now: `GPU`, or `CPU` when there is no adapter, it is
    /// switched off, or it failed, and `CPU (software)` when the adapter is a
    /// software rasteriser (lavapipe, WARP). Tries the GPU first if it is
    /// untried, so the answer is the one the next painting will use.
    pub fn backend(&mut self) -> &'static str {
        #[cfg(feature = "gpu")]
        {
            self.try_gpu();
            if let Gpu::Ready(gpu) = &self.gpu {
                return if gpu.software() {
                    "CPU (software)"
                } else {
                    "GPU"
                };
            }
        }
        "CPU"
    }

    /// `scene`, `size` px, on a fresh pixmap.
    pub fn paint(&mut self, scene: &Scene, size: (usize, usize), font: &mut UiText) -> Pixmap {
        #[cfg(feature = "gpu")]
        if let Some(pixmap) = self.on_gpu(scene, size, font, false) {
            return pixmap;
        }
        let mut out = Pixmap::clear(size.0, size.1);
        scene.paint(&mut out, font);
        out
    }

    /// A picture of a scene that depends on who draws it, such as an opted-in
    /// panel's opacity floor (D1142): `scene_for(panel, font)` is asked for
    /// the GPU's scene first (`Blurred`, or `Off` once the quality step has
    /// given panels up), and again for the CPU's (`Plain`) when there is no
    /// GPU or it fails, so the first fallback frame is already the CPU's.
    /// GPU frames are timed here, for that step: only a tab that opted a
    /// panel in is timed.
    pub fn paint_for(
        &mut self,
        font: &mut UiText,
        mut scene_for: impl FnMut(Panel, &mut UiText) -> (Scene, (usize, usize)),
    ) -> Pixmap {
        #[cfg(feature = "gpu")]
        if self.gpu_ready() {
            let how = if self.gpu_panels() {
                Panel::Blurred
            } else {
                Panel::Off
            };
            let (scene, size) = scene_for(how, font);
            if let Some(pixmap) = self.on_gpu(&scene, size, font, true) {
                return pixmap;
            }
        }
        let (scene, size) = scene_for(Panel::Plain, font);
        let mut out = Pixmap::clear(size.0, size.1);
        scene.paint(&mut out, font);
        out
    }

    /// Whether the GPU still draws opted-in panels as glass.
    #[cfg(feature = "gpu")]
    fn gpu_panels(&self) -> bool {
        matches!(&self.gpu, Gpu::Ready(gpu) if gpu.panels())
    }

    /// Whether a GPU is open (trying it first if it is untried).
    #[cfg(feature = "gpu")]
    fn gpu_ready(&mut self) -> bool {
        self.try_gpu();
        matches!(self.gpu, Gpu::Ready(_))
    }

    /// Open the GPU the first time it is wanted; say why not, once.
    #[cfg(feature = "gpu")]
    fn try_gpu(&mut self) {
        if matches!(self.gpu, Gpu::Untried) {
            self.gpu = match rusty_render_wgpu::Gpu::headless(rusty_render_wgpu::Backends::all()) {
                Ok(g) => {
                    eprintln!("wheelhouse: {} on the GPU: {}", self.tab, g.adapter_name());
                    Gpu::Ready(Box::new(g))
                }
                Err(e) => {
                    eprintln!("wheelhouse: {} on the CPU: {e}", self.tab);
                    Gpu::Off
                }
            };
        }
    }

    /// The GPU's painting, or `None` to use the CPU's (and say why, once).
    #[cfg(feature = "gpu")]
    fn on_gpu(
        &mut self,
        scene: &Scene,
        size: (usize, usize),
        font: &mut UiText,
        timed: bool,
    ) -> Option<Pixmap> {
        self.try_gpu();
        let Gpu::Ready(gpu) = &mut self.gpu else {
            return None;
        };
        let start = std::time::Instant::now();
        match gpu.draw(scene, size, font) {
            Ok(pixmap) => {
                if timed {
                    gpu.took(start.elapsed());
                }
                Some(pixmap)
            }
            Err(e) => {
                eprintln!("wheelhouse: {} back on the CPU: {e}", self.tab);
                // Never dropped here: wgpu's queue drop waits for the device
                // to go idle, without a limit, which a stalled driver would
                // never do. The renderer is leaked, once, with the process.
                if let Gpu::Ready(dead) = std::mem::replace(&mut self.gpu, Gpu::Off) {
                    std::mem::forget(dead);
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_term::gui::{Node, Rect, compose};

    fn scene(font: &UiText) -> (Scene, (usize, usize)) {
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 16.0,
            h: 12.0,
        };
        let tree = Node::column().fill(0x336699, 2.0);
        (compose(&tree, whole, font).scene, (16, 12))
    }

    fn cpu() -> Raster {
        Raster::new("test", Flags::default())
            .with_glass(None)
            .without_gpu()
    }

    /// Glass is the tabs' look unless the environment says otherwise.
    #[test]
    fn glass_is_on_unless_switched_off_and_opaque_when_reduced() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        let base = Flags::default();
        assert_eq!(glass_flags(base, env(&[])), Some(base));
        assert_eq!(glass_flags(base, env(&[(GLASS, "0")])), None);
        assert_eq!(glass_flags(base, env(&[(GLASS, "1")])), Some(base));
        let reduced = glass_flags(base, env(&[(REDUCE_TRANSPARENCY, "1")]));
        assert!(reduced.is_some_and(|f| f.reduce_transparency));
        let kept = glass_flags(base, env(&[(REDUCE_TRANSPARENCY, "0")]));
        assert!(kept.is_some_and(|f| !f.reduce_transparency));
        // What the config and the OS ask for is kept, and the environment adds to it.
        let os = Flags {
            high_contrast: true,
            ..base
        };
        assert_eq!(glass_flags(os, env(&[])), Some(os));
        let both = glass_flags(os, env(&[(REDUCE_TRANSPARENCY, "1")]));
        assert!(both.is_some_and(|f| f.high_contrast && f.reduce_transparency));
    }

    fn sections<'a>(
        pairs: &'a [(&'a str, &'a str)],
    ) -> impl Fn(&str, &str) -> Option<&'a str> + 'a {
        move |s, k| {
            pairs
                .iter()
                .find(|(at, _)| *at == format!("{s}.{k}"))
                .map(|(_, v)| *v)
        }
    }

    /// Opaque unless asked; a tab's own value beats the shared one.
    #[test]
    fn the_panel_opacity_is_the_tabs_else_the_shared_else_opaque() {
        let none = sections(&[]);
        assert_eq!(panel_opacity(none, "board"), Ok(1.0));
        let shared = [("wheelhouse.panel_opacity", "0.8")];
        assert_eq!(panel_opacity(sections(&shared), "board"), Ok(0.8));
        let both = [
            ("wheelhouse.panel_opacity", "0.8"),
            ("board.panel_opacity", " 0.9 "),
        ];
        assert_eq!(panel_opacity(sections(&both), "board"), Ok(0.9));
        assert_eq!(panel_opacity(sections(&both), "portfolio"), Ok(0.8));
    }

    /// A value that is not 0 to 1 is an error that names where it is, never
    /// a silent opaque (and never a NaN or infinity into the painter).
    #[test]
    fn a_bad_panel_opacity_is_an_error_naming_its_section() {
        for bad in ["", "glass", "1.5", "-0.1", "NaN", "inf"] {
            let pairs = [("board.panel_opacity", bad)];
            let got = panel_opacity(sections(&pairs), "board");
            assert!(
                got.as_ref()
                    .is_err_and(|e| e.starts_with("[board] panel_opacity")),
                "{bad:?}: {got:?}"
            );
        }
        let pairs = [("wheelhouse.panel_opacity", "x")];
        let got = panel_opacity(sections(&pairs), "lel");
        assert!(got.is_err_and(|e| e.starts_with("[wheelhouse] panel_opacity")));
        for ok in ["0", "0.0", "1", "1.0"] {
            let pairs = [("lel.panel_opacity", ok)];
            assert!(panel_opacity(sections(&pairs), "lel").is_ok(), "{ok}");
        }
    }

    /// The CPU raster is the scene's own CPU painting.
    #[test]
    fn the_cpu_raster_is_the_scene_painter() {
        let mut ui = UiText::embedded().expect("fonts");
        let (scene, size) = scene(&ui);
        let got = cpu().paint(&scene, size, &mut ui);
        let mut want = Pixmap::clear(size.0, size.1);
        scene.paint(&mut want, &mut ui);
        assert_eq!(got, want);
    }

    /// The raster says what it draws with: the CPU when the GPU is off.
    #[test]
    fn the_raster_names_its_backend() {
        let mut raster = cpu();
        assert_eq!(raster.backend(), "CPU");
        #[cfg(feature = "gpu")]
        {
            struct Fake(bool);
            impl Draw for Fake {
                fn draw(
                    &mut self,
                    _: &Scene,
                    _: (usize, usize),
                    _: &mut UiText,
                ) -> Result<Pixmap, String> {
                    Err("unused".into())
                }
                fn software(&self) -> bool {
                    self.0
                }
            }
            raster.gpu = Gpu::Ready(Box::new(Fake(false)));
            assert_eq!(raster.backend(), "GPU");
            raster.gpu = Gpu::Ready(Box::new(Fake(true)));
            assert_eq!(raster.backend(), "CPU (software)");
        }
    }

    /// A GPU that never finishes is an error from its bounded draw: that
    /// frame is the CPU's, and so is every later one.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_stalled_gpu_costs_one_cpu_frame_and_then_stays_off() {
        use std::cell::Cell;
        use std::rc::Rc;

        /// Stalls like a stuck driver, and blocks (here: records) if dropped.
        struct Stalled(Rc<Cell<usize>>, Rc<Cell<bool>>);
        impl Drop for Stalled {
            fn drop(&mut self) {
                self.1.set(true);
            }
        }
        impl Draw for Stalled {
            fn draw(
                &mut self,
                _: &Scene,
                _: (usize, usize),
                _: &mut UiText,
            ) -> Result<Pixmap, String> {
                self.0.set(self.0.get() + 1);
                Err("the GPU did not finish in time".into())
            }
        }

        let mut ui = UiText::embedded().expect("fonts");
        let (scene, size) = scene(&ui);
        let (calls, dropped) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        let mut raster = cpu();
        raster.gpu = Gpu::Ready(Box::new(Stalled(Rc::clone(&calls), Rc::clone(&dropped))));
        let mut want = Pixmap::clear(size.0, size.1);
        scene.paint(&mut want, &mut ui);
        for _ in 0..3 {
            assert_eq!(raster.paint(&scene, size, &mut ui), want, "a CPU frame");
        }
        assert_eq!(calls.get(), 1, "later paints never ask the GPU again");
        assert!(matches!(raster.gpu, Gpu::Off));
        assert!(
            !dropped.get(),
            "the stalled renderer is not torn down on the paint path"
        );
    }

    /// A panel is a material only where the painter can draw it, at that
    /// painter's floor, and never under the flags.
    #[test]
    fn a_panel_material_follows_who_draws_it_and_the_flags() {
        let chrome = Chrome::from_theme(&rusty_term::core::Theme::default());
        let on = Some(Flags::default());
        let opacity = |p: Panel| p.material(&chrome, on, 0.1).map(|m| m.opacity);
        assert_eq!(opacity(Panel::Blurred), Some(0.75));
        assert_eq!(opacity(Panel::Plain), Some(0.9));
        assert_eq!(opacity(Panel::Off), None);
        assert_eq!(Panel::Blurred.material(&chrome, None, 0.8), None);
        let off = Some(Flags {
            high_contrast: true,
            ..Flags::default()
        });
        assert_eq!(Panel::Plain.material(&chrome, off, 0.8), None);
    }

    /// Panels are asked as `Blurred` while the GPU keeps glass up, as `Off`
    /// once its quality step has given them up, and the frames are timed;
    /// every other frame is untimed.
    #[cfg(feature = "gpu")]
    #[test]
    fn panels_are_given_up_when_the_gpu_steps_down_and_only_panel_frames_are_timed() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, AtomicU32, Ordering},
        };
        struct Strained(Arc<AtomicBool>, Arc<AtomicU32>);
        impl Draw for Strained {
            fn draw(
                &mut self,
                _: &Scene,
                size: (usize, usize),
                _: &mut UiText,
            ) -> Result<Pixmap, String> {
                Ok(Pixmap::clear(size.0, size.1))
            }
            fn took(&mut self, _: std::time::Duration) {
                self.1.fetch_add(1, Ordering::SeqCst);
            }
            fn panels(&self) -> bool {
                !self.0.load(Ordering::SeqCst)
            }
        }
        let (strained, timed) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU32::new(0)),
        );
        let mut ui = UiText::embedded().expect("fonts");
        let mut raster = cpu();
        raster.gpu = Gpu::Ready(Box::new(Strained(strained.clone(), timed.clone())));
        let mut asked = Vec::new();
        let mut paint = |raster: &mut Raster| {
            raster.paint_for(&mut ui, |how, font| {
                asked.push(how);
                scene(font)
            })
        };
        paint(&mut raster);
        strained.store(true, Ordering::SeqCst);
        paint(&mut raster);
        assert_eq!(asked, [Panel::Blurred, Panel::Off]);
        assert_eq!(timed.load(Ordering::SeqCst), 2, "each panel frame is timed");
        let (scene, size) = scene(&ui);
        raster.paint(&scene, size, &mut ui);
        assert_eq!(timed.load(Ordering::SeqCst), 2, "a plain frame is not");
    }
}
