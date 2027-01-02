//! Hand-check probe for the host's OS services (card #1863): `cargo run -p
//! rusty_render_host --features softbuffer,dialogs,clipboard --example
//! dialogs`. Buttons open the native Open, Save and Yes/No dialogs, copy a
//! fixed line to the clipboard and check what comes back; a file dropped on
//! the window is listed. Results show in the window and on stderr.
//!
//! What a result proves: `None` means cancelled *or* no backend (the adapter
//! cannot tell them apart), and `No` means No, dismissed *or* no backend. A
//! quiet stderr does not show a backend is present; only a dialog that
//! actually appeared does. Use disposable files only: the probe prints file
//! names (not paths) and never prints clipboard contents, only whether they
//! equal its own fixed line.

use std::path::PathBuf;
use std::sync::Arc;

use rusty_render::{Frame, Node, UiText, Weight};
use rusty_render_host::cpu::CpuPresenter;
use rusty_render_host::dialogs::Level;
use rusty_render_host::shell::{App, Config, Cx, run};
use rusty_ui::{Act, Msg};
use winit::window::Window;

const BG: u32 = 0x0018_1A1F;
const RAISED: u32 = 0x0028_2C34;
const ACCENT: u32 = 0x003B_82F6;
const TEXT: u32 = 0x00E6_E8EB;
const COPIED: &str = "rusty_render_host clipboard probe ünï";
/// The buttons' ids, in order; the labels are in `LABELS`.
const OPEN: u32 = 1;
const LABELS: [&str; 5] = ["Open…", "Save…", "Yes / No…", "Copy", "Paste"];

#[derive(Default)]
struct Probe {
    /// One line per action taken, newest last.
    log: Vec<String>,
    presenter: Option<CpuPresenter>,
}

impl Probe {
    fn note(&mut self, line: String) {
        eprintln!("{line}");
        self.log.push(line);
        if self.log.len() > 12 {
            self.log.remove(0);
        }
    }
}

/// A file's name only: a full path can name a private folder.
fn name(path: &std::path::Path) -> String {
    path.file_name()
        .map_or("?".into(), |n| n.to_string_lossy().into_owned())
}

fn shown(path: Option<PathBuf>) -> String {
    path.map_or("None (cancelled or no backend)".into(), |p| {
        format!("chose {}", name(&p))
    })
}

/// What the clipboard held, without printing it.
fn paste(got: Result<Option<String>, rusty_render_host::clipboard::Error>) -> String {
    match got {
        Ok(Some(t)) if t == COPIED => "the probe's own line".into(),
        Ok(Some(t)) => format!("other text, {} chars (not shown)", t.chars().count()),
        Ok(None) => "no text".into(),
        Err(e) => e.to_string(),
    }
}

impl App for Probe {
    fn view(&mut self, cx: &mut Cx) -> Node {
        let s = cx.scale;
        let button = |i: usize| {
            let id = OPEN + i as u32;
            let fill = if cx.focus == Some(id) { ACCENT } else { RAISED };
            Node::row()
                .id(id)
                .focusable()
                .fill(fill, 6.0 * s)
                .height(36.0 * s)
                .pad(10.0 * s)
                .child(Node::text(LABELS[i], Weight::Regular, 14.0 * s, TEXT))
        };
        Node::column()
            .fill(BG, 0.0)
            .pad(16.0 * s)
            .gap(10.0 * s)
            .child(Node::text(
                "Host services probe",
                Weight::Medium,
                20.0 * s,
                TEXT,
            ))
            .child(
                Node::row()
                    .gap(8.0 * s)
                    .children((0..LABELS.len()).map(button)),
            )
            .child(Node::text(
                "Drop a file on this window to list it.",
                Weight::Regular,
                13.0 * s,
                TEXT,
            ))
            .children(
                self.log
                    .iter()
                    .map(|l| Node::text(l.as_str(), Weight::Regular, 13.0 * s, TEXT)),
            )
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx) {
        if msg.act != Act::Activate {
            return;
        }
        let Some(which) = msg.id.checked_sub(OPEN) else {
            return;
        };
        let line = match which {
            0 => format!("Open: {}", shown(cx.dialogs.open_file("Open a file", &[]))),
            1 => format!(
                "Save: {}",
                shown(cx.dialogs.save_file("Save as", "probe.txt"))
            ),
            2 => {
                let yes = cx
                    .dialogs
                    .confirm(Level::Warning, "Probe", "Press Yes or No.");
                format!(
                    "Yes/No: {}",
                    if yes {
                        "Yes"
                    } else {
                        "No, dismissed or no backend"
                    }
                )
            }
            3 => format!("Copy: {:?}", cx.clipboard.set_text(COPIED)),
            4 => format!("Paste: {}", paste(cx.clipboard.get_text())),
            _ => return,
        };
        self.note(line);
    }

    fn file_dropped(&mut self, path: PathBuf, _cx: &mut Cx) {
        self.note(format!("Dropped: {}", name(&path)));
    }

    fn present(&mut self, window: &Arc<Window>, frame: &Frame, font: &mut UiText) {
        let size = window.inner_size();
        if self.presenter.is_none() {
            match CpuPresenter::new(window.clone(), BG) {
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
    let config = Config {
        title: "host services probe".into(),
        size: (640.0, 420.0),
        flags: Default::default(),
        decorations: true,
    };
    if let Err(e) = run(config, Probe::default()) {
        eprintln!("dialogs: {e}");
        std::process::exit(1);
    }
}
