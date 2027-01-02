//! `wheelhouse [--gpu] [--config <path>] [--profile <name>] [--cwd <dir>]
//! [--setup] [--markdown-stdin] [<socket> [block]] [-- <program> [args...]]`: show a rusty_mux
//! block's window in rusty_term's native window, starting with that block
//! focused. Without a socket it uses `$RUSTY_MUX_SOCKET`, else the default
//! socket (C69, `rusty_mux_proto::endpoint`), starting a server there if
//! none answers (`rusty_mux_client::autostart`). Without a block id it
//! creates a session, window and block first; that block runs the program
//! after `--`, else the profile's or the config's `shell`, in `--cwd`, else
//! the profile's or the config's `cwd`. Splits and new windows run the same
//! shell. The window follows the server's layout and shared focus; typing
//! goes to the focused block, whose input lease this client holds.
//! rusty_term's config file sets fonts and colours; `--gpu` draws with the
//! GPU renderer, and `--setup` opens setup, as they do for rusty_term.
//!
//! `wheelhouse --markdown-stdin < notes.md` supplies a read-only Markdown
//! tab to each window (UTF-8, up to 8 KiB). No document file is opened.
//!
//! On Windows a release build opens no console. Messages go to the launching
//! terminal, which does not wait for a direct launch; with no terminal, only
//! a fatal error is shown, in a message box (`report`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod report;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: wheelhouse [--gpu] [--config <path>] [--profile <name>] \
                     [--cwd <dir>] [--setup] [--markdown-stdin] [<socket> [block]] [-- <program> [args...]]";

fn main() -> ExitCode {
    let args = match Args::parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            report::Report::start().fatal(&format!("{err}\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    // Windows GUI builds attach to the parent console in Report::start.
    // That can replace cmd.exe's redirected stdin. Consume the bounded
    // snapshot first; holding a StdinLock alone does not pin the handle.
    let input = args
        .markdown_stdin
        .then(|| wheelhouse::markdown::Snapshot::supplied(std::io::stdin().lock()))
        .transpose();
    let report = report::Report::start();
    let markdown = match input {
        Ok(snapshot) => snapshot,
        Err(err) => {
            report.fatal(&format!("--markdown-stdin: {err}"));
            return ExitCode::FAILURE;
        }
    };
    let socket = match args.socket.clone() {
        Some(socket) => PathBuf::from(socket),
        None => match default_socket() {
            Ok(socket) => socket,
            Err(err) => {
                report.fatal(&err);
                return ExitCode::from(2);
            }
        },
    };
    match run(socket, &args, markdown) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            report.fatal(&err);
            ExitCode::FAILURE
        }
    }
}

/// The command line, as `wheelhouse` reads it. `--gpu`, `--config`
/// and `--setup` are read again by rusty_term's window from the process's
/// arguments; they are checked here so a typo is an error.
#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    markdown_stdin: bool,
    socket: Option<OsString>,
    block: Option<OsString>,
    profile: Option<String>,
    cwd: Option<PathBuf>,
    /// The program after `--` and its arguments.
    command: Option<(String, Vec<String>)>,
}

impl Args {
    fn parse(raw: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
        let mut args = Args::default();
        let mut raw = raw.into_iter();
        let mut positional = Vec::new();
        while let Some(arg) = raw.next() {
            let Some(text) = arg.to_str() else {
                positional.push(arg);
                continue;
            };
            let (flag, inline) = match text.split_once('=') {
                Some((flag, v)) if flag.starts_with("--") => (flag, Some(OsString::from(v))),
                _ => (text, None),
            };
            match flag {
                "--" if inline.is_none() => {
                    args.command = Some(command(raw.by_ref())?);
                    break;
                }
                "--gpu" | "--setup" if inline.is_none() => {}
                "--markdown-stdin" if inline.is_none() => args.markdown_stdin = true,
                "--config" => {
                    value(inline, &mut raw, "--config")?;
                }
                "--profile" => args.profile = Some(utf8(value(inline, &mut raw, "--profile")?)?),
                "--cwd" => args.cwd = Some(PathBuf::from(value(inline, &mut raw, "--cwd")?)),
                _ if text.starts_with('-') => return Err(format!("unknown option `{text}`")),
                _ => positional.push(arg),
            }
        }
        let mut positional = positional.into_iter();
        args.socket = positional.next();
        args.block = positional.next();
        if positional.next().is_some() {
            return Err("too many arguments".into());
        }
        if args.block.is_some() && args.command.is_some() {
            return Err(
                "a program after `--` runs only in a new session, not in a given block".into(),
            );
        }
        Ok(args)
    }
}

/// `flag`'s value: the one after its `=`, else the next argument.
fn value(
    inline: Option<OsString>,
    raw: &mut impl Iterator<Item = OsString>,
    flag: &str,
) -> Result<OsString, String> {
    inline
        .or_else(|| raw.next())
        .ok_or_else(|| format!("`{flag}` needs a value"))
}

fn utf8(arg: OsString) -> Result<String, String> {
    arg.into_string()
        .map_err(|arg| format!("`{}` is not UTF-8", arg.to_string_lossy()))
}

/// The program and arguments after `--`; nothing after it is an error.
fn command(rest: impl Iterator<Item = OsString>) -> Result<(String, Vec<String>), String> {
    let mut rest = rest.map(utf8);
    let program = rest.next().ok_or("`--` needs a program")??;
    let args = rest.collect::<Result<Vec<_>, _>>()?;
    Ok((program, args))
}

/// The socket when none is named: `$RUSTY_MUX_SOCKET`, else the default,
/// on which a server is started if nothing answers (C69).
fn default_socket() -> Result<PathBuf, String> {
    use rusty_mux_proto::endpoint::{Origin, resolve};
    let (socket, origin) = resolve(None, |name| std::env::var_os(name))?;
    #[cfg(any(target_os = "linux", windows))]
    if origin == Origin::Default {
        rusty_mux_client::autostart::ensure(&socket)?;
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (origin, Origin::Default);
    Ok(socket)
}

/// What new blocks run: the command line over the profile over the config
/// file, as rusty_term's local mode chose its shells.
fn start(
    args: &Args,
    config: &rusty_term::config::Config,
) -> Result<wheelhouse::source::Start, String> {
    use rusty_mux_proto::{Launch, Program};
    let shell = config
        .shell
        .as_deref()
        .and_then(rusty_term::backend::shell_program)
        .map(|(command, args)| Program { command, args });
    let program = match &args.command {
        Some((command, args)) => Some(Program {
            command: command.clone(),
            args: args.clone(),
        }),
        None => shell.clone(),
    };
    let cwd = match args.cwd.as_ref().or(config.cwd.as_ref()) {
        Some(dir) => Some(
            std::path::absolute(dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .into_os_string()
                .into_string()
                .map_err(|dir| format!("{} is not UTF-8", dir.to_string_lossy()))?,
        ),
        None => None,
    };
    Ok(wheelhouse::source::Start {
        first: Launch {
            program,
            cwd,
            ..Launch::default()
        },
        shell,
        hosts: None,
    })
}

#[cfg(any(target_os = "linux", windows))]
fn run(
    socket: PathBuf,
    args: &Args,
    markdown: Option<wheelhouse::markdown::Snapshot>,
) -> Result<(), String> {
    use rusty_mux_core::BlockId;
    use wheelhouse::source::attach_with;

    let block = match &args.block {
        Some(id) => {
            let id = id.to_str().ok_or("block id is not UTF-8")?;
            Some(BlockId::from_uuid(
                id.parse().map_err(|e| format!("block id: {e}"))?,
            ))
        }
        None => None,
    };
    // rusty_term reads `--config` from these, before `--`, as its window
    // does.
    let process: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let own = rusty_term::config::own_args(&process);
    let (mut config, warnings) = rusty_term::config::Config::load(own);
    for w in &warnings {
        eprintln!("wheelhouse: {w}");
    }
    if config.grapheme_clustering == Some(true) {
        eprintln!(
            "wheelhouse: `grapheme_clustering` does not reach mux blocks; set \
             \"grapheme_clustering\": true in the mux config's \"server\" section"
        );
    }
    if let Some(warning) = args
        .profile
        .as_deref()
        .and_then(|p| config.apply_profile(p))
    {
        eprintln!("wheelhouse: {warning}");
    }
    let mut start = start(args, &config)?;
    start.hosts = Some(hosts(&socket));
    let attached = attach_with(&socket, block, start)?;
    let events = attached.events;
    let board = wheelhouse::lel::Board::from_config(&config);
    // One count for every window's chip: a read in any window shows in all.
    let waiting = wheelhouse::lel::Waiting::default();
    let portfolio = wheelhouse::portfolio::from_settings(&config);
    // What the config and the OS ask of glass chrome (reduced transparency,
    // increased contrast), read once for the glass tabs (board, portfolio, let em loose).
    let glass = rusty_term::gui::glass_flags::flags(&config);
    // How see-through a tab's content panel is asked to be (D1142): opaque
    // unless `panel_opacity` is set, and a bad value is said once and ignored.
    let panel_of = |tab: &str| {
        wheelhouse::glass::panel_opacity(|s, k| config.hosted(s, k), tab).unwrap_or_else(|e| {
            eprintln!("wheelhouse: {e}");
            1.0
        })
    };
    let (board_panel, portfolio_panel) = (panel_of("board"), panel_of("portfolio"));
    // Hosted tabs, in strip order: each window builds its own.
    let tabs = move || -> Vec<Box<dyn rusty_term::gui::ExternalTab>> {
        let lel = wheelhouse::lel::LelHost::new(board.clone(), waiting.clone(), glass)
            .map(|h| Box::new(h) as Box<dyn rusty_term::gui::ExternalTab>);
        let waiting_on_you = wheelhouse::lel::WaitingHost::new(board.clone())
            .map(|h| Box::new(h) as Box<dyn rusty_term::gui::ExternalTab>);
        let mill_board = wheelhouse::board::BoardHost::new(board.clone(), glass).map(|h| {
            Box::new(h.with_panel_opacity(board_panel)) as Box<dyn rusty_term::gui::ExternalTab>
        });
        let portfolio =
            wheelhouse::portfolio::PortfolioHost::new(portfolio.clone(), glass).map(|h| {
                Box::new(h.with_panel_opacity(portfolio_panel))
                    as Box<dyn rusty_term::gui::ExternalTab>
            });
        let preview = markdown
            .clone()
            .and_then(wheelhouse::markdown::PreviewHost::new)
            .map(|h| Box::new(h) as Box<dyn rusty_term::gui::ExternalTab>);
        lel.into_iter()
            .chain(waiting_on_you)
            .chain(mill_board)
            .chain(portfolio)
            .chain(preview)
            .collect()
    };
    rusty_term::gui::run_attached_tabs(
        &attached.source,
        &tabs,
        attached.first,
        attached.focus,
        &config,
        |remote| events.follow(remote),
    )
    .map_err(|e| e.to_string())
}

/// The other hosts the switcher lists (C58): those `rusty-mux-ctl` reads,
/// and this machine's server, so a window pointed at another host can
/// come back.
#[cfg(any(target_os = "linux", windows))]
fn hosts(socket: &std::path::Path) -> wheelhouse::hub::Hosts {
    let label = wheelhouse::session::local_host();
    let dialer = wheelhouse::dialer::Dialer {
        home: Some((label.clone(), socket.to_owned())),
        ..wheelhouse::dialer::Dialer::from_env()
    };
    wheelhouse::hub::Hosts {
        names: dialer.names(),
        current: Some(label),
        dial: std::sync::Arc::new(dialer),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn run(
    _socket: PathBuf,
    _args: &Args,
    _markdown: Option<wheelhouse::markdown::Snapshot>,
) -> Result<(), String> {
    Err("the client runs on Linux and Windows only".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_stdin_is_opt_in_and_not_a_child_flag() {
        assert!(parse(&["--markdown-stdin"]).unwrap().markdown_stdin);
        assert!(
            !parse(&["--", "cat", "--markdown-stdin"])
                .unwrap()
                .markdown_stdin
        );
    }

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn no_arguments_is_the_default_socket() {
        assert_eq!(parse(&[]), Ok(Args::default()));
        assert_eq!(parse(&["--gpu", "--setup"]), Ok(Args::default()));
    }

    #[test]
    fn a_socket_block_or_command_are_read() {
        let args = parse(&[
            "--cwd",
            "/tmp",
            "--profile",
            "work",
            "s.sock",
            "--",
            "htop",
            "-d",
            "5",
        ])
        .expect("parsed");
        assert_eq!(args.socket.as_deref(), Some("s.sock".as_ref()));
        assert_eq!(args.block, None);
        assert_eq!(args.cwd, Some(PathBuf::from("/tmp")));
        assert_eq!(args.profile.as_deref(), Some("work"));
        assert_eq!(
            args.command,
            Some(("htop".into(), vec!["-d".into(), "5".into()]))
        );
        let args = parse(&["--cwd", "/tmp", "s.sock", "b"]).expect("parsed");
        assert_eq!(args.block.as_deref(), Some("b".as_ref()));
    }

    #[test]
    fn a_flag_after_the_separator_is_the_programs() {
        let args = parse(&["--", "ls", "--cwd"]).expect("parsed");
        assert_eq!(args.cwd, None);
        assert_eq!(args.command, Some(("ls".into(), vec!["--cwd".into()])));
    }

    #[test]
    fn bad_command_lines_are_errors() {
        assert!(parse(&["a", "b", "c"]).is_err());
        assert!(parse(&["--cwd"]).is_err());
        assert!(parse(&["--"]).is_err());
        assert!(parse(&["--fullscreen"]).is_err());
        assert!(parse(&["s.sock", "b", "--", "htop"]).is_err());
    }

    #[test]
    fn values_may_follow_an_equals_sign() {
        let args = parse(&["--cwd=/tmp", "--profile=work", "--config=c.toml"]).expect("parsed");
        assert_eq!(args.cwd, Some(PathBuf::from("/tmp")));
        assert_eq!(args.profile.as_deref(), Some("work"));
        assert!(parse(&["--gpu=yes"]).is_err());
    }

    #[test]
    fn a_shell_with_arguments_is_split_into_words() {
        let config = rusty_term::config::Config {
            shell: Some("bash --login -i".into()),
            ..Default::default()
        };
        let made = start(&Args::default(), &config).expect("start");
        let shell = made.shell.expect("shell");
        assert_eq!(shell.command, "bash");
        assert_eq!(shell.args, ["--login", "-i"]);
        assert_eq!(made.first.program, Some(shell));
    }

    #[test]
    fn the_command_line_wins_over_the_config() {
        let config = rusty_term::config::Config {
            shell: Some("fish".into()),
            cwd: Some(PathBuf::from("/srv")),
            ..Default::default()
        };
        let args = parse(&["--cwd", "/tmp", "--", "htop"]).expect("parsed");
        let made = start(&args, &config).expect("start");
        let first = made.first.program.expect("program");
        assert_eq!(first.command, "htop");
        assert_eq!(made.first.cwd, absolute("/tmp"));
        assert_eq!(made.shell.map(|p| p.command), Some("fish".into()));

        let made = start(&Args::default(), &config).expect("start");
        assert_eq!(made.first.program.map(|p| p.command), Some("fish".into()));
        assert_eq!(made.first.cwd, absolute("/srv"));
    }

    /// `path` as `start` makes it absolute: on Windows `/tmp` gains the
    /// current drive.
    fn absolute(path: &str) -> Option<String> {
        let made = std::path::absolute(path).expect("absolute");
        Some(made.to_str().expect("UTF-8").to_owned())
    }
}
