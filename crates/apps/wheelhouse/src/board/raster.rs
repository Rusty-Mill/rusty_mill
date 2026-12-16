//! How the board tab becomes pixels: the CPU backend, or, with the `gpu`
//! feature, the wgpu one with the CPU backend as the fallback (card #1833).

use rusty_board_ui::paint::paint;
use rusty_board_ui::tab::Shown;
use rusty_term::gui::{Chrome, Pixmap, UiText};

/// Set to `0` to keep the CPU backend even where a GPU is found.
#[cfg(feature = "gpu")]
const SWITCH: &str = "WHEELHOUSE_GPU";

/// Whether the GPU has been tried, and with what result.
#[cfg(feature = "gpu")]
enum Gpu {
    Untried,
    Ready(Box<rusty_render_wgpu::Gpu>),
    /// No adapter, or one that failed: draw on the CPU from here on.
    Off,
}

pub(super) struct Raster {
    #[cfg(feature = "gpu")]
    gpu: Gpu,
}

impl Raster {
    pub fn new() -> Self {
        Self {
            #[cfg(feature = "gpu")]
            gpu: if std::env::var(SWITCH).is_ok_and(|v| v == "0") {
                Gpu::Off
            } else {
                Gpu::Untried
            },
        }
    }

    /// The tab on a fresh pixmap.
    pub fn paint(
        &mut self,
        what: &Shown,
        skip: usize,
        look: (&Chrome, f32),
        font: &mut UiText,
        view: (f32, f32),
    ) -> Pixmap {
        #[cfg(feature = "gpu")]
        if let Some(pixmap) = self.on_gpu(what, skip, look, font, view) {
            return pixmap;
        }
        paint(what, skip, look, font, view)
    }

    /// The GPU's painting, or `None` to use the CPU's (and say why, once).
    #[cfg(feature = "gpu")]
    fn on_gpu(
        &mut self,
        what: &Shown,
        skip: usize,
        look: (&Chrome, f32),
        font: &mut UiText,
        view: (f32, f32),
    ) -> Option<Pixmap> {
        if matches!(self.gpu, Gpu::Untried) {
            self.gpu = match rusty_render_wgpu::Gpu::headless(rusty_render_wgpu::Backends::all()) {
                Ok(g) => Gpu::Ready(Box::new(g)),
                Err(e) => {
                    eprintln!("wheelhouse: board on the CPU: {e}");
                    Gpu::Off
                }
            };
        }
        let Gpu::Ready(gpu) = &mut self.gpu else {
            return None;
        };
        let (scene, size) = rusty_board_ui::paint::scene(what, skip, look, font, view);
        match gpu.paint(&scene, font, size, None) {
            Ok(pixmap) => Some(pixmap),
            Err(e) => {
                eprintln!("wheelhouse: board back on the CPU: {e}");
                self.gpu = Gpu::Off;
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

    fn chrome() -> Chrome {
        Chrome::from_theme(&Theme::default())
    }

    #[test]
    fn the_cpu_raster_is_the_painter() {
        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        let mut raster = Raster::new();
        #[cfg(feature = "gpu")]
        {
            raster.gpu = Gpu::Off;
        }
        let got = raster.paint(&tab.shown(), 0, (&c, 1.0), &mut ui, view);
        let want = paint(&tab.shown(), 0, (&c, 1.0), &mut ui, view);
        assert_eq!(got, want);
    }

    /// With the feature on, a failed or absent GPU falls back to the same
    /// pixels; with one, they match to within a level of rounding.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_gpu_raster_matches_the_cpu_painter_or_falls_back() {
        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        let mut raster = Raster::new();
        let got = raster.paint(&tab.shown(), 0, (&c, 1.0), &mut ui, view);
        let want = paint(&tab.shown(), 0, (&c, 1.0), &mut ui, view);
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
}
