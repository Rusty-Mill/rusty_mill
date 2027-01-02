mod store;
use super::{project, project::MAX_BYTES, view};
use rusty_board_ui::paint::{INSET, STRIP_H, size};
use rusty_render::{Chrome, Pixmap, UiText};
use rusty_term::gui::{ExternalTab, Poster, TabKey, TabPointer};
use rusty_ui::{Block, Skin};
use std::any::Any;
use std::io::{self, Read};
use std::sync::Arc;

/// One immutable projection, shareable across windows. Contains no store handle.
#[derive(Clone)]
pub struct Snapshot(Arc<[Block]>);

impl Snapshot {
    fn status(text: &str) -> Self {
        Self(Arc::from([project::message(text)]))
    }
    fn failed() -> Self {
        Self::status("Cannot read document. Press R to retry.")
    }

    /// Consume at most 8 KiB plus one sentinel byte before the window starts.
    /// Returns an error on oversize, non-UTF-8 or an I/O error.
    pub fn supplied(input: impl Read) -> io::Result<Self> {
        let mut bytes = Vec::new();
        input.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Markdown exceeds 8 KiB",
            ));
        }
        let body = std::str::from_utf8(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(Self(project("stdin.md", body).into()))
    }
}

/// One read-only Markdown tab per window. Its page is independent of the mux.
pub struct PreviewHost {
    snapshot: Snapshot,
    source: Option<store::Source>,
    font: UiText,
    open: bool,
    look: Option<(Chrome, f32, usize)>,
    page: Option<Pixmap>,
    frame: Option<Pixmap>,
    dirty: bool,
    height: usize,
    offset: f32,
}

impl PreviewHost {
    /// Build a tab unless the embedded UI fonts could not be loaded.
    pub fn new(snapshot: Snapshot) -> Option<Self> {
        Some(Self {
            snapshot,
            source: None,
            font: UiText::embedded()?,
            open: false,
            look: None,
            page: None,
            frame: None,
            dirty: false,
            height: 0,
            offset: 0.,
        })
    }

    /// Open a fixed DocStore path on a worker. Only list and head read are
    /// used. R refreshes the snapshot. No live adapter is selected by default.
    pub fn from_store(
        port: Arc<dyn rusty_vmd::DocStore + Send + Sync>,
        path: rusty_vmd::DocPath,
    ) -> Option<Self> {
        let mut host = Self::new(Snapshot::status("Loading Markdown..."))?;
        host.source = Some(store::Source::new(port, path));
        Some(host)
    }

    fn replace(&mut self, snapshot: Snapshot) {
        self.snapshot = snapshot;
        self.frame = None;
        self.page = None;
        self.look = None;
    }

    fn refresh(&mut self, poster: &Poster) {
        let Some(request) = self.source.as_mut().and_then(store::Source::request) else {
            return;
        };
        self.replace(Snapshot::status("Loading Markdown..."));
        let poster = poster.clone();
        if std::thread::Builder::new()
            .spawn(move || poster.post(Box::new(request.run())))
            .is_err()
        {
            self.complete(store::Reply::failed());
        }
    }

    fn complete(&mut self, reply: store::Reply) -> bool {
        let Some(source) = &mut self.source else {
            return false;
        };
        if let Some(page) = source.accept(reply) {
            self.replace(page);
            return false;
        }
        self.open
    }

    fn scroll(&mut self, dy: f32) {
        let Some(page) = &self.page else { return };
        let max = page.height.saturating_sub(self.height) as f32;
        let next = (self.offset + dy).clamp(0., max);
        if next.is_finite() && self.offset != next {
            self.offset = next;
            // The window uses the last painted bounds to route the next wheel event.
            self.dirty = true;
        }
    }
}

impl ExternalTab for PreviewHost {
    fn title(&self) -> &'static str {
        "Markdown"
    }
    fn is_open(&self) -> bool {
        self.open
    }
    fn open(&mut self, poster: &Poster) {
        self.open = true;
        self.refresh(poster);
    }
    fn close(&mut self) {
        if let Some(source) = &mut self.source {
            source.cancel();
        }
        self.open = false;
        self.frame = None;
        self.page = None;
        self.look = None;
    }
    fn key(&mut self, key: TabKey, poster: &Poster) {
        let step = 32. * self.look.map_or(1., |(_, s, _)| s);
        match key {
            TabKey::Refresh => self.refresh(poster),
            TabKey::Up => self.scroll(-step),
            TabKey::Down => self.scroll(step),
            _ => {}
        }
    }
    fn pointer(&mut self, event: TabPointer, _: &Poster) {
        if let TabPointer::Wheel { dy, .. } = event {
            self.scroll(dy);
        }
    }
    fn event(&mut self, payload: Box<dyn Any + Send>, poster: &Poster) {
        if let Ok(reply) = payload.downcast::<store::Reply>()
            && self.complete(*reply)
        {
            self.refresh(poster);
        }
    }
    fn repaint(&mut self, chrome: Chrome, scale: f32, window: (f32, f32)) {
        if !self.open {
            return;
        }
        // As in the board tab, leave the bottom status ribbon uncovered.
        let (width, height) = size((window.0, window.1 - 34. * scale), scale);
        let width = width.clamp(1, 4096);
        let height = height.clamp(1, 4096);
        let look = (chrome, scale, width);
        if self.look != Some(look) {
            self.page = Some(view::layout(
                &self.snapshot.0,
                Skin::new(&chrome, scale),
                &mut self.font,
                width,
            ));
            self.look = Some(look);
            self.frame = None;
        }
        if self.dirty || self.frame.is_none() || height != self.height {
            self.height = height;
            self.scroll(0.);
            self.dirty = false;
            self.frame = self
                .page
                .as_ref()
                .map(|p| view::visible(p, self.offset.round() as usize, height, chrome.base));
        }
    }
    fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        let (_, s, _) = self.look?;
        Some((
            self.frame.as_ref()?,
            (
                (INSET * s).round() as usize,
                ((STRIP_H + INSET) * s).round() as usize,
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::FIXTURE;
    use super::*;
    use rusty_render::Theme;

    #[test]
    fn real_host_matches_the_portable_golden_and_scrolls_per_window() {
        let snapshot = Snapshot::supplied(FIXTURE.as_bytes()).unwrap();
        let mut a = PreviewHost::new(snapshot.clone()).unwrap();
        let mut b = PreviewHost::new(snapshot).unwrap();
        let chrome = Chrome::from_theme(&Theme::default());
        for tab in [&mut a, &mut b] {
            assert!(!tab.captures_text());
            assert!(tab.painted().is_none());
            tab.open = true;
            tab.repaint(chrome, 1., (224., 190.));
            let (frame, at) = tab.painted().unwrap();
            assert_eq!(at, (8, 60));
            assert_eq!(frame.fingerprint(), (208, 96, 16874732500155225996));
        }
        let ptr = a.page.as_ref().unwrap().pixels().as_ptr();
        a.scroll(10000.);
        a.repaint(chrome, 1., (224., 190.));
        assert_eq!(a.page.as_ref().unwrap().pixels().as_ptr(), ptr);
        assert_eq!(a.painted().unwrap().0.fingerprint().2, 2526467099554262853);
        assert_eq!(b.painted().unwrap().0.fingerprint().2, 16874732500155225996);
        a.repaint(chrome, 1., (476., 800.));
        assert_eq!(a.offset, 0.);
        a.close();
        assert!(a.painted().is_none());
    }

    #[test]
    fn supplied_bytes_are_bounded_and_utf8() {
        assert!(Snapshot::supplied(&[0xff][..]).is_err());
        assert!(Snapshot::supplied(&[b'a'; MAX_BYTES + 1][..]).is_err());
    }

    #[test]
    fn wheel_burst_routes_against_last_paint_until_redraw() {
        let mut tab = PreviewHost::new(Snapshot::supplied(FIXTURE.as_bytes()).unwrap()).unwrap();
        let chrome = Chrome::from_theme(&Theme::default());
        tab.open = true;
        tab.repaint(chrome, 1., (224., 190.));
        let original = tab.painted().unwrap().0.fingerprint();
        for dy in [12., 18., -4.] {
            // Window::tab_pointer requires a painted page under the pointer
            // for each event, even when redraw hasn't run since the last one.
            if let Some((p, (left, top))) = tab.painted()
                && (left..left + p.width).contains(&20)
                && (top..top + p.height).contains(&80)
            {
                tab.scroll(dy);
            }
        }
        assert_eq!(tab.offset, 26.);
        assert_eq!(tab.painted().unwrap().0.fingerprint(), original);
        tab.repaint(chrome, 1., (224., 190.));
        let expected = view::visible(tab.page.as_ref().unwrap(), 26, 96, chrome.base);
        assert_eq!(tab.painted().unwrap().0.pixels(), expected.pixels());
    }
}
