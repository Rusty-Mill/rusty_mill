//! The tab as the window hosts it: reads on a worker thread (the CLI call
//! blocks), paints the [`View`] and scrolls it. Read-only: no key is bound to
//! an action, and nothing here writes to Portfolio Intelligence.

use super::paint::{INSET, STRIP_H, frame, row_item, row_px, size, visible};
use super::rows::{Row, detail, items, rows};
use super::{CliSource, Config, Process, View};
use crate::glass::Raster;
use rusty_board_ui::Flags;
use rusty_term::gui::{
    Act, Badge, Chrome, ExternalTab, Focus, Frame, Input, Pixmap, Poster, Route, Skin, TabKey,
    TabPointer, UiText,
};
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
    /// The finding the selection is on, counted in the order shown.
    sel: usize,
    /// Showing everything PI said about `sel` instead of the list.
    detail: bool,
    /// Scroll to keep the selected row on screen; off while the user scrolls up to the notices.
    follow: bool,
    scale: f32,
    /// Draws the scene: on the GPU where there is one, glass chrome shaped by the flags.
    raster: Raster,
    /// The opacity an opted-in content panel is asked to have (D1142); 1.0
    /// is the opaque default.
    panel: f32,
    /// The last painting, with the layout a click is routed through.
    painted: Option<(Look, Pixmap, Frame)>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl PortfolioHost {
    /// A closed tab for `config` (`Err(key)`: unconfigured); `None` if the
    /// interface font is broken.
    pub fn new(config: Result<Config, String>, flags: Flags) -> Option<Self> {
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
            sel: 0,
            detail: false,
            follow: true,
            scale: 1.0,
            raster: Raster::new("portfolio", flags),
            panel: 1.0,
            painted: None,
        })
    }

    /// This tab asking `opacity` of its content panel (`panel_opacity` in the
    /// config, D1142): 1.0 is the opaque default; below it the panel is glass,
    /// clamped to the tested floor, unless reduced transparency or increased
    /// contrast is on.
    pub fn with_panel_opacity(mut self, opacity: f32) -> Self {
        self.panel = opacity;
        self
    }

    /// Whether a read may start: configured and none already out.
    fn can_read(&self) -> bool {
        self.config.is_ok() && self.out.is_none()
    }

    /// Read now on a worker thread, unless one is out or the tab is unconfigured.
    fn read(&mut self, poster: &Poster) {
        let (Ok(config), true) = (&self.config, self.can_read()) else {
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

    /// What is on screen: the detail of the selected finding, or the list with it marked.
    fn rows(&self) -> Vec<Row> {
        if self.detail {
            return detail(&self.view, self.sel);
        }
        let mut out = rows(&self.view, now());
        for r in out.iter_mut().filter(|r| r.item == Some(self.sel)) {
            r.picked = true;
        }
        out
    }

    /// Up and Down select a finding (scroll in the detail); Enter opens or closes the detail; Approve and Pick do nothing.
    /// Nothing here acts on Portfolio Intelligence's data.
    fn step(&mut self, key: TabKey) {
        let max = self.rows().len().saturating_sub(1);
        let last = items(&self.view).saturating_sub(1);
        match (key, self.detail) {
            (TabKey::Up, true) => self.skip = self.skip.saturating_sub(1),
            (TabKey::Down, true) => self.skip = (self.skip + 1).min(max),
            // On the first finding, Up scrolls to the notices above it.
            (TabKey::Up, false) if self.sel == 0 => {
                self.skip = self.skip.saturating_sub(1);
                self.follow = false;
            }
            (TabKey::Up, false) => {
                self.sel -= 1;
                self.follow = true;
            }
            (TabKey::Down, false) => {
                self.sel = (self.sel + 1).min(last);
                self.follow = true;
            }
            (TabKey::Enter, _) if items(&self.view) > 0 => {
                self.detail = !self.detail;
                self.skip = 0;
                self.follow = true;
            }
            _ => return,
        }
        self.painted = None;
    }

    /// Route a click at `(x, y)` in the view's px: a finding's row selects it.
    fn pick(&mut self, x: f32, y: f32) {
        let Some((_, _, laid)) = &self.painted else {
            return;
        };
        let click = Input::Click { x, y };
        let Some(msg) = laid.route(&mut Focus::default(), click) else {
            return;
        };
        let Some(item) = row_item(msg.id).filter(|&i| i < items(&self.view)) else {
            return;
        };
        if msg.act == Act::Activate {
            self.sel = item;
            self.follow = true;
            self.painted = None;
        }
    }

    /// Scroll by the wheel's `dy` px (positive: content up), at least a row
    /// when it moved at all.
    fn scroll(&mut self, dy: f32) {
        let rows = (dy.abs() / row_px(self.scale)).ceil() as usize;
        let max = self.rows().len().saturating_sub(1);
        if rows == 0 {
            return;
        }
        self.skip = if dy > 0.0 {
            (self.skip + rows).min(max)
        } else {
            self.skip.saturating_sub(rows)
        };
        self.follow = false;
        self.painted = None;
    }

    /// Back to the top of an empty selection; used when what was read is replaced or dropped.
    fn reset(&mut self) {
        self.skip = 0;
        self.sel = 0;
        self.detail = false;
        self.follow = true;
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
        self.reset();
        if self.config.is_ok() {
            self.view = View::Loading;
        }
    }

    /// Refresh re-reads PI's committed registry only; it never syncs or derives (PT4).
    fn key(&mut self, key: TabKey, poster: &Poster) {
        match key {
            TabKey::Refresh if self.open => self.read(poster),
            _ => self.step(key),
        }
    }

    /// A click on a finding's row selects it; the wheel scrolls the rows. Neither
    /// acts on Portfolio Intelligence's data. In the detail there are no rows to
    /// pick, so only the wheel does anything (D1171: this replaced keys alone).
    fn pointer(&mut self, pointer: TabPointer, _poster: &Poster) {
        match pointer {
            TabPointer::Press { x, y } => self.pick(x, y),
            TabPointer::Wheel { dy, .. } => self.scroll(dy),
            TabPointer::Move { .. } | TabPointer::Release { .. } => {}
        }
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
        self.reset();
        self.painted = None;
    }

    fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32)) {
        if !self.open {
            return;
        }
        let rows = self.rows();
        let (w, h) = size(view, scale);
        let mut skip = self.skip.min(rows.len().saturating_sub(1));
        // Keep the selected row on screen.
        let at = rows.iter().position(|r| r.picked).filter(|_| self.follow);
        if let Some(at) = at {
            let n = visible(h, scale);
            skip = skip.clamp((at + 1).saturating_sub(n), at);
            self.skip = skip;
        }
        let look = (chrome, scale, w, h, skip, rows);
        if matches!(&self.painted, Some((l, _, _)) if *l == look) {
            return;
        }
        self.scale = scale;
        let skin = Skin::new(&chrome, scale);
        let glass = self.raster.glass();
        let laid = frame(&look.5, look.4, skin, glass, None, &self.text, view);
        // The panel changes colours, not the layout, so `laid` has the hits of
        // what is painted. Opaque (the default) paints that scene as it is;
        // see-through asks each backend for its own (the floors differ).
        let pixmap = if self.panel >= 1.0 {
            self.raster.paint(&laid.scene, (w, h), &mut self.text)
        } else {
            let (rows, skip, asked) = (&look.5, look.4, self.panel);
            self.raster.paint_for(&mut self.text, |blurred, font| {
                let panel = glass.and_then(|f| chrome.panel(f, asked, blurred));
                (
                    frame(rows, skip, skin, glass, panel, font, view).scene,
                    (w, h),
                )
            })
        };
        self.painted = Some((look, pixmap, laid));
    }

    fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        let (_, pixmap, _) = self.painted.as_ref()?;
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
        let mut tab = PortfolioHost::new(config, Flags::default()).expect("embedded font");
        // Tests never open a GPU, and see the chrome as the CPU draws it.
        tab.raster = Raster::new("portfolio", Flags::default()).without_gpu();
        tab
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

    fn with_findings(n: usize) -> PortfolioHost {
        use super::super::{Finding, FindingKind, Snapshot};
        let f = |i: usize| Finding {
            kind: FindingKind::Duplicate,
            subject: format!("s{i}"),
            repositories: vec![],
            evidence: vec!["e".into()],
            basis: None,
            hedged: true,
            since: None,
            window_days: None,
        };
        let mut tab = host(Err("cli".into()));
        tab.view = View::Ready(Snapshot {
            as_of: now(),
            entities: vec![],
            findings: (0..n).map(f).collect(),
            hidden: 0,
            partial: false,
            truncated: false,
            grant_size: None,
        });
        tab
    }

    #[test]
    fn up_and_down_select_within_the_findings_and_enter_toggles_the_detail() {
        let mut tab = with_findings(2);
        tab.step(TabKey::Up);
        assert_eq!(tab.sel, 0);
        tab.step(TabKey::Down);
        tab.step(TabKey::Down);
        assert_eq!(tab.sel, 1, "stops at the last finding");
        assert_eq!(tab.rows().iter().filter(|r| r.picked).count(), 1);
        tab.step(TabKey::Enter);
        assert!(tab.detail);
        assert!(tab.rows()[0].title.contains("s1"));
        tab.step(TabKey::Down);
        assert_eq!(
            tab.sel, 1,
            "Down scrolls the detail, it does not move the selection"
        );
        tab.step(TabKey::Enter);
        assert!(!tab.detail);
    }

    #[test]
    fn approve_and_pick_never_open_or_change_anything() {
        let mut tab = with_findings(2);
        let before = (tab.sel, tab.skip, tab.detail);
        for key in [TabKey::Approve, TabKey::Pick(0), TabKey::Pick(1)] {
            tab.step(key);
            assert_eq!((tab.sel, tab.skip, tab.detail), before, "{key:?}");
        }
        assert!(tab.out.is_none(), "no read was started by a key");
    }

    #[test]
    fn up_on_the_first_finding_scrolls_to_the_notices_and_moving_follows_again() {
        let mut tab = with_findings(3);
        tab.skip = 2;
        tab.step(TabKey::Up);
        assert_eq!((tab.skip, tab.sel, tab.follow), (1, 0, false));
        tab.step(TabKey::Down);
        assert_eq!((tab.sel, tab.follow), (1, true));
    }

    #[test]
    fn enter_and_pick_do_nothing_without_findings_and_closing_forgets_the_selection() {
        let mut tab = with_findings(0);
        tab.step(TabKey::Enter);
        tab.step(TabKey::Pick(1));
        assert!(!tab.detail);
        let mut tab = with_findings(2);
        tab.step(TabKey::Down);
        tab.step(TabKey::Enter);
        tab.close();
        assert_eq!((tab.sel, tab.detail), (0, false));
    }

    #[test]
    fn refresh_is_not_a_step_and_reads_only_when_configured_and_idle() {
        let mut tab = with_findings(2);
        tab.step(TabKey::Down);
        tab.step(TabKey::Refresh);
        assert_eq!(tab.sel, 1, "Refresh moves nothing");
        assert!(!tab.can_read(), "unconfigured: nothing to read");
        let mut ok = host(Ok(Config {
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
        assert!(ok.can_read());
        ok.out = Some(1);
        assert!(!ok.can_read(), "one read in flight at a time");
    }

    #[test]
    fn closing_keeps_the_unconfigured_notice() {
        let mut tab = host(Err("cli".into()));
        tab.open = true;
        tab.close();
        assert!(matches!(tab.view, View::Unconfigured { .. }));
    }

    /// An open, painted tab over `n` findings in a 900x700 window at scale 1.
    fn painted_tab(n: usize) -> PortfolioHost {
        let theme = rusty_term::core::Theme::default();
        let mut tab = with_findings(n);
        tab.open = true;
        tab.repaint(Chrome::from_theme(&theme), 1.0, (900.0, 700.0));
        tab
    }

    /// The centre of finding `item`'s row in the painted view's px.
    fn row_centre(tab: &PortfolioHost, item: usize) -> (f32, f32) {
        let (_, _, laid) = tab.painted.as_ref().expect("painted");
        let hit = laid
            .hits
            .iter()
            .find(|h| h.id == super::super::paint::row_id(item))
            .expect("the row is on screen");
        (hit.rect.x + hit.rect.w / 2.0, hit.rect.y + hit.rect.h / 2.0)
    }

    #[test]
    fn a_click_on_a_row_selects_that_finding_and_a_click_elsewhere_does_nothing() {
        let mut tab = painted_tab(3);
        let (x, y) = row_centre(&tab, 2);
        tab.pick(x, y);
        assert_eq!(tab.sel, 2);
        assert!(tab.painted.is_none(), "the selection needs a repaint");
        tab.repaint(
            Chrome::from_theme(&rusty_term::core::Theme::default()),
            1.0,
            (900.0, 700.0),
        );
        tab.pick(2.0, 2.0); // the panel's corner: no row there
        assert_eq!(tab.sel, 2);
    }

    #[test]
    fn a_click_with_nothing_painted_does_nothing() {
        let mut tab = with_findings(3);
        tab.pick(10.0, 10.0);
        assert_eq!(tab.sel, 0);
    }

    #[test]
    fn the_wheel_scrolls_rows_within_bounds_and_stops_following_the_selection() {
        let mut tab = painted_tab(6);
        let row = row_px(1.0);
        tab.scroll(row * 2.0);
        assert_eq!((tab.skip, tab.follow), (2, false));
        tab.scroll(-row * 10.0);
        assert_eq!(tab.skip, 0, "never above the first row");
        tab.scroll(row * 100.0);
        assert_eq!(tab.skip, tab.rows().len() - 1, "never past the last row");
        tab.skip = 1;
        tab.scroll(0.0);
        assert_eq!(tab.skip, 1, "no turn, no move");
        tab.scroll(1.0);
        assert_eq!(tab.skip, 2, "a small turn is still a row");
    }

    /// A GPU that fails on its first draw falls back to the CPU in that very
    /// frame, with the panel at the CPU's floor (0.9) and not the GPU's
    /// (0.75), and later frames match: the picture equals one built here on
    /// the CPU, for each opacity asked.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_failed_gpu_frame_is_redrawn_at_the_cpu_floor() {
        let chrome = Chrome::from_theme(&rusty_term::core::Theme::default());
        let on = Some(Flags::default());
        for asked in [0.75, 0.8, 0.9] {
            let mut tab = with_findings(3).with_panel_opacity(asked);
            tab.raster = Raster::new("portfolio", Flags::default())
                .with_glass(on)
                .with_failing_gpu();
            tab.open = true;
            let want = {
                let rows = tab.rows();
                let panel = chrome.panel(Flags::default(), asked, false);
                let skin = Skin::new(&chrome, 1.0);
                let laid = frame(&rows, 0, skin, on, panel, &tab.text, (900.0, 700.0));
                let (w, h) = size((900.0, 700.0), 1.0);
                let mut out = Pixmap::clear(w, h);
                laid.scene.paint(&mut out, &mut tab.text);
                out
            };
            tab.repaint(chrome, 1.0, (900.0, 700.0));
            assert_eq!(
                tab.painted.as_ref().map(|p| &p.1),
                Some(&want),
                "first, {asked}"
            );
            tab.painted = None;
            tab.repaint(chrome, 1.0, (900.0, 700.0));
            assert_eq!(
                tab.painted.as_ref().map(|p| &p.1),
                Some(&want),
                "later, {asked}"
            );
        }
    }
}
