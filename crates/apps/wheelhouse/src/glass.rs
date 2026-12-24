//! How a hosted tab's scene becomes pixels: the CPU backend, or, with the
//! `gpu` feature, the wgpu one with the CPU backend as the fallback (card
//! #1833). Shared by every tab that draws glass chrome (cards #1833, #1947).

use rusty_board_ui::Flags;
use rusty_term::gui::{Pixmap, Scene, UiText};

/// Set to `0` to keep the CPU backend even where a GPU is found.
#[cfg(feature = "gpu")]
const SWITCH: &str = "WHEELHOUSE_GPU";

/// Set to `0` for plain opaque tabs (no glass chrome).
const GLASS: &str = "WHEELHOUSE_GLASS";

/// Set to `1` to make the glass chrome opaque (reduced transparency), on top
/// of what the config and the OS ask for (`rusty_term::gui::glass_flags`).
const REDUCE_TRANSPARENCY: &str = "WHEELHOUSE_REDUCE_TRANSPARENCY";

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
}

/// Whether the GPU has been tried, and with what result.
#[cfg(feature = "gpu")]
enum Gpu {
    Untried,
    Ready(Box<dyn Draw>),
    /// No adapter, or one that failed: draw on the CPU from here on.
    Off,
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
        if let Some(pixmap) = self.on_gpu(scene, size, font) {
            return pixmap;
        }
        let mut out = Pixmap::clear(size.0, size.1);
        scene.paint(&mut out, font);
        out
    }

    /// Open the GPU the first time it is wanted; say why not, once.
    #[cfg(feature = "gpu")]
    fn try_gpu(&mut self) {
        if matches!(self.gpu, Gpu::Untried) {
            self.gpu = match rusty_render_wgpu::Gpu::headless(rusty_render_wgpu::Backends::all()) {
                Ok(g) => Gpu::Ready(Box::new(g)),
                Err(e) => {
                    eprintln!("wheelhouse: {} on the CPU: {e}", self.tab);
                    Gpu::Off
                }
            };
        }
    }

    /// The GPU's painting, or `None` to use the CPU's (and say why, once).
    #[cfg(feature = "gpu")]
    fn on_gpu(&mut self, scene: &Scene, size: (usize, usize), font: &mut UiText) -> Option<Pixmap> {
        self.try_gpu();
        let Gpu::Ready(gpu) = &mut self.gpu else {
            return None;
        };
        match gpu.draw(scene, size, font) {
            Ok(pixmap) => Some(pixmap),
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
}
