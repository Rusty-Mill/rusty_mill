//! How the board tab becomes pixels: the CPU backend, or, with the `gpu`
//! feature, the wgpu one with the CPU backend as the fallback (card #1833).

use rusty_board_ui::Flags;
use rusty_board_ui::paint::paint_with;
use rusty_board_ui::tab::Shown;
use rusty_term::gui::{Pixmap, Skin, UiText};

/// Set to `0` to keep the CPU backend even where a GPU is found.
#[cfg(feature = "gpu")]
const SWITCH: &str = "WHEELHOUSE_GPU";

/// Set to `0` for the plain opaque board (no glass chrome).
const GLASS: &str = "WHEELHOUSE_GLASS";

/// Set to `1` to make the glass chrome opaque (reduced transparency), on top
/// of what the config and the OS ask for (`rusty_term::gui::glass_flags`).
const REDUCE_TRANSPARENCY: &str = "WHEELHOUSE_REDUCE_TRANSPARENCY";

/// The glass chrome flags for the board, or `None` for the plain opaque
/// board: `base` (from the config and the OS) plus what the environment asks
/// for. Glass is the board's look (D1131) unless switched off.
fn glass_flags(base: Flags, get: impl Fn(&str) -> Option<String>) -> Option<Flags> {
    let is = |name: &str, want: &str| get(name).is_some_and(|v| v == want);
    (!is(GLASS, "0")).then(|| Flags {
        reduce_transparency: base.reduce_transparency || is(REDUCE_TRANSPARENCY, "1"),
        ..base
    })
}

/// A GPU painter of the board. Its draw is bounded (the real one gives up
/// after a time limit), so a stalled driver costs one frame, not the window.
#[cfg(feature = "gpu")]
trait Draw {
    fn draw(
        &mut self,
        what: &Shown,
        skip: usize,
        look: Skin,
        glass: Option<Flags>,
        font: &mut UiText,
        view: (f32, f32),
    ) -> Result<Pixmap, String>;

    /// The adapter is a software rasteriser: the CPU still does the drawing.
    fn software(&self) -> bool {
        false
    }
}

#[cfg(feature = "gpu")]
impl Draw for rusty_render_wgpu::Gpu {
    fn draw(
        &mut self,
        what: &Shown,
        skip: usize,
        look: Skin,
        glass: Option<Flags>,
        font: &mut UiText,
        view: (f32, f32),
    ) -> Result<Pixmap, String> {
        let (scene, size) = rusty_board_ui::paint::scene_with(what, skip, look, glass, font, view);
        self.paint(&scene, font, size, None)
            .map_err(|e| e.to_string())
    }

    fn software(&self) -> bool {
        self.is_software()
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

pub(super) struct Raster {
    /// Glass chrome and how it is shaped; `None` is the plain opaque board.
    glass: Option<Flags>,
    #[cfg(feature = "gpu")]
    gpu: Gpu,
}

impl Raster {
    pub fn new(base: Flags) -> Self {
        Self {
            glass: glass_flags(base, |k| std::env::var(k).ok()),
            #[cfg(feature = "gpu")]
            gpu: if std::env::var(SWITCH).is_ok_and(|v| v == "0") {
                Gpu::Off
            } else {
                Gpu::Untried
            },
        }
    }

    /// What draws the board now: `GPU`, or `CPU` when there is no adapter, it
    /// is switched off, or it failed, and `CPU (software)` when the adapter
    /// is a software rasteriser (lavapipe, WARP). Tries the GPU first if it is untried, so
    /// the answer is the one the next painting will use.
    /// The glass chrome flags, `None` for the plain board.
    pub fn glass(&self) -> Option<Flags> {
        self.glass
    }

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

    /// The tab on a fresh pixmap.
    pub fn paint(
        &mut self,
        what: &Shown,
        skip: usize,
        look: Skin,
        font: &mut UiText,
        view: (f32, f32),
    ) -> Pixmap {
        #[cfg(feature = "gpu")]
        if let Some(pixmap) = self.on_gpu(what, skip, look, font, view) {
            return pixmap;
        }
        paint_with(what, skip, look, self.glass, font, view)
    }

    /// Open the GPU the first time it is wanted; say why not, once.
    #[cfg(feature = "gpu")]
    fn try_gpu(&mut self) {
        if matches!(self.gpu, Gpu::Untried) {
            self.gpu = match rusty_render_wgpu::Gpu::headless(rusty_render_wgpu::Backends::all()) {
                Ok(g) => Gpu::Ready(Box::new(g)),
                Err(e) => {
                    eprintln!("wheelhouse: board on the CPU: {e}");
                    Gpu::Off
                }
            };
        }
    }

    /// The GPU's painting, or `None` to use the CPU's (and say why, once).
    #[cfg(feature = "gpu")]
    fn on_gpu(
        &mut self,
        what: &Shown,
        skip: usize,
        look: Skin,
        font: &mut UiText,
        view: (f32, f32),
    ) -> Option<Pixmap> {
        self.try_gpu();
        let Gpu::Ready(gpu) = &mut self.gpu else {
            return None;
        };
        match gpu.draw(what, skip, look, self.glass, font, view) {
            Ok(pixmap) => Some(pixmap),
            Err(e) => {
                eprintln!("wheelhouse: board back on the CPU: {e}");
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
    use rusty_board_ui::tab::Tab;
    use rusty_term::core::Theme;
    use rusty_term::gui::Chrome;

    fn chrome() -> Chrome {
        Chrome::from_theme(&Theme::default())
    }

    #[test]
    fn the_cpu_raster_is_the_painter() {
        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        let mut raster = Raster::new(Flags::default());
        raster.glass = None;
        #[cfg(feature = "gpu")]
        {
            raster.gpu = Gpu::Off;
        }
        let got = raster.paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        let want = rusty_board_ui::paint::paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        assert_eq!(got, want);
    }

    /// Glass is the board's look unless the environment says otherwise.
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

    /// The raster says what it draws with: the CPU when the GPU is off.
    #[test]
    fn the_raster_names_its_backend() {
        let mut raster = Raster::new(Flags::default());
        #[cfg(feature = "gpu")]
        {
            raster.gpu = Gpu::Off;
        }
        assert_eq!(raster.backend(), "CPU");
        #[cfg(feature = "gpu")]
        {
            struct Fake;
            impl Draw for Fake {
                fn draw(
                    &mut self,
                    _: &Shown,
                    _: usize,
                    _: Skin,
                    _: Option<Flags>,
                    _: &mut UiText,
                    _: (f32, f32),
                ) -> Result<Pixmap, String> {
                    Err("unused".into())
                }
            }
            raster.gpu = Gpu::Ready(Box::new(Fake));
            assert_eq!(raster.backend(), "GPU");
            struct Soft;
            impl Draw for Soft {
                fn draw(
                    &mut self,
                    _: &Shown,
                    _: usize,
                    _: Skin,
                    _: Option<Flags>,
                    _: &mut UiText,
                    _: (f32, f32),
                ) -> Result<Pixmap, String> {
                    Err("unused".into())
                }
                fn software(&self) -> bool {
                    true
                }
            }
            raster.gpu = Gpu::Ready(Box::new(Soft));
            assert_eq!(raster.backend(), "CPU (software)");
        }
    }

    /// The glass board is the glass painter, not the plain one.
    #[test]
    fn the_cpu_raster_paints_glass_chrome_when_on() {
        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        let mut raster = Raster::new(Flags::default());
        raster.glass = Some(Flags::default());
        #[cfg(feature = "gpu")]
        {
            raster.gpu = Gpu::Off;
        }
        let got = raster.paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        let plain =
            rusty_board_ui::paint::paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        assert_ne!(got.fingerprint(), plain.fingerprint());
    }

    /// With the feature on, a failed or absent GPU falls back to the same
    /// pixels; with one, they match to within a level of rounding.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_gpu_raster_matches_the_cpu_painter_or_falls_back() {
        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        // The plain board: glass differs between the backends by design (the
        // GPU blurs and bends, the CPU draws the translucent fill), and the
        // glass pass has its own goldens in rusty_render_wgpu.
        let mut raster = Raster::new(Flags::default());
        raster.glass = None;
        let got = raster.paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        let want = rusty_board_ui::paint::paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        assert_eq!((got.width, got.height), (want.width, want.height));
        let worst = got
            .pixels()
            .iter()
            .zip(want.pixels())
            // A see-through pixel has its top byte set: skip the corner pixels
            // of almost no coverage that may differ on it.
            .filter(|(a, b)| **a >> 24 == **b >> 24)
            .map(|(a, b)| {
                (0..3)
                    .map(|s| ((a >> (8 * s)) & 255).abs_diff((b >> (8 * s)) & 255))
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0);
        assert!(worst <= 2, "off by {worst}");
    }

    /// The glass board through the real raster (the GPU where there is one, the
    /// CPU's translucent fill otherwise): the glass is on the chrome bars and
    /// nowhere else. Below the bars the pixels are the plain board's, to within
    /// a level of rounding, and in the bars they differ (card #1885).
    #[cfg(feature = "gpu")]
    #[test]
    fn the_glass_board_differs_from_the_plain_one_only_in_the_chrome_bars() {
        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        let mut glass = Raster::new(Flags::default());
        glass.glass = Some(Flags::default());
        let got = glass.paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        let mut plain = Raster::new(Flags::default());
        plain.glass = None;
        let want = plain.paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        assert_eq!((got.width, got.height), (want.width, want.height));
        // The chrome bars at scale 1, pinned here and not read from the
        // scene: inside the 16 px panel margin, the header (40 px) and the
        // column strip (32 px) under it, full width. A content row that
        // gained glass must not widen them.
        let w = got.width;
        let margin = 16;
        let in_bar = |i: usize| {
            let (x, y) = (i % w, i / w);
            (margin..w - margin).contains(&x) && (16..88).contains(&y)
        };
        let off = |a: u32, b: u32| {
            (0..4)
                .map(|s| ((a >> (8 * s)) & 255).abs_diff((b >> (8 * s)) & 255))
                .max()
                .unwrap_or(0)
        };
        // Every channel, alpha included, outside the bars: nothing moved.
        let content: Vec<usize> = (0..got.pixels().len()).filter(|&i| !in_bar(i)).collect();
        assert!(content.len() > got.pixels().len() / 2, "no content region");
        let worst = content
            .iter()
            .map(|&i| off(got.pixels()[i], want.pixels()[i]))
            .max()
            .unwrap_or(0);
        assert!(worst <= 2, "glass changed the content area by {worst}");
        assert_eq!(
            (got.opacity, got.see_through),
            (want.opacity, want.see_through)
        );
        let shown = content.iter().filter(|&&i| got.pixels()[i] >> 24 == 0);
        assert!(
            shown.count() > content.len() / 2,
            "the content area is mostly see-through"
        );
        // Each bar changed, on its own.
        for (name, rows) in [("header", 16..56), ("column strip", 56..88)] {
            let moved = (rows.start * w..rows.end * w)
                .filter(|&i| in_bar(i) && off(got.pixels()[i], want.pixels()[i]) > 2)
                .count();
            assert!(moved > 0, "the glass {name} drew nothing different");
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
                _: &Shown,
                _: usize,
                _: Skin,
                _: Option<Flags>,
                _: &mut UiText,
                _: (f32, f32),
            ) -> Result<Pixmap, String> {
                self.0.set(self.0.get() + 1);
                Err("the GPU did not finish in time".into())
            }
        }

        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        let (calls, dropped) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        let mut raster = Raster::new(Flags::default());
        raster.gpu = Gpu::Ready(Box::new(Stalled(Rc::clone(&calls), Rc::clone(&dropped))));
        let want = paint_with(
            &tab.shown(),
            0,
            Skin::new(&c, 1.0),
            raster.glass,
            &mut ui,
            view,
        );
        for _ in 0..3 {
            let got = raster.paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
            assert_eq!(got, want, "a CPU frame");
        }
        assert_eq!(calls.get(), 1, "later paints never ask the GPU again");
        assert!(matches!(raster.gpu, Gpu::Off));
        assert!(
            !dropped.get(),
            "the stalled renderer is not torn down on the paint path"
        );
    }
}
