//! A small app on the host: three counters and a scrolling list. It is the
//! host's smoke test (`cargo run -p rusty_render_host --features softbuffer
//! --example gallery`) and logs what it receives to stderr.

use std::sync::Arc;

use rusty_render::{Frame, Node, UiText, Weight};
use rusty_render_host::cpu::CpuPresenter;
use rusty_render_host::shell::{App, Config, Cx, run};
use rusty_ui::{Act, Msg};
use winit::window::Window;

const BG: u32 = 0x0018_1A1F;
const RAISED: u32 = 0x0028_2C34;
const ACCENT: u32 = 0x003B_82F6;
const TEXT: u32 = 0x00E6_E8EB;
const LIST: u32 = 10;
const ROWS: usize = 40;
const ROW_PX: f32 = 22.0;
const LIST_PX: f32 = 200.0;

#[derive(Default)]
struct Gallery {
    counts: [u32; 3],
    scroll: f32,
    presenter: Option<CpuPresenter>,
    frames: u32,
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
        eprintln!("present {} {}x{}", self.frames, size.width, size.height);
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
