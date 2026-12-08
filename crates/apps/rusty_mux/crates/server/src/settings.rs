//! The server's part of the config file: its `server` section, which sets
//! what a new block runs and where (C38).

use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;

use rusty_tokio::sync::oneshot;

use rusty_mux_script::Defaults;

use crate::Config;

/// The largest config file the server reads.
const LIMIT: u64 = rusty_mux_script::overlay::MAX_BYTES;

/// What a reload reads the config with: [`reloader`], or in tests one that
/// stalls on cue.
pub(crate) type Loader = Arc<dyn Fn(&Config) -> Result<Config, String> + Send + Sync>;

/// [`read`] for `reload-config`.
pub(crate) fn reloader() -> Loader {
    Arc::new(|base| read(base, When::Reload))
}

/// A loader that reads only on cue, one go per read, then sets `cwd`
/// to `/tmp`: a filesystem that stalls until the test says. For the unix
/// tests that start `/bin/sh`.
#[cfg(all(test, unix))]
pub(crate) fn stalled() -> (Loader, std::sync::mpsc::Sender<()>) {
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let wait = std::sync::Mutex::new(wait);
    let loader: Loader = Arc::new(move |base: &Config| {
        wait.lock()
            .map_err(|e| e.to_string())?
            .recv()
            .map_err(|e| e.to_string())?;
        Ok(Config {
            cwd: "/tmp".into(),
            ..base.clone()
        })
    });
    (loader, go)
}

/// What a reload read: the new settings, and the keymap beside them.
pub(crate) type Loaded = (Result<Config, String>, Option<Keymap>);

/// Runs `loader` on `base` on a thread of its own, never joined: a read
/// stalled on a hung filesystem holds that thread, not the server's one,
/// and cannot hold up the server's exit. The receiver gets the result.
pub(crate) fn load_apart(loader: Loader, base: Config) -> io::Result<oneshot::Receiver<Loaded>> {
    let (tx, rx) = oneshot::channel();
    std::thread::Builder::new()
        .name("rusty-mux-config".into())
        .spawn(move || {
            let config = loader(&base);
            let keymap = config.is_ok().then(|| keymap(&base)).flatten();
            // The server may have stopped waiting; nothing is lost.
            let _ = tx.send((config, keymap));
        })?;
    Ok(rx)
}

/// The key bindings of the config file, as clients tell them apart (C43).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Keymap {
    pub hash: u64,
    pub count: u32,
}

/// The keymap in `base`'s config file with its overlay, or none when there
/// is no file or its `binds` are not valid: the server only announces a
/// keymap a client could read, and a reload is never refused over `binds`
/// (that is ctl's part of the file).
pub(crate) fn keymap(base: &Config) -> Option<Keymap> {
    let path = base.config_file.as_ref()?;
    let text = layered(path, &bounded(path).ok()?).ok()?;
    let binds = rusty_mux_script::parse(&text).ok()?.binds;
    Some(Keymap {
        hash: rusty_mux_script::binds_hash(&binds),
        count: u32::try_from(binds.len()).ok()?,
    })
}

/// When the file is read, which decides what a missing one means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum When {
    /// At start: a missing file sets nothing.
    Start,
    /// On `reload-config`: a missing file is refused, so one deleted or
    /// mid-replace never undoes the last good settings.
    Reload,
}

/// `base` with the `server` section of its config file over it: `base`
/// itself when there is no file or it has no section. Only that section is
/// checked; the rest is ctl's. The error names the file and lists every
/// problem, one per line; the caller keeps what it had.
pub(crate) fn read(base: &Config, when: When) -> Result<Config, String> {
    let Some(path) = &base.config_file else {
        return Ok(base.clone());
    };
    let text = match bounded(path) {
        Ok(text) => text,
        // A missing file at start is an empty one, so an overlay alone still applies.
        Err(err) if err.kind() == io::ErrorKind::NotFound && when == When::Start => "{}".into(),
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    let text = layered(path, &text)?;
    let defaults = rusty_mux_script::parse_server(&text).map_err(|problems| {
        let lines: Vec<String> = problems
            .iter()
            .map(|p| format!("{}: {p}", path.display()))
            .collect();
        lines.join("\n")
    })?;
    // As a request's cwd: a directory that is not there would only fail
    // each block later, after the reload was announced as taken.
    if let Some(cwd) = &defaults.cwd
        && !Path::new(cwd).is_dir()
    {
        return Err(format!(
            "{}: server.cwd: `{cwd}` is not a directory",
            path.display()
        ));
    }
    overlay(base, &defaults).map_err(|e| format!("{}: server.plugins: {e}", path.display()))
}

/// `text` of the config at `path` with its overlay (C59) laid over it; the
/// overlay is read like the file, and a missing one adds nothing.
fn layered(path: &Path, text: &str) -> Result<String, String> {
    let Some(file) = rusty_mux_script::overlay::path(|name| std::env::var_os(name), Some(path))
    else {
        return Ok(text.to_owned());
    };
    let over = match bounded(&file) {
        Ok(over) => over,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(text.to_owned()),
        Err(err) => return Err(format!("{}: {err}", file.display())),
    };
    rusty_mux_script::overlay::merge(text, &over).map_err(|e| format!("{}: {e}", file.display()))
}

/// The text of `path`, refused past [`LIMIT`] or when it is not a regular
/// file. A blocking read: at start before serving, on reload on a thread
/// of its own ([`load_apart`]).
fn bounded(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    open_regular(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(io::Error::other(format!("larger than {LIMIT} bytes")));
    }
    Ok(text)
}

/// `path` opened for reading if it is a regular file. On Linux it is
/// opened non-blocking, which a regular file ignores, so a FIFO put in its
/// place cannot hold the open until a writer comes; the check is on the
/// opened file, so a swap after it changes nothing.
fn open_regular(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rusty_libc::fd::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(file)
}

/// `base` with what `defaults` sets: a command replaces the program and
/// its arguments together, a directory the working directory.
fn overlay(base: &Config, defaults: &Defaults) -> Result<Config, String> {
    let mut config = base.clone();
    if let Some(command) = &defaults.command {
        config.program = command.into();
        config.args = defaults.args.iter().map(Into::into).collect();
    }
    if let Some(cwd) = &defaults.cwd {
        config.cwd = cwd.into();
    }
    if let Some(on) = defaults.grapheme_clustering {
        config.grapheme_clustering = on;
    }
    config.plugins = config.plugins.with_file(&defaults.plugins)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConsoleHost;
    use std::path::PathBuf;

    fn base(file: Option<PathBuf>) -> Config {
        Config {
            program: "/bin/sh".into(),
            args: vec!["-l".into()],
            cwd: "/".into(),
            console_host: ConsoleHost::default(),
            state_dir: None,
            protected: Default::default(),
            git_bases: Default::default(),
            park_after: None,
            controls: Default::default(),
            plugins: Default::default(),
            grapheme_clustering: false,
            config_file: file,
        }
    }

    fn temp(name: &str, text: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "rusty-mux-settings-{name}-{}.json",
            std::process::id()
        ));
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn the_overlay_beside_the_file_wins_and_the_file_is_untouched() {
        let dir = std::env::temp_dir().join(format!("rusty-mux-overlay-{}", std::process::id()));
        // Two real folders, as JSON strings (a Windows path holds backslashes).
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let json = |p: &Path| format!("\"{}\"", p.to_str().unwrap().replace('\\', "\\\\"));
        let file = dir.join("config.json");
        let text = format!(r#"{{"server":{{"command":"zsh","cwd":{}}}}}"#, json(&a));
        let over = format!(r#"{{"server":{{"cwd":{}}}}}"#, json(&b));
        std::fs::write(&file, &text).unwrap();
        // No overlay: the file alone.
        let alone = read(&base(Some(file.clone())), When::Reload).unwrap();
        assert_eq!(alone.cwd, a);
        std::fs::write(dir.join("overlay.json"), &over).unwrap();
        let both = read(&base(Some(file.clone())), When::Reload).unwrap();
        assert_eq!(both.cwd, b);
        assert_eq!(both.program, "zsh");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        // A missing file at start with an overlay beside it: the overlay applies.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(read(&base(Some(file.clone())), When::Start).unwrap().cwd, b);
        assert!(read(&base(Some(file.clone())), When::Reload).is_err());
        std::fs::write(&file, &text).unwrap();
        // A bad overlay is refused and names its file.
        std::fs::write(dir.join("overlay.json"), "{").unwrap();
        let err = read(&base(Some(file)), When::Reload).unwrap_err();
        assert!(err.contains("overlay.json"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_file_or_no_section_keeps_the_base() {
        assert_eq!(read(&base(None), When::Reload), Ok(base(None)));
        let missing = base(Some(
            std::env::temp_dir().join("rusty-mux-settings-none.json"),
        ));
        assert_eq!(read(&missing, When::Start), Ok(missing.clone()));
        let empty = base(Some(temp("empty", "{}")));
        assert_eq!(read(&empty, When::Reload), Ok(empty.clone()));
    }

    #[test]
    fn a_reload_refuses_a_missing_file() {
        let missing = base(Some(
            std::env::temp_dir().join("rusty-mux-settings-none.json"),
        ));
        let err = read(&missing, When::Reload).unwrap_err();
        assert!(err.contains("rusty-mux-settings-none.json"), "{err}");
    }

    #[test]
    fn the_section_sets_grapheme_clustering() {
        let path = temp("clustering", r#"{"server": {"grapheme_clustering": true}}"#);
        let config = read(&base(Some(path.clone())), When::Reload).expect("valid");
        assert!(config.grapheme_clustering);
        assert_eq!(config.program, base(None).program, "nothing else moves");
        let _ = std::fs::remove_file(path);
    }

    /// An absolute directory on any platform, and its JSON string.
    fn absolute() -> (String, String) {
        let dir = std::env::temp_dir().display().to_string();
        let json = format!("\"{}\"", dir.replace('\\', "\\\\"));
        (dir, json)
    }

    #[test]
    fn the_section_replaces_command_and_directory() {
        let (dir, json) = absolute();
        let text =
            format!(r#"{{"server": {{"command": "/bin/bash", "args": ["-i"], "cwd": {json}}}}}"#);
        let read = read_at(&base(Some(temp("set", &text)))).unwrap();
        assert_eq!(read.program, "/bin/bash");
        assert_eq!(read.args, vec![std::ffi::OsString::from("-i")]);
        assert_eq!(read.cwd, dir.as_str());

        // A command alone drops the base's arguments; a directory alone
        // keeps its program.
        let path = temp("cmd", r#"{"server": {"command": "/bin/zsh"}}"#);
        assert!(read_ok(path).args.is_empty());
        let path = temp("cwd", &format!(r#"{{"server": {{"cwd": {json}}}}}"#));
        let cwd = read_ok(path);
        assert_eq!(
            (cwd.program.as_os_str(), cwd.cwd.as_os_str()),
            ("/bin/sh".as_ref(), dir.as_ref())
        );
    }

    fn read_at(config: &Config) -> Result<Config, String> {
        read(config, When::Reload)
    }

    fn read_ok(path: PathBuf) -> Config {
        read_at(&base(Some(path))).unwrap()
    }

    #[test]
    fn a_bad_or_huge_file_is_refused_with_every_problem() {
        let path = temp("bad", r#"{"server": {"command": "", "cwd": "rel"}}"#);
        let err = read_at(&base(Some(path.clone()))).unwrap_err();
        assert_eq!(err.lines().count(), 2, "{err}");
        assert!(err.starts_with(&path.display().to_string()), "{err}");

        let huge = temp("huge", &" ".repeat(LIMIT as usize + 1));
        assert!(
            read_at(&base(Some(huge)))
                .unwrap_err()
                .contains("larger than")
        );

        // A directory that is not there, and a path that is no file.
        let gone = std::env::temp_dir().join(format!("rusty-mux-gone-{}", std::process::id()));
        let json = format!("\"{}\"", gone.display().to_string().replace('\\', "\\\\"));
        let path = temp("gone", &format!(r#"{{"server": {{"cwd": {json}}}}}"#));
        assert!(
            read_at(&base(Some(path)))
                .unwrap_err()
                .contains("not a directory")
        );
        let dir = base(Some(std::env::temp_dir()));
        // Linux opens a directory and finds it is no file; Windows will
        // not open it.
        assert!(read_at(&dir).is_err());

        // Other sections are ctl's: one this build cannot check is no
        // reason to refuse.
        let path = temp("ctl", r#"{"on": [{"event": "from-the-future"}]}"#);
        assert!(read_at(&base(Some(path))).is_ok());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_fifo_is_refused_without_waiting_for_a_writer() {
        let path = std::env::temp_dir().join(format!("rusty-mux-fifo-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.expect("mkfifo").success());
        let err = read_at(&base(Some(path.clone()))).unwrap_err();
        let _ = std::fs::remove_file(&path);
        assert!(err.contains("not a regular file"), "{err}");
    }
}
