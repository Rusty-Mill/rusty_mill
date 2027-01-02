//! The window itself: state, clicks and the running mount.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rusty_render::{Chrome, Frame, Node, Theme, UiText};
use rusty_render_host::cpu::CpuPresenter;
use rusty_render_host::shell::{self, App, Config, Cx, WindowKey};
use rusty_ui::{settle, Act, Key, Msg};
use winit::window::Window;

use super::marker::{self, Attempt, Marker, Refused};
use super::session::Session;
use super::settings::{self, Settings};
use super::view::{self, Model, State};

/// How often a running mount's output is read.
const POLL: Duration = Duration::from_millis(200);
/// How long a closing window waits for the unmount to be confirmed.
const UNMOUNT_WAIT: Duration = Duration::from_secs(10);
/// The log keeps this many lines.
const LOG_LINES: usize = 200;

struct Control {
    settings: Settings,
    /// Where `settings` are kept, if this user has a config folder.
    file: Option<PathBuf>,
    session: Option<Session>,
    /// What `mount` is run with: this program.
    program: PathBuf,
    /// The unresolved-mount record; without a config folder nothing is mounted.
    marker: Option<Marker>,
    /// Held while this window's mount is live.
    attempt: Option<Attempt>,
    /// The abandoned record this window is showing.
    unresolved: Option<String>,
    /// How long closing waits for the unmount to be confirmed.
    wait: Duration,
    mounted: bool,
    notice: String,
    log: Vec<String>,
    chrome: Chrome,
    font: UiText,
    presenter: Option<CpuPresenter>,
    /// The drive menu is open, scrolled this far (px).
    drive_menu: Option<f32>,
    /// The focus the open menu last scrolled to show, so a wheel turn away
    /// from it is not undone on the next draw.
    drive_seen: Option<rusty_render::Id>,
    /// The size of the box the open menu last drew in: a change (a resize)
    /// reveals the focused option again, as wheel scrolling alone does not.
    drive_area: (f32, f32),
    /// The focus the last view saw, which `present` rings.
    ring: Option<rusty_render::Id>,
}

impl Control {
    fn state(&self) -> State {
        match &self.session {
            None => State::Idle,
            Some(session) if session.stopping() => State::Stopping,
            Some(_) if self.mounted => State::Mounted,
            Some(_) => State::Starting,
        }
    }

    fn save(&mut self) {
        let Some(file) = &self.file else { return };
        let saved = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, self.settings.to_json()));
        if let Err(e) = saved {
            self.notice = format!("Settings not saved: {e}");
        }
    }

    fn mount(&mut self) {
        if self.unresolved.is_some() {
            return;
        }
        let args = match self.settings.mount_args() {
            Ok(args) => args,
            Err(missing) => return self.notice = missing.to_owned(),
        };
        let Some(marker) = &self.marker else {
            return self.fail("No config folder to record the mount in".to_owned());
        };
        // Recorded first, so a mount is never running unrecorded.
        let attempt = match marker.claim(self.settings.drive) {
            Ok(attempt) => attempt,
            Err(why) => return self.refused(why),
        };
        match Session::start(&self.program, &args) {
            Ok(session) => {
                self.session = Some(session);
                self.attempt = Some(attempt);
                self.mounted = false;
                self.log.clear();
                self.notice = "Mounting…".to_owned();
            }
            Err(e) => {
                self.fail(format!("Could not start: {e}"));
                self.confirm(attempt);
            }
        }
    }

    /// An attempt that did not start still uses up its per-mount choices.
    fn fail(&mut self, why: String) {
        self.settings.read_only();
        self.notice = why;
    }

    fn refused(&mut self, why: Refused) {
        match why {
            Refused::Live => self.fail("Another window has a mount running".to_owned()),
            Refused::Unresolved(record) => {
                self.unresolved = Some(record);
                self.fail("An earlier mount is not confirmed unmounted".to_owned());
            }
            Refused::Io(e) => self.fail(format!("Could not record the mount: {e}")),
        }
    }

    /// Removes this window's record; if that fails it stays unresolved.
    fn confirm(&mut self, attempt: Attempt) {
        if let Err(e) = attempt.confirm() {
            self.notice = format!("Could not clear the mount record: {e}");
            self.reload();
        }
    }

    /// The operator's word on the record this window is showing, only.
    fn dismiss(&mut self) {
        let (Some(marker), Some(seen)) = (&self.marker, &self.unresolved) else {
            return;
        };
        match marker.dismiss(seen) {
            Ok(()) => self.unresolved = None,
            Err(why) => self.refused(why),
        }
    }

    /// Shows the record no window owns, if there is one.
    fn reload(&mut self) {
        let Some(marker) = &self.marker else { return };
        match marker.abandoned() {
            Ok(record) => self.unresolved = record,
            Err(why) => self.refused(why),
        }
    }

    fn read_session(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let (lines, ended) = session.poll();
        for line in lines {
            if line.starts_with("mounted ") {
                self.mounted = true;
                self.notice = format!("Mounted on {}:", self.settings.drive);
            }
            self.log.push(in_window(&line));
        }
        let over = self.log.len().saturating_sub(LOG_LINES);
        self.log.drain(..over);
        let Some(status) = ended else { return };
        self.session = None;
        self.settings.read_only();
        let attempt = self.attempt.take();
        // Only a successful exit is proof: a failed one may have mounted
        // without its status line arriving.
        if status.success() {
            self.notice = "Unmounted".to_owned();
            if let Some(attempt) = attempt {
                self.confirm(attempt);
            }
        } else {
            self.notice = "The mount ended with an error: see below".to_owned();
            drop(attempt);
            self.reload();
        }
    }

    fn click(&mut self, id: rusty_render::Id, pasted: Option<String>) {
        if id == view::MOUNT {
            match &mut self.session {
                Some(session) => session.stop(),
                None => self.mount(),
            }
            return;
        }
        if self.session.is_some() {
            return;
        }
        self.notice.clear();
        match id {
            view::ACKNOWLEDGE => self.dismiss(),
            view::PASTE => {
                let pasted = pasted.unwrap_or_default();
                if let Err(e) = self.settings.set_project(&pasted) {
                    self.notice = e;
                }
            }
            view::CLEAR_PROJECT => self.settings.project.clear(),
            view::CLEAR_PROGRAM => self.settings.program = None,
            view::WRITE => self.settings.toggle_write(),
            view::REPLAY => self.settings.replay = !self.settings.replay,
            _ => return,
        }
        self.save();
    }
}

impl Control {
    /// The menu's content and the box it scrolls in; none when the window
    /// leaves no room for a row.
    fn drive_layer(&self, cx: &Cx) -> Option<(Node, rusty_render::Rect)> {
        let at = view::drive_box(cx.scale, cx.size)?;
        let menu = view::drive_menu(&self.chrome, &self.font, cx.scale, self.settings.drive);
        Some((menu, at))
    }

    /// Opens the menu with the current drive in view.
    fn open_drive_menu(&mut self, cx: &Cx) {
        let Some((menu, at)) = self.drive_layer(cx) else {
            return;
        };
        // An option that still holds the focus (`view::held`) is the one to
        // show; otherwise the current drive.
        let here = settings::LETTERS
            .iter()
            .position(|c| *c == self.settings.drive)
            .map(|i| view::DRIVE_FIRST + i as rusty_render::Id);
        let held = view::held(cx.focus);
        let lit = Some(held).filter(|id| *id != view::DRIVE).or(here);
        self.drive_menu = Some(settle(&menu, &self.font, at.w, at.h, 0.0, lit));
        // The focus is still on the select: not a move to scroll to.
        self.drive_seen = cx.focus;
        self.drive_area = (at.w, at.h);
        self.notice.clear();
    }

    /// Input while the menu is open: a click outside or Escape closes it, an
    /// option picks that drive, a wheel turn over it scrolls.
    fn drive_menu_input(&mut self, msg: Msg, cx: &Cx) {
        let last = view::DRIVE_FIRST + settings::LETTERS.len() as rusty_render::Id;
        match (msg.act, msg.id) {
            (Act::Key(Key::Escape), _) | (Act::Activate, view::DRIVE_SCRIM) => {
                self.drive_menu = None;
            }
            (Act::Activate, id) if (view::DRIVE_FIRST..last).contains(&id) => {
                let letter = settings::LETTERS[(id - view::DRIVE_FIRST) as usize];
                self.settings.set_drive(letter);
                self.drive_menu = None;
                self.save();
            }
            (Act::Scroll(dy), view::DRIVE_SCROLL) => {
                let Some((menu, at)) = self.drive_layer(cx) else {
                    return;
                };
                let now = self.drive_menu.unwrap_or(0.0);
                let to = settle(&menu, &self.font, at.w, at.h, now + dy, None);
                self.drive_menu = Some(to);
            }
            _ => {}
        }
    }

    /// Each draw with the menu open: scroll to show the control Tab moved to,
    /// or close it when a resize left no room for a row.
    fn scroll_drive_menu(&mut self, cx: &Cx) {
        let Some(now) = self.drive_menu else { return };
        let Some((menu, at)) = self.drive_layer(cx) else {
            self.drive_menu = None;
            return;
        };
        // Reveal the focused option when the focus moved or the box changed
        // size; the menu's own box, which answers to the select's id, is not
        // a control to scroll to.
        let area = (at.w, at.h);
        let changed = cx.focus != self.drive_seen || area != self.drive_area;
        self.drive_seen = cx.focus;
        self.drive_area = area;
        let moved = cx.focus.filter(|id| changed && *id != view::DRIVE);
        self.drive_menu = Some(settle(&menu, &self.font, at.w, at.h, now, moved));
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        let attempt = self.attempt.take();
        if session.finish(self.wait) {
            if let Some(attempt) = attempt {
                self.confirm(attempt);
            }
        } else {
            let drive = self.settings.drive;
            eprintln!("rusty_wiki: unmounting {drive}: is not confirmed; check the drive");
        }
    }
}

/// `mount`'s line without the advice that only applies to a terminal.
fn in_window(line: &str) -> String {
    let end = line.find("; press Enter").unwrap_or(line.len());
    line[..end].to_owned()
}

impl App for Control {
    /// An open menu outgrows its box: Tab must reach the clipped options, and
    /// `scroll_drive_menu` scrolls to the one it lands on.
    fn reveals_focus(&self, _: WindowKey) -> bool {
        self.drive_menu.is_some()
    }

    fn view(&mut self, cx: &mut Cx) -> Node {
        self.read_session();
        if self.session.is_some() {
            cx.frames.wake_at(cx.now + POLL);
        }
        self.scroll_drive_menu(cx);
        self.ring = cx.focus;
        let model = Model {
            settings: &self.settings,
            state: self.state(),
            notice: &self.notice,
            log: &self.log,
            unresolved: self.unresolved.as_deref().map(marker::drive),
            drive_menu: self.drive_menu,
            drive_id: view::held(cx.focus),
        };
        view::view(&model, &self.chrome, &self.font, cx.scale, cx.size)
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx) {
        if self.drive_menu.is_some() {
            return self.drive_menu_input(msg, cx);
        }
        let select = view::held(Some(msg.id)) == msg.id;
        if select && msg.act == Act::Activate && self.session.is_none() {
            return self.open_drive_menu(cx);
        }
        let Some(id) = clicked(msg) else { return };
        let pasted = (id == view::PASTE)
            .then(|| cx.clipboard.get_text().ok().flatten())
            .flatten();
        self.click(id, pasted);
    }

    fn present(&mut self, _: WindowKey, window: &Arc<Window>, frame: &Frame, font: &mut UiText) {
        let size = window.inner_size();
        if self.presenter.is_none() {
            match CpuPresenter::new(window.clone(), 0xFF00_0000 | self.chrome.base) {
                Ok(presenter) => self.presenter = Some(presenter),
                Err(e) => return eprintln!("window: {e}"),
            }
        }
        let Some(presenter) = &mut self.presenter else {
            return;
        };
        let frame = view::ringed(
            frame.clone(),
            self.ring,
            &self.chrome,
            window.scale_factor() as f32,
        );
        if let Err(e) = presenter.present(&frame, font, (size.width, size.height)) {
            eprintln!("window: {e}");
        }
    }

    fn file_dropped(&mut self, path: PathBuf, _cx: &mut Cx) {
        if self.session.is_some() {
            self.notice = "Unmount before changing settings".to_owned();
            return;
        }
        match self.settings.drop_file(path) {
            Ok(()) => {
                self.notice.clear();
                self.save();
            }
            Err(e) => self.notice = e,
        }
    }
}

impl Control {
    /// The window's state from what is kept beside `file`.
    fn open(file: Option<PathBuf>, program: PathBuf, font: UiText) -> Self {
        let saved = file
            .as_deref()
            .and_then(|f| std::fs::read_to_string(f).ok());
        let marker = file.as_deref().map(Marker::beside);
        let mut control = Self {
            settings: saved.map_or_else(Settings::default, |json| Settings::from_json(&json)),
            unresolved: None,
            attempt: None,
            marker,
            file,
            program,
            wait: UNMOUNT_WAIT,
            session: None,
            mounted: false,
            notice: String::new(),
            log: Vec::new(),
            chrome: Chrome::from_theme(&Theme::default()),
            font,
            presenter: None,
            drive_menu: None,
            drive_seen: None,
            drive_area: (0.0, 0.0),
            ring: None,
        };
        control.reload();
        control
    }
}

/// Opens the window and runs until it closes.
pub fn run() -> Result<(), String> {
    let font = UiText::embedded().ok_or("the embedded fonts did not parse")?;
    let file = settings::file(|key| std::env::var_os(key));
    let program = std::env::current_exe().map_err(|e| format!("this program's path: {e}"))?;
    let control = Control::open(file, program, font);
    let config = Config {
        title: "rusty_wiki".into(),
        size: (760.0, 520.0),
        flags: Default::default(),
        decorations: true,
    };
    shell::run(config, control).map_err(|e| e.to_string())
}

/// The target a message clicks. Hover, press, release and keys other than
/// Enter act on nothing here: a hover must not press Mount.
fn clicked(msg: Msg) -> Option<rusty_render::Id> {
    (msg.act == Act::Activate).then_some(msg.id)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use rusty_render_host::clipboard::{Clipboard, Error as ClipboardError};
    use rusty_render_host::{commands::Commands, Frames};

    use super::*;

    /// A folder of one test's own, removed when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("rusty_wiki-ui-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&path).expect("folder");
            Self(path)
        }

        /// A window keeping its files here, mounting with the stand-in.
        fn window(&self, store: &str) -> Control {
            let name = match cfg!(windows) {
                true => "fake-mount.cmd",
                false => "fake-mount.sh",
            };
            let program = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("fixtures")
                .join(name);
            let font = UiText::embedded().expect("fonts");
            let mut control = Control::open(Some(self.0.join("ui.json")), program, font);
            control.settings.store = Some(store.into());
            control
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn until(control: &mut Control, done: impl Fn(&Control) -> bool) {
        let started = Instant::now();
        while !done(control) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{}",
                control.notice
            );
            std::thread::sleep(Duration::from_millis(10));
            control.read_session();
        }
    }

    fn shown(control: &Control) -> Option<&str> {
        control.unresolved.as_deref().map(marker::drive)
    }

    fn failed(folder: &Folder) {
        let mut control = folder.window("fail.db");
        control.click(view::MOUNT, None);
        until(&mut control, |c| c.session.is_none());
    }

    /// A clipboard that counts its reads.
    #[derive(Default)]
    struct Counting {
        reads: usize,
    }

    impl Clipboard for Counting {
        fn get_text(&mut self) -> Result<Option<String>, ClipboardError> {
            self.reads += 1;
            Ok(Some("not a project".into()))
        }

        fn set_text(&mut self, _: &str) -> Result<(), ClipboardError> {
            Ok(())
        }
    }

    /// Tell `control` one message the way the shell does.
    fn tell(control: &mut Control, clipboard: &mut Counting, id: rusty_render::Id, act: Act) {
        let (mut frames, mut window) = (Frames::default(), Commands::default());
        let mut cx = Cx {
            key: WindowKey::MAIN,
            size: (760.0, 520.0),
            scale: 1.0,
            flags: Default::default(),
            focus: None,
            now: Duration::ZERO,
            frames: &mut frames,
            clipboard,
            dialogs: &mut rusty_render_host::dialogs::Declined,
            window: &mut window,
        };
        control.update(Msg { id, act }, &mut cx);
    }

    #[test]
    fn only_an_activation_acts_through_update() {
        use rusty_ui::Key;
        let folder = Folder::new("acts");
        let mut control = folder.window("ok.db");
        let (mut clipboard, before) = (Counting::default(), control.settings.clone());
        let ids = [
            view::DRIVE,
            view::PASTE,
            view::CLEAR_PROJECT,
            view::WRITE,
            view::REPLAY,
            view::MOUNT,
        ];
        for id in ids {
            for act in [
                Act::Hover { x: 1.0, y: 1.0 },
                Act::Press { x: 1.0, y: 1.0 },
                Act::Release { x: 1.0, y: 1.0 },
                Act::Key(Key::Escape),
                Act::Key(Key::Down),
                Act::Scroll(3.0),
            ] {
                tell(&mut control, &mut clipboard, id, act);
            }
        }
        assert_eq!(clipboard.reads, 0);
        assert_eq!(control.settings, before);
        assert!(control.session.is_none());
        assert!(!folder.0.join("ui.json").exists());
        tell(&mut control, &mut clipboard, view::PASTE, Act::Activate);
        assert_eq!(clipboard.reads, 1);
        // The drive select opens a menu; picking an option sets and saves it.
        tell(&mut control, &mut clipboard, view::DRIVE, Act::Activate);
        assert!(control.drive_menu.is_some());
        assert_eq!(control.settings, before);
        tell(
            &mut control,
            &mut clipboard,
            view::DRIVE_FIRST + 3,
            Act::Activate,
        );
        assert!(control.drive_menu.is_none());
        assert_eq!(control.settings.drive, 'G');
        assert!(folder.0.join("ui.json").exists());
    }

    #[test]
    fn a_clean_exit_clears_the_record() {
        let folder = Folder::new("clean");
        let mut control = folder.window("ok.db");
        control.settings.write = true;
        control.click(view::MOUNT, None);
        until(&mut control, |c| c.mounted);
        control.click(view::MOUNT, None);
        until(&mut control, |c| c.session.is_none());
        assert_eq!(control.unresolved, None);
        assert!(!control.settings.write);
        assert_eq!(folder.window("ok.db").unresolved, None);
    }

    #[test]
    fn a_failure_without_a_status_line_stays_unresolved_until_acknowledged() {
        let folder = Folder::new("failed");
        let mut control = folder.window("fail.db");
        control.click(view::MOUNT, None);
        until(&mut control, |c| c.session.is_none());
        assert!(!control.mounted);
        assert_eq!(shown(&control), Some("X"));

        let mut reopened = folder.window("ok.db");
        assert_eq!(shown(&reopened), Some("X"));
        reopened.click(view::MOUNT, None);
        assert!(reopened.session.is_none(), "no second attempt over it");
        reopened.click(view::ACKNOWLEDGE, None);
        assert_eq!(reopened.unresolved, None);
        assert_eq!(folder.window("ok.db").unresolved, None);
    }

    #[test]
    fn another_window_cannot_mount_over_a_running_one() {
        let folder = Folder::new("second");
        let mut second = folder.window("ok.db");
        let mut first = folder.window("ok.db");
        first.click(view::MOUNT, None);
        second.settings.write = true;
        second.click(view::MOUNT, None);
        assert!(second.session.is_none());
        assert_eq!(second.unresolved, None, "live, not abandoned");
        assert!(!second.settings.write, "the attempt used up the choice");
    }

    #[test]
    fn a_stale_window_cannot_dismiss_a_newer_attempt() {
        let folder = Folder::new("stale");
        failed(&folder);
        let mut stale = folder.window("ok.db");
        let mut other = folder.window("ok.db");
        other.click(view::ACKNOWLEDGE, None);

        // A newer attempt on the same drive, still starting.
        let mut newer = folder.window("ok.db");
        newer.click(view::MOUNT, None);
        stale.click(view::ACKNOWLEDGE, None);
        assert!(stale.notice.contains("Another window"), "{}", stale.notice);
        drop(newer);
        assert_eq!(folder.window("ok.db").unresolved, None);

        // A newer attempt that was abandoned in its turn.
        failed(&folder);
        stale.click(view::ACKNOWLEDGE, None);
        assert!(
            folder.window("ok.db").unresolved.is_some(),
            "not the one shown"
        );
        stale.click(view::ACKNOWLEDGE, None);
        assert_eq!(folder.window("ok.db").unresolved, None, "now it was shown");
    }

    #[test]
    fn closing_before_the_unmount_is_confirmed_is_remembered() {
        let folder = Folder::new("slow");
        let mut control = folder.window("slow.db");
        control.wait = Duration::from_millis(100);
        control.click(view::MOUNT, None);
        drop(control);
        let mut reopened = folder.window("ok.db");
        assert_eq!(shown(&reopened), Some("X"));
        reopened.click(view::ACKNOWLEDGE, None);
        reopened.click(view::MOUNT, None);
        assert!(reopened.session.is_some(), "{}", reopened.notice);
    }

    #[test]
    fn closing_after_a_confirmed_unmount_is_not() {
        let folder = Folder::new("closed");
        let mut control = folder.window("ok.db");
        control.click(view::MOUNT, None);
        drop(control);
        assert_eq!(folder.window("ok.db").unresolved, None);
    }

    #[test]
    fn nothing_starts_unrecorded_and_a_start_that_fails_leaves_no_record() {
        let folder = Folder::new("unrecorded");
        let mut control = folder.window("ok.db");
        control.program = "no-such-program".into();
        control.click(view::MOUNT, None);
        assert!(control.session.is_none());
        assert_eq!(control.unresolved, None);

        let blocker = folder.0.join("a-file");
        std::fs::write(&blocker, "").expect("file");
        let mut control = folder.window("ok.db");
        control.marker = Some(Marker::beside(&blocker.join("ui.json")));
        control.click(view::MOUNT, None);
        assert!(control.session.is_none(), "{}", control.notice);
    }

    #[test]
    fn terminal_advice_is_left_out_of_the_log() {
        let said = "mounted read-only on X:; press Enter to unmount";
        assert_eq!(in_window(said), "mounted read-only on X:");
        assert_eq!(in_window("io: no such file"), "io: no such file");
    }

    #[test]
    fn an_open_drive_menu_closes_without_a_change_and_only_an_option_picks() {
        let folder = Folder::new("drive-menu");
        let mut control = folder.window("ok.db");
        let mut clipboard = Counting::default();
        let before = control.settings.clone();
        for close in [
            (view::DRIVE_SCRIM, Act::Activate),
            (view::DRIVE_SCROLL, Act::Key(Key::Escape)),
        ] {
            tell(&mut control, &mut clipboard, view::DRIVE, Act::Activate);
            assert!(control.drive_menu.is_some());
            // Nothing but the menu acts while it is open.
            tell(&mut control, &mut clipboard, view::WRITE, Act::Activate);
            tell(&mut control, &mut clipboard, view::DRIVE, Act::Activate);
            assert!(control.drive_menu.is_some());
            assert_eq!(control.settings, before);
            tell(&mut control, &mut clipboard, close.0, close.1);
            assert!(control.drive_menu.is_none());
            assert_eq!(control.settings, before);
        }
        assert!(!folder.0.join("ui.json").exists(), "closing saves nothing");
        tell(&mut control, &mut clipboard, view::DRIVE, Act::Activate);
        let last = view::DRIVE_FIRST + settings::LETTERS.len() as rusty_render::Id;
        tell(&mut control, &mut clipboard, last, Act::Activate);
        assert!(
            control.drive_menu.is_some(),
            "past the last option is no option"
        );
        assert_eq!(control.settings, before);
    }

    #[test]
    fn the_select_keeps_the_focus_a_chosen_option_had_and_opens_again_from_it() {
        let folder = Folder::new("drive-focus");
        let mut control = folder.window("ok.db");
        let mut clipboard = Counting::default();
        let option = view::DRIVE_FIRST + 2;
        tell(&mut control, &mut clipboard, view::DRIVE, Act::Activate);
        tell(&mut control, &mut clipboard, option, Act::Activate);
        assert!(control.drive_menu.is_none());
        // The shell's focus is still the option; the closed page answers to it.
        assert_eq!(view::held(Some(option)), option);
        assert_eq!(view::held(Some(view::PASTE)), view::DRIVE);
        assert_eq!(view::held(None), view::DRIVE);
        tell(&mut control, &mut clipboard, option, Act::Activate);
        assert!(
            control.drive_menu.is_some(),
            "Enter on the held select reopens"
        );
    }

    #[test]
    fn a_resize_that_leaves_no_room_closes_the_menu_and_the_keyboard_recovers() {
        let folder = Folder::new("drive-resize");
        let mut control = folder.window("ok.db");
        let mut clipboard = Counting::default();
        tell(&mut control, &mut clipboard, view::DRIVE, Act::Activate);
        assert!(control.drive_menu.is_some());
        let (mut frames, mut window) = (Frames::default(), Commands::default());
        let mut cx = Cx {
            key: WindowKey::MAIN,
            size: (760.0, 20.0),
            scale: 1.0,
            flags: Default::default(),
            focus: Some(view::DRIVE),
            now: Duration::ZERO,
            frames: &mut frames,
            clipboard: &mut clipboard,
            dialogs: &mut rusty_render_host::dialogs::Declined,
            window: &mut window,
        };
        let _ = control.view(&mut cx);
        assert!(
            control.drive_menu.is_none(),
            "no row fits, so the page returns"
        );
        assert!(!control.reveals_focus(WindowKey::MAIN));
        // Opening again with no room does nothing, and nothing was chosen.
        control.update(
            Msg {
                id: view::DRIVE,
                act: Act::Activate,
            },
            &mut cx,
        );
        assert!(control.drive_menu.is_none());
        assert!(!folder.0.join("ui.json").exists());
    }

    #[test]
    fn a_resize_reveals_the_focused_option_but_a_wheel_turn_is_kept() {
        let folder = Folder::new("drive-reveal");
        let mut control = folder.window("ok.db");
        let mut clipboard = Counting::default();
        let (mut frames, mut window) = (Frames::default(), Commands::default());
        let focus = view::DRIVE_FIRST + 20; // X:
        let mut cx = Cx {
            key: WindowKey::MAIN,
            size: (760.0, 520.0),
            scale: 1.0,
            flags: Default::default(),
            focus: Some(view::DRIVE),
            now: Duration::ZERO,
            frames: &mut frames,
            clipboard: &mut clipboard,
            dialogs: &mut rusty_render_host::dialogs::Declined,
            window: &mut window,
        };
        control.update(
            Msg {
                id: view::DRIVE,
                act: Act::Activate,
            },
            &mut cx,
        );
        let visible = |control: &Control, cx: &Cx| {
            let (menu, at) = control.drive_layer(cx).expect("room");
            let at_offset = control.drive_menu.expect("open");
            rusty_ui::settle(&menu, &control.font, at.w, at.h, at_offset, Some(focus)) == at_offset
        };
        cx.focus = Some(focus);
        let _ = control.view(&mut cx);
        assert!(visible(&control, &cx), "Tab brought X: into view");
        // A wheel turn away with the same geometry stays put.
        control.update(
            Msg {
                id: view::DRIVE_SCROLL,
                act: Act::Scroll(-40.0),
            },
            &mut cx,
        );
        let turned = control.drive_menu;
        let _ = control.view(&mut cx);
        assert_eq!(control.drive_menu, turned);
        // A shorter window shrinks the box: X: is revealed again.
        cx.size = (760.0, 200.0);
        let _ = control.view(&mut cx);
        assert!(visible(&control, &cx), "the resize kept X: in view");
    }

    #[test]
    fn reopening_shows_the_option_that_still_holds_the_focus() {
        let folder = Folder::new("drive-reopen");
        let mut control = folder.window("ok.db");
        let mut clipboard = Counting::default();
        let (mut frames, mut window) = (Frames::default(), Commands::default());
        let first = view::DRIVE_FIRST; // D:, far from the default X:
        let mut cx = Cx {
            key: WindowKey::MAIN,
            size: (760.0, 520.0),
            scale: 1.0,
            flags: Default::default(),
            focus: Some(first),
            now: Duration::ZERO,
            frames: &mut frames,
            clipboard: &mut clipboard,
            dialogs: &mut rusty_render_host::dialogs::Declined,
            window: &mut window,
        };
        control.update(
            Msg {
                id: first,
                act: Act::Activate,
            },
            &mut cx,
        );
        let (menu, at) = control.drive_layer(&cx).expect("room");
        let offset = control.drive_menu.expect("open");
        let shown = rusty_ui::settle(&menu, &control.font, at.w, at.h, offset, Some(first));
        assert_eq!(shown, offset, "D: is in view, not X:");
        assert_eq!(offset, 0.0);
    }
}
