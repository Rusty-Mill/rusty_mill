//! The window itself: state, clicks and the running mount.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rusty_render::{Chrome, Frame, Node, Theme, UiText};
use rusty_render_host::cpu::CpuPresenter;
use rusty_render_host::shell::{self, App, Config, Cx};
use rusty_ui::Msg;
use winit::window::Window;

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
        let args = match self.settings.mount_args() {
            Ok(args) => args,
            Err(missing) => return self.notice = missing.to_owned(),
        };
        let started = std::env::current_exe().and_then(|exe| Session::start(&exe, &args));
        match started {
            Ok(session) => {
                self.session = Some(session);
                self.mounted = false;
                self.log.clear();
                self.notice = "Mounting…".to_owned();
                self.settings.unconfirmed = Some(self.settings.drive);
                self.save();
            }
            Err(e) => self.notice = format!("Could not start: {e}"),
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
        let (notice, confirmed) = outcome(self.mounted, status.success());
        self.notice = notice.to_owned();
        if confirmed {
            self.settings.unconfirmed = None;
        }
        self.session = None;
        self.settings.read_only();
        self.save();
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

/// What to say when the child ends, and whether the drive is known to be free:
/// it is if nothing was ever mounted, or the unmount succeeded.
fn outcome(mounted: bool, success: bool) -> (&'static str, bool) {
    match (mounted, success) {
        (_, true) => ("Unmounted", true),
        (false, false) => ("The mount failed: see below", true),
        (true, false) => ("Ended with an error: check the drive and see below", false),
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        if session.finish(UNMOUNT_WAIT) {
            self.settings.unconfirmed = None;
            self.save();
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

/// Opens the window and runs until it closes.
pub fn run() -> Result<(), String> {
    let font = UiText::embedded().ok_or("the embedded fonts did not parse")?;
    let file = settings::file(|key| std::env::var_os(key));
    let saved = file
        .as_deref()
        .and_then(|f| std::fs::read_to_string(f).ok());
    let settings = saved.map_or_else(Settings::default, |json| Settings::from_json(&json));
    let notice = settings.unconfirmed.map_or_else(String::new, |drive| {
        format!("Last mount on {drive}: was not confirmed unmounted")
    });
    let control = Control {
        settings,
        file,
        session: None,
        mounted: false,
        notice,
        log: Vec::new(),
        chrome: Chrome::from_theme(&Theme::default()),
        font,
        presenter: None,
    };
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
    use super::*;

    #[test]
    fn only_a_clean_or_never_started_mount_frees_the_drive() {
        assert!(outcome(true, true).1);
        assert!(outcome(false, true).1);
        assert!(outcome(false, false).1);
        assert!(!outcome(true, false).1);
    }

    #[test]
    fn terminal_advice_is_left_out_of_the_log() {
        let said = "mounted read-only on X:; press Enter to unmount";
        assert_eq!(in_window(said), "mounted read-only on X:");
        assert_eq!(in_window("io: no such file"), "io: no such file");
    }
}
