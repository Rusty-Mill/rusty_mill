//! How the board tab becomes pixels: its scene through the shared raster
//! (the CPU backend, or the GPU with the CPU as the fallback; card #1833).

use crate::glass::Raster as Scenes;
use rusty_board_ui::Flags;
use rusty_board_ui::paint::scene_panel;
use rusty_board_ui::tab::Shown;
use rusty_term::gui::{Pixmap, Skin, UiText};

pub(super) struct Raster {
    scenes: Scenes,
    /// The opacity an opted-in content panel is asked to have (D1142); 1.0
    /// is the opaque default.
    panel: f32,
}

impl Raster {
    pub fn new(base: Flags) -> Self {
        Self {
            scenes: Scenes::new("board", base),
            panel: 1.0,
        }
    }

    /// This raster asking `opacity` of the content panel; `Chrome::panel`
    /// clamps it to the tested floor and the flags can still make it opaque.
    pub fn with_panel(self, opacity: f32) -> Self {
        Self {
            panel: opacity,
            ..self
        }
    }

    /// The glass chrome flags, `None` for the plain board.
    pub fn glass(&self) -> Option<Flags> {
        self.scenes.glass()
    }

    /// What draws the board now (see [`Scenes::backend`]).
    pub fn backend(&mut self) -> &'static str {
        self.scenes.backend()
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
        let (glass, asked) = (self.glass(), self.panel);
        // An opaque panel (the default) is not timed: only a tab that opted a
        // panel in may feed the quality step.
        if asked >= 1.0 {
            let (scene, size) = scene_panel(what, skip, look, glass, None, font, view);
            return self.scenes.paint(&scene, size, font);
        }
        // The panel's floor depends on who draws it, so each backend gets its
        // own scene, and a GPU that fails is redrawn at the CPU's floor.
        self.scenes.paint_for(font, |how, font| {
            let panel = how.material(look.chrome, glass, asked);
            scene_panel(what, skip, look, glass, panel, font, view)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_board_ui::tab::Tab;
    use rusty_term::core::Theme;
    use rusty_term::gui::Chrome;

    /// A raster over `scenes` that leaves the content panel opaque.
    fn plain(scenes: Scenes) -> Raster {
        Raster { scenes, panel: 1.0 }
    }

    fn chrome() -> Chrome {
        Chrome::from_theme(&Theme::default())
    }

    /// A raster that never opens a GPU, with `glass` as its chrome flags.
    fn cpu(glass: Option<Flags>) -> Raster {
        plain(
            Scenes::new("board", Flags::default())
                .with_glass(glass)
                .without_gpu(),
        )
    }

    #[test]
    fn the_cpu_raster_is_the_painter() {
        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        let mut raster = cpu(None);
        let got = raster.paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        let want = rusty_board_ui::paint::paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        assert_eq!(got, want);
    }

    /// The glass board is the glass painter, not the plain one.
    #[test]
    fn the_cpu_raster_paints_glass_chrome_when_on() {
        let (mut ui, tab) = (UiText::embedded().expect("fonts"), Tab::default());
        let (c, view) = (chrome(), (400.0, 300.0));
        let mut raster = cpu(Some(Flags::default()));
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
        let mut raster = plain(Scenes::new("board", Flags::default()).with_glass(None));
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
        let mut glass =
            plain(Scenes::new("board", Flags::default()).with_glass(Some(Flags::default())));
        let got = glass.paint(&tab.shown(), 0, Skin::new(&c, 1.0), &mut ui, view);
        let mut plain = plain(Scenes::new("board", Flags::default()).with_glass(None));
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

    /// The panel is glass only when asked (below 1.0), and then the picture
    /// differs from the plain board; asked of a raster with no glass (the plain
    /// tab) it changes nothing.
    #[test]
    fn the_content_panel_is_glass_only_when_asked() {
        let mut font = UiText::embedded().expect("fonts");
        let what = Tab::default().shown();
        let chrome = chrome();
        let look = Skin::new(&chrome, 1.0);
        let mut paint = |glass: Option<Flags>, panel: f32| {
            let mut raster = plain(
                Scenes::new("board", Flags::default())
                    .with_glass(glass)
                    .without_gpu(),
            )
            .with_panel(panel);
            raster.paint(&what, 0, look, &mut font, (400.0, 300.0))
        };
        let on = Some(Flags::default());
        assert_eq!(paint(on, 1.0), paint(on, 1.0));
        assert_ne!(paint(on, 0.9), paint(on, 1.0));
        assert_eq!(paint(None, 0.9), paint(None, 1.0));
    }

    /// Only a Board with an opted-in panel feeds its GPU frames to the quality
    /// step; the default opaque panel is never timed.
    #[cfg(feature = "gpu")]
    #[test]
    fn only_an_opted_in_panel_is_timed() {
        use std::sync::{
            Arc,
            atomic::{AtomicU32, Ordering},
        };
        let mut font = UiText::embedded().expect("fonts");
        let what = Tab::default().shown();
        let chrome = chrome();
        let look = Skin::new(&chrome, 1.0);
        let timed = Arc::new(AtomicU32::new(0));
        let on = Some(Flags::default());
        let raster = |asked: f32| {
            plain(
                Scenes::new("board", Flags::default())
                    .with_glass(on)
                    .with_timing_gpu(timed.clone()),
            )
            .with_panel(asked)
        };
        raster(1.0).paint(&what, 0, look, &mut font, (400.0, 300.0));
        assert_eq!(timed.load(Ordering::SeqCst), 0, "opaque panel is not timed");
        raster(0.85).paint(&what, 0, look, &mut font, (400.0, 300.0));
        assert_eq!(timed.load(Ordering::SeqCst), 1, "an opted-in panel is");
    }

    /// A GPU that fails on its first draw falls back to the CPU in that very
    /// frame, and the panel is then at the CPU's floor, not the GPU's: the
    /// first fallback frame and every later one equal a CPU-only raster's.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_failed_gpu_frame_is_redrawn_at_the_cpu_floor() {
        let mut font = UiText::embedded().expect("fonts");
        let what = Tab::default().shown();
        let chrome = chrome();
        let look = Skin::new(&chrome, 1.0);
        let view = (400.0, 300.0);
        for asked in [0.75, 0.8, 0.9] {
            let on = Some(Flags::default());
            let mut lost = plain(
                Scenes::new("board", Flags::default())
                    .with_glass(on)
                    .with_failing_gpu(),
            )
            .with_panel(asked);
            // The oracle: the scene with the CPU's panel material, painted on
            // the CPU, built here and not through the raster.
            let panel = chrome.panel(Flags::default(), asked, false);
            let (scene, (w, h)) = scene_panel(&what, 0, look, on, panel, &mut font, view);
            let mut want = Pixmap::clear(w, h);
            scene.paint(&mut want, &mut font);
            assert_eq!(
                lost.paint(&what, 0, look, &mut font, view),
                want,
                "first, {asked}"
            );
            assert_eq!(
                lost.paint(&what, 0, look, &mut font, view),
                want,
                "later, {asked}"
            );
        }
        // Reduced transparency stays opaque through the fallback.
        let off = Flags {
            reduce_transparency: true,
            ..Flags::default()
        };
        let mut lost = plain(
            Scenes::new("board", Flags::default())
                .with_glass(Some(off))
                .with_failing_gpu(),
        )
        .with_panel(0.75);
        let mut shut = plain(
            Scenes::new("board", Flags::default())
                .with_glass(Some(off))
                .without_gpu(),
        )
        .with_panel(1.0);
        assert_eq!(
            lost.paint(&what, 0, look, &mut font, view),
            shut.paint(&what, 0, look, &mut font, view)
        );
    }
}
