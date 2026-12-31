//! The window itself: state, clicks and the running mount.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rusty_render::{Chrome, Frame, Node, Theme, UiText};
use rusty_render_host::cpu::CpuPresenter;
use rusty_render_host::shell::{self, App, Config, Cx};
use rusty_ui::Msg;
use winit::window::Window;

use super::marker::Marker;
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
    unresolved: Option<String>,
    /// How long closing waits for the unmount to be confirmed.
    wait: Duration,
    mounted: bool,
    notice: String,
    log: Vec<String>,
    chrome: Chrome,
    font: UiText,
    presenter: Option<CpuPresenter>,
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
        if let Err(e) = marker.claim(self.settings.drive) {
            self.unresolved = marker.read();
            return self.fail(format!("Could not record the mount: {e}"));
        }
        match Session::start(&self.program, &args) {
            Ok(session) => {
                self.session = Some(session);
                self.mounted = false;
                self.log.clear();
                self.notice = "Mounting…".to_owned();
            }
            Err(e) => {
                self.release();
                self.fail(format!("Could not start: {e}"));
            }
        }
    }

    /// An attempt that did not start still uses up its per-mount choices.
    fn fail(&mut self, why: String) {
        self.settings.read_only();
        self.notice = why;
    }

    /// Removes the record; if that fails the mount stays unresolved.
    fn release(&mut self) {
        let Some(marker) = &self.marker else { return };
        if let Err(e) = marker.clear() {
            self.notice = format!("Could not clear the mount record: {e}");
        }
        self.unresolved = marker.read();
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
        // Only a successful exit is proof: a failed one may have mounted
        // without its status line arriving.
        if status.success() {
            self.notice = "Unmounted".to_owned();
            self.release();
        } else {
            self.notice = "The mount ended with an error: see below".to_owned();
            self.unresolved = self.marker.as_ref().and_then(Marker::read);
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
            view::ACKNOWLEDGE => self.release(),
            view::DRIVE => self.settings.next_drive(),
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

impl Drop for Control {
    fn drop(&mut self) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        if session.finish(self.wait) {
            self.release();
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
    fn view(&mut self, cx: &mut Cx) -> Node {
        self.read_session();
        if self.session.is_some() {
            cx.frames.wake_at(cx.now + POLL);
        }
        let model = Model {
            settings: &self.settings,
            state: self.state(),
            notice: &self.notice,
            log: &self.log,
            unresolved: self.unresolved.as_deref(),
        };
        view::view(&model, &self.chrome, &self.font, cx.scale, cx.size)
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx) {
        let pasted = (msg.id == view::PASTE)
            .then(|| cx.clipboard.get_text().ok().flatten())
            .flatten();
        self.click(msg.id, pasted);
    }

    fn present(&mut self, window: &Arc<Window>, frame: &Frame, font: &mut UiText) {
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
        if let Err(e) = presenter.present(frame, font, (size.width, size.height)) {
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
        Self {
            settings: saved.map_or_else(Settings::default, |json| Settings::from_json(&json)),
            unresolved: marker.as_ref().and_then(Marker::read),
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
        }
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

#[cfg(test)]
mod tests {
    use std::time::Instant;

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

    #[test]
    fn a_clean_exit_clears_the_record() {
        let folder = Folder::new("clean");
        let mut control = folder.window("ok.db");
        control.settings.write = true;
        control.click(view::MOUNT, None);
        assert_eq!(folder.window("ok.db").unresolved.as_deref(), Some("X"));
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
        assert_eq!(control.unresolved.as_deref(), Some("X"));

        let mut reopened = folder.window("ok.db");
        assert_eq!(reopened.unresolved.as_deref(), Some("X"));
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
        assert!(!second.settings.write, "the attempt used up the choice");
    }

    #[test]
    fn closing_before_the_unmount_is_confirmed_is_remembered() {
        let folder = Folder::new("slow");
        let mut control = folder.window("slow.db");
        control.wait = Duration::from_millis(100);
        control.click(view::MOUNT, None);
        drop(control);
        assert_eq!(folder.window("ok.db").unresolved.as_deref(), Some("X"));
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
}
