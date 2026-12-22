//! A small app on the host: three counters and a scrolling list. It is the
//! host's smoke test (`cargo run -p rusty_render_host --features softbuffer
//! --example gallery`) and logs what it receives to stderr. With `--features
//! softbuffer,gpu` it draws with the GPU and falls back to the CPU presenter
//! when there is none.

use std::sync::Arc;

use rusty_render::{Frame, Node, UiText, Weight};
use rusty_render_host::cpu::CpuPresenter;
#[cfg(feature = "gpu")]
use rusty_render_host::gpu::GpuPresenter;
use rusty_render_host::shell::{App, Config, Cx, run};
use rusty_ui::{Act, Icon, Msg};
use winit::window::Window;

const BG: u32 = 0x0018_1A1F;
const RAISED: u32 = 0x0028_2C34;
const ACCENT: u32 = 0x003B_82F6;
const TEXT: u32 = 0x00E6_E8EB;
/// How many skipped GPU frames in a row are retried at once.
#[cfg(feature = "gpu")]
const SKIPS: u8 = 3;
const LIST: u32 = 10;
const ROWS: usize = 40;
const ROW_PX: f32 = 22.0;
const LIST_PX: f32 = 200.0;

#[derive(Default)]
struct Gallery {
    counts: [u32; 3],
    scroll: f32,
    presenter: Option<CpuPresenter>,
    #[cfg(feature = "gpu")]
    gpu: Option<GpuPresenter>,
    /// The GPU was tried and failed (or is software): the CPU draws.
    #[cfg(feature = "gpu")]
    gpu_off: bool,
    /// Frames the GPU skipped in a row: a covered window is not retried forever.
    #[cfg(feature = "gpu")]
    skipped: u8,
    frames: u32,
}

/// Whether a skipped GPU frame is retried at once: only while the budget of
/// `SKIPS` in a row lasts, and the count stops there however many more come.
#[cfg(feature = "gpu")]
fn retry(skipped: &mut u8) -> bool {
    if *skipped >= SKIPS {
        return false;
    }
    *skipped += 1;
    true
}

#[cfg(feature = "gpu")]
impl Gallery {
    /// Draw with the GPU; `false` when the CPU should (none, software, lost).
    fn present_gpu(&mut self, window: &Arc<Window>, frame: &Frame, font: &mut UiText) -> bool {
        if self.gpu_off {
            return false;
        }
        if self.gpu.is_none() {
            match GpuPresenter::new(window.clone(), BG) {
                Ok(g) if g.is_software() => eprintln!("gpu: software adapter, using the CPU"),
                Ok(g) => self.gpu = Some(g),
                Err(e) => eprintln!("gpu: {e}, using the CPU"),
            }
            self.gpu_off = self.gpu.is_none();
        }
        let Some(gpu) = self.gpu.as_mut() else {
            return false;
        };
        match gpu.present(window, frame, font) {
            Ok(rusty_render_wgpu::Presented::Shown) => {
                self.skipped = 0;
                true
            }
            Ok(rusty_render_wgpu::Presented::Skipped) => {
                // A reconfigured surface wants one more frame; a covered one
                // would spin, so give up after a few and wait for an event.
                if retry(&mut self.skipped) {
                    window.request_redraw();
                }
                true
            }
            Err(e) => {
                eprintln!("gpu present failed: {e}, using the CPU");
                self.gpu = None;
                self.gpu_off = true;
                false
            }
        }
    }
}

impl App for Gallery {
    fn view(&mut self, cx: &mut Cx) -> Node {
        let s = cx.scale;
        let button = |i: usize| {
            let id = i as u32 + 1;
            let fill = if cx.focus == Some(id) { ACCENT } else { RAISED };
            let label = format!("Count {}", self.counts[i]);
            Node::row()
                .id(id)
                .focusable()
                .fill(fill, 6.0 * s)
                .width(120.0 * s)
                .height(40.0 * s)
                .pad(10.0 * s)
                .child(Node::text(label, Weight::Regular, 14.0 * s, TEXT))
        };
        let rows = (0..ROWS).map(|n| {
            Node::text(format!("Row {n}"), Weight::Regular, 13.0 * s, TEXT).height(ROW_PX * s)
        });
        Node::column()
            .fill(BG, 0.0)
            .pad(16.0 * s)
            .gap(12.0 * s)
            .child(Node::text("Gallery", Weight::Medium, 20.0 * s, TEXT))
            .child(Node::row().gap(8.0 * s).children((0..3).map(button)))
            .child(
                Node::column()
                    .id(LIST)
                    .scroll(self.scroll)
                    .height(LIST_PX * s)
                    .children(rows),
            )
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx) {
        eprintln!("update id={} act={:?}", msg.id, msg.act);
        match msg.act {
            Act::Activate if (1..=3).contains(&msg.id) => self.counts[msg.id as usize - 1] += 1,
            Act::Scroll(dy) if msg.id == LIST => {
                let max = (ROWS as f32 * ROW_PX - LIST_PX).max(0.0) * cx.scale;
                self.scroll = (self.scroll + dy).clamp(0.0, max);
            }
            _ => {}
        }
    }

    fn present(&mut self, window: &Arc<Window>, frame: &Frame, font: &mut UiText) {
        self.frames += 1;
        let size = window.inner_size();
        let frame = &with_icons(frame, size.height as f32, window.scale_factor() as f32);
        eprintln!("present {} {}x{}", self.frames, size.width, size.height);
        #[cfg(feature = "gpu")]
        if self.present_gpu(window, frame, font) {
            return;
        }
        if self.presenter.is_none() {
            match CpuPresenter::new(window.clone(), BG) {
                Ok(p) => self.presenter = Some(p),
                Err(e) => return eprintln!("presenter: {e}"),
            }
        }
        let shown = self
            .presenter
            .as_mut()
            .map(|p| p.present(frame, font, (size.width, size.height)));
        if let Some(Err(e)) = shown {
            eprintln!("present failed: {e}");
        }
    }
}

/// `frame` with the whole icon set along its bottom edge (card #1891).
fn with_icons(frame: &Frame, height: f32, scale: f32) -> Frame {
    let (size, pitch) = (16.0 * scale, 24.0 * scale);
    let y = height - size - 12.0 * scale;
    let mut out = frame.clone();
    let strokes = Icon::ALL
        .iter()
        .enumerate()
        .map(|(n, icon)| icon.stroke(16.0 * scale + n as f32 * pitch, y, size, 1.5 * scale, TEXT));
    out.scene.items.extend(strokes);
    out
}

fn main() {
    let config = Config {
        title: "gallery".into(),
        size: (480.0, 420.0),
        flags: Default::default(),
    };
    if let Err(e) = run(config, Gallery::default()) {
        eprintln!("gallery: {e}");
        std::process::exit(1);
    }
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;

    #[test]
    fn a_covered_window_is_retried_a_few_times_and_the_count_never_overflows() {
        let mut skipped = 0;
        let tries = (0..1000).filter(|_| retry(&mut skipped)).count();
        assert_eq!(tries, usize::from(SKIPS));
        assert_eq!(skipped, SKIPS);
    }
}
