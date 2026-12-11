//! The tab as the window hosts it: reads on a worker thread (the CLI call
//! blocks), paints the [`View`] and scrolls it. Read-only: no key is bound to
//! an action, and nothing here writes to Portfolio Intelligence.

use super::paint::{INSET, STRIP_H, paint, size};
use super::rows::{Row, rows};
use super::{CliSource, Config, Process, View};
use rusty_term::gui::{Badge, Chrome, ExternalTab, Pixmap, Poster, TabKey, UiText};
use std::any::Any;
use std::time::{SystemTime, UNIX_EPOCH};

/// What a painting was made for: colours, DPI scale, window size, scroll and rows.
type Look = (Chrome, f32, usize, usize, usize, Vec<Row>);

/// A finished read, posted back to the tab: its number and the new view.
struct Done(u64, View);

pub struct PortfolioHost {
    config: Result<Config, String>,
    view: View,
    text: UiText,
    open: bool,
    /// The number of the read out, if any: a reply to another is dropped.
    out: Option<u64>,
    seq: u64,
    skip: usize,
    scale: f32,
    painted: Option<(Look, Pixmap)>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl PortfolioHost {
    /// A closed tab for `config` (`Err(key)`: unconfigured); `None` if the
    /// interface font is broken.
    pub fn new(config: Result<Config, String>) -> Option<Self> {
        let view = match &config {
            Ok(_) => View::Loading,
            Err(missing) => View::Unconfigured {
                missing: missing.clone(),
            },
        };
        Some(Self {
            config,
            view,
            text: UiText::embedded()?,
            open: false,
            out: None,
            seq: 0,
            skip: 0,
            scale: 1.0,
            painted: None,
        })
    }

    /// Read now on a worker thread, unless one is out or the tab is unconfigured.
    fn read(&mut self, poster: &Poster) {
        let (Ok(config), None) = (&self.config, self.out) else {
            return;
        };
        self.seq += 1;
        self.out = Some(self.seq);
        let (seq, config, prev, poster) = (
            self.seq,
            config.at(now()),
            self.view.clone(),
            poster.clone(),
        );
        std::thread::spawn(move || {
            let source = CliSource::new(config, Process::default());
            poster.post(Box::new(Done(seq, prev.refresh(&source, now()))));
        });
    }

    fn rows(&self) -> Vec<Row> {
        rows(&self.view, now())
    }
}

impl ExternalTab for PortfolioHost {
    fn title(&self) -> &'static str {
        "portfolio"
    }

    fn badge(&self) -> Option<Badge> {
        None
    }

    fn is_open(&self) -> bool {
        self.open
    }

    /// Show the tab; read when it has nothing yet or its read is stale (PT3).
    fn open(&mut self, poster: &Poster) {
        if self.open {
            return;
        }
        self.open = true;
        self.painted = None;
        let first = matches!(self.view, View::Loading);
        if first || self.view.wants_refresh(now()) {
            self.read(poster);
        }
    }

    /// Hide the tab: a read still out is dropped when it lands, and what was
    /// read is dropped too (the data is sensitive; the note's "Grant and scope").
    fn close(&mut self) {
        self.open = false;
        self.out = None;
        self.painted = None;
        self.skip = 0;
        if self.config.is_ok() {
            self.view = View::Loading;
        }
    }

    fn key(&mut self, key: TabKey, _poster: &Poster) {
        let max = self.rows().len().saturating_sub(1);
        match key {
            TabKey::Up => self.skip = self.skip.saturating_sub(1),
            TabKey::Down => self.skip = (self.skip + 1).min(max),
            TabKey::Approve | TabKey::Enter | TabKey::Pick(_) => return,
        }
        self.painted = None;
    }

    fn event(&mut self, payload: Box<dyn Any + Send>, _poster: &Poster) {
        let Ok(done) = payload.downcast::<Done>() else {
            return;
        };
        if self.out != Some(done.0) {
            return;
        }
        self.out = None;
        self.view = done.1;
        self.skip = 0;
        self.painted = None;
    }

    fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32)) {
        if !self.open {
            return;
        }
        let rows = self.rows();
        let (w, h) = size(view, scale);
        let skip = self.skip.min(rows.len().saturating_sub(1));
        let look = (chrome, scale, w, h, skip, rows);
        if matches!(&self.painted, Some((l, _)) if *l == look) {
            return;
        }
        self.scale = scale;
        let pixmap = paint(&look.5, look.4, (&chrome, scale), &mut self.text, view);
        self.painted = Some((look, pixmap));
    }

    fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        let (_, pixmap) = self.painted.as_ref()?;
        let at = (
            (INSET * self.scale).round() as usize,
            ((STRIP_H + INSET) * self.scale).round() as usize,
        );
        Some((pixmap, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(config: Result<Config, String>) -> PortfolioHost {
        PortfolioHost::new(config).expect("embedded font")
    }

    #[test]
    fn closing_drops_what_was_read() {
        let mut tab = host(Ok(Config {
            cli: "c".into(),
            database: "d".into(),
            registry_id: "r".into(),
            policy: "p".into(),
            activity: None,
            scope: super::super::Scope {
                knowledge: "K".into(),
                effective: "E".into(),
                stale_before: "S".into(),
            },
        }));
        tab.view = View::Empty { as_of: now() };
        tab.open = true;
        tab.close();
        assert_eq!(tab.view, View::Loading);
    }

    #[test]
    fn closing_keeps_the_unconfigured_notice() {
        let mut tab = host(Err("cli".into()));
        tab.open = true;
        tab.close();
        assert!(matches!(tab.view, View::Unconfigured { .. }));
    }
}
