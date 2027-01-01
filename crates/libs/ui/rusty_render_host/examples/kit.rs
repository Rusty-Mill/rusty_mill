//! Every widget of `rusty_ui` on one page, in a window (card #1865): `cargo
//! run -p rusty_render_host --features softbuffer --example kit`. Click the
//! theme select to open its options; scroll the list. The same page is
//! composed by `rusty_ui`'s `kit_page` test at 1x and 2x.

use std::sync::Arc;

use rusty_render::{Chrome, Frame, Node, Rect, Theme, UiText};
use rusty_render_host::cpu::CpuPresenter;
use rusty_render_host::shell::{App, Config, Cx, run};
use rusty_ui::{Act, Msg};
use winit::window::Window;

// Shared with the `kit_page` test, which uses items the window does not.
#[allow(dead_code)]
#[path = "../../rusty_ui/tests/support/kit_page.rs"]
mod page;

use page::{LIST, SAVE, SELECT, State, WINDOW, dialog_layer, kit_page, select_layer};

struct Kit {
    chrome: Chrome,
    font: UiText,
    state: State,
    /// The confirm dialog is open (opened by Save, closed by any click in it).
    dialog: bool,
    presenter: Option<CpuPresenter>,
}

impl App for Kit {
    fn view(&mut self, cx: &mut Cx) -> Node {
        let s = cx.scale;
        let base = kit_page(&self.chrome, &self.font, s, self.state);
        if self.dialog {
            return Node::stack()
                .child(base)
                .child(dialog_layer(&self.chrome, &self.font, s));
        }
        if !self.state.select_open {
            return base;
        }
        // The trigger sits under the tabs and the form title; the layer is a
        // sibling over the page, so the page keeps its layout beneath it.
        let anchor = Rect {
            x: (16.0 + 200.0) * s,
            y: 120.0 * s,
            w: 120.0 * s,
            h: 28.0 * s,
        };
        Node::stack()
            .child(base)
            .child(select_layer(&self.chrome, &self.font, s, anchor))
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx) {
        match msg.act {
            Act::Activate if self.dialog => self.dialog = false,
            Act::Activate if msg.id == SAVE => self.dialog = true,
            Act::Activate if msg.id == SELECT => self.state.select_open = !self.state.select_open,
            Act::Activate if self.state.select_open => self.state.select_open = false,
            Act::Scroll(dy) if msg.id == LIST => {
                let max = (200.0 * 24.0 - 160.0) * cx.scale;
                self.state.scroll = (self.state.scroll + dy).clamp(0.0, max);
            }
            _ => {}
        }
    }

    fn present(&mut self, window: &Arc<Window>, frame: &Frame, font: &mut UiText) {
        let size = window.inner_size();
        if self.presenter.is_none() {
            match CpuPresenter::new(window.clone(), 0xFF00_0000 | self.chrome.base) {
                Ok(p) => self.presenter = Some(p),
                Err(e) => return eprintln!("presenter: {e}"),
            }
        }
        if let Some(Err(e)) = self
            .presenter
            .as_mut()
            .map(|p| p.present(frame, font, (size.width, size.height)))
        {
            eprintln!("present failed: {e}");
        }
    }
}

fn main() {
    let Some(font) = UiText::embedded() else {
        return eprintln!("kit: the embedded fonts did not parse");
    };
    let app = Kit {
        chrome: Chrome::from_theme(&Theme::default()),
        font,
        state: State {
            select_open: false,
            scroll: 0.0,
        },
        dialog: false,
        presenter: None,
    };
    let config = Config {
        title: "rusty_ui kit".into(),
        size: (f64::from(WINDOW.0), f64::from(WINDOW.1)),
        flags: Default::default(),
        decorations: true,
    };
    if let Err(e) = run(config, app) {
        eprintln!("kit: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::compose;

    /// The window's page composes (the example's own state machine is thin).
    #[test]
    fn the_page_composes_in_the_window() {
        let chrome = Chrome::from_theme(&Theme::default());
        let font = UiText::embedded().expect("fonts");
        let state = State {
            select_open: false,
            scroll: 0.0,
        };
        let root = Node::column().child(kit_page(&chrome, &font, 1.0, state));
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: WINDOW.0,
            h: WINDOW.1,
        };
        assert!(!compose(&root, bounds, &font).hits.is_empty());
    }
}
