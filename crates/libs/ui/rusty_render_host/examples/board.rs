//! The Mill Board view on the native host, over fixed sample cards: the second
//! app on `rusty_render_host` (`cargo run -p rusty_render_host --features softbuffer --example board`).
//! A click picks a column or a card; there is no board behind it, so nothing
//! is read or written. The host delivers pointer messages only, so the keys the
//! header mentions do nothing here.

use std::sync::Arc;

use rusty_board_ui::Read;
use rusty_board_ui::paint::{extra, scroll, view, visible};
use rusty_board_ui::tab::Tab;
use rusty_render::{Chrome, Frame, Node, Theme, UiText};
use rusty_render_host::cpu::CpuPresenter;
use rusty_render_host::shell::{App, Config, Cx, WindowKey, run};
use rusty_ui::{Act, Msg, Skin};
use winit::window::Window;

const PROJECTS: &str = r#"{"projects":{"wheelhouse":{}}}"#;
const COLUMNS: &str = r#"{"columns":[{"id":"ready","label":"Ready","kind":"queue"},
    {"id":"doing","label":"Doing","kind":"work"},{"id":"done","label":"Done","kind":"done"}]}"#;
const WHO: &str = r#"{"authenticated":true,"capabilities":["read"]}"#;
const CARDS: &str = r#"{"cards":[
    {"number":1,"title":"Host: wgpu presenter","project":"wheelhouse","column":"ready","tags":["ui-sdk"]},
    {"number":2,"title":"Host: clipboard","project":"wheelhouse","column":"ready","tags":["ui-sdk"]},
    {"number":3,"title":"Board tab pointer","project":"wheelhouse","column":"doing","tags":[]},
    {"number":4,"title":"CPU presenter","project":"wheelhouse","column":"done","tags":[]}]}"#;

struct Board {
    tab: Tab,
    chrome: Chrome,
    font: UiText,
    skip: usize,
    presenter: Option<CpuPresenter>,
}

/// A tab holding the sample cards: every read it asks for is answered from
/// the samples, or with nothing when it has no sample.
fn sample() -> Tab {
    let mut tab = Tab::default();
    let mut read = tab.start();
    while let Some(ask) = read {
        let body = match ask {
            Read::Projects => PROJECTS,
            Read::Columns => COLUMNS,
            Read::Whoami => WHO,
            Read::Cards { tag: None, .. } => CARDS,
            _ => r#"{"cards":[],"milestones":[]}"#,
        };
        read = tab.reply(Ok(body));
    }
    tab
}

/// A click picks a column or a card. Hover, press, release and keys pick
/// nothing: a pointer passing over a card must not select it.
fn pick(tab: &mut Tab, msg: Msg) {
    use rusty_board_ui::paint::Target;
    if msg.act != Act::Activate {
        return;
    }
    match Target::from_id(msg.id) {
        Some(Target::Column(i)) => tab.pick_column(i),
        Some(Target::Card(i)) => tab.pick_row(i),
        None => {}
    }
}

impl App for Board {
    fn view(&mut self, cx: &mut Cx) -> Node {
        let (w, h) = (cx.size.0 as usize, cx.size.1 as usize);
        let what = self.tab.shown();
        let picked = what.lines.iter().position(|l| l.picked).unwrap_or(0);
        self.skip = scroll(self.skip, picked, visible(h, cx.scale, extra(&what)));
        let skin = Skin::new(&self.chrome, cx.scale);
        view(&what, self.skip, skin, &self.font, (w, h))
    }

    fn update(&mut self, msg: Msg, _cx: &mut Cx) {
        pick(&mut self.tab, msg);
    }

    fn present(&mut self, _: WindowKey, window: &Arc<Window>, frame: &Frame, font: &mut UiText) {
        let size = window.inner_size();
        let bg = 0xFF00_0000 | self.chrome.base;
        if self.presenter.is_none() {
            match CpuPresenter::new(window.clone(), bg) {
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
        return eprintln!("host: the embedded fonts did not parse");
    };
    let app = Board {
        tab: sample(),
        chrome: Chrome::from_theme(&Theme::default()),
        font,
        skip: 0,
        presenter: None,
    };
    let config = Config {
        title: "Mill Board".into(),
        size: (900.0, 600.0),
        flags: Default::default(),
        decorations: true,
    };
    if let Err(e) = run(config, app) {
        eprintln!("host: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_board_ui::paint::Target;
    use rusty_ui::Key;

    #[test]
    fn only_an_activation_picks() {
        let card = Target::Card(1).id();
        let mut tab = sample();
        let before = tab.shown();
        for act in [
            Act::Hover { x: 1.0, y: 1.0 },
            Act::Press { x: 1.0, y: 1.0 },
            Act::Release { x: 1.0, y: 1.0 },
            Act::Key(Key::Escape),
            Act::Scroll(2.0),
        ] {
            pick(&mut tab, Msg { id: card, act });
            assert_eq!(tab.shown(), before);
        }
        pick(
            &mut tab,
            Msg {
                id: card,
                act: Act::Activate,
            },
        );
        assert_ne!(tab.shown(), before);
    }
}
