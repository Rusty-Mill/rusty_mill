//! `migrate FROM [PATH]`: another tool's config as rusty_mux's (C60).
//!
//! A dry run by default: it prints the config it would write on stdout and
//! what it could not map on stderr, and writes nothing. With `--write` the
//! binds are added to the config file, after the file is copied to
//! `NAME.bak`; a key sequence the file already binds is kept as it is. Each source is a pure
//! text-to-[`Mapped`] function in its own module; this one reads the file
//! and checks the result with [`rusty_mux_script::parse`].

use std::io::Write;
use std::path::{Path, PathBuf};

use rusty_json::Value;

mod tmux;
mod zellij;

/// The sources there is a mapper for.
pub(crate) const SOURCES: &[&str] = &["tmux", "zellij"];

/// What a mapper made of one file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Mapped {
    /// Key sequence and the action it runs, in file order.
    pub binds: Vec<(String, &'static str)>,
    /// One line per thing left out, with its line number.
    pub unmapped: Vec<String>,
}

impl Mapped {
    fn skip(&mut self, line: usize, words: &[String], why: &str) {
        self.unmapped
            .push(format!("line {line}: {} ({why})", words.join(" ")));
    }

    /// Adds a bind; a key sequence bound already keeps its first action.
    fn bind(&mut self, line: usize, keys: String, action: &'static str) {
        match self.binds.iter().any(|(k, _)| *k == keys) {
            true => self.unmapped.push(format!(
                "line {line}: `{keys}` is bound twice, later one dropped"
            )),
            false => self.binds.push((keys, action)),
        }
    }

    /// The `config.json` text for these binds.
    fn config(&self) -> String {
        let mut binds = Value::array();
        for (keys, action) in &self.binds {
            let mut bind = Value::object();
            bind.insert("keys", keys.as_str());
            bind.insert("action", *action);
            binds.push(bind);
        }
        let mut config = Value::object();
        config.insert("binds", binds);
        config.to_json_string_pretty()
    }
}

/// `migrate FROM [PATH]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migrate {
    pub from: String,
    pub path: Option<PathBuf>,
    /// Add the binds to the config file instead of printing them.
    pub write: bool,
}

/// Where `from`'s config usually is, under `home`.
fn default_path(from: &str, home: &Path) -> Option<PathBuf> {
    match from {
        "tmux" => [".tmux.conf", ".config/tmux/tmux.conf"]
            .into_iter()
            .map(|p| home.join(p))
            .find(|p| p.is_file())
            .or_else(|| Some(home.join(".tmux.conf"))),
        "zellij" => Some(home.join(".config/zellij/config.kdl")),
        _ => None,
    }
}

fn map(from: &str, text: &str) -> Option<Mapped> {
    match from {
        "tmux" => Some(tmux::map(text)),
        "zellij" => Some(zellij::map(text)),
        _ => None,
    }
}

/// Runs the dry run: config on `out`, the unmapped list on `err`.
pub(crate) fn run(
    command: &Migrate,
    home: Option<&Path>,
    config_file: Option<&Path>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), String> {
    let from = command.from.as_str();
    let path = match (&command.path, home) {
        (Some(path), _) => path.clone(),
        (None, Some(home)) => default_path(from, home)
            .ok_or_else(|| format!("no mapper for `{from}`: {}", SOURCES.join(", ")))?,
        (None, None) => return Err("no home folder: give the config's PATH".into()),
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mapped = map(from, &text)
        .ok_or_else(|| format!("no mapper for `{from}`: {}", SOURCES.join(", ")))?;
    let io = |e: std::io::Error| e.to_string();
    let mut mapped = mapped;
    let config = match (command.write, config_file) {
        (false, _) => mapped.config(),
        (true, None) => return Err("no config file: set RUSTY_MUX_CONFIG".into()),
        (true, Some(file)) => merged(&mut mapped, file)?,
    };
    rusty_mux_script::parse(&config).map_err(|problems| {
        let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
        format!("the mapped config is not valid: {}", lines.join("; "))
    })?;
    for line in &mapped.unmapped {
        writeln!(err, "not mapped, {line}").map_err(io)?;
    }
    let counts = format!(
        "{} bindings, {} not mapped",
        mapped.binds.len(),
        mapped.unmapped.len()
    );
    match (command.write, config_file) {
        (true, Some(file)) => {
            backup(file)?;
            std::fs::write(file, &config).map_err(|e| format!("{}: {e}", file.display()))?;
            writeln!(err, "{counts}; wrote {}", file.display()).map_err(io)
        }
        _ => {
            writeln!(out, "{config}").map_err(io)?;
            writeln!(err, "{counts}; nothing written").map_err(io)
        }
    }
}

/// `file`'s config with `mapped`'s binds added; a sequence it already
/// binds moves to `mapped.unmapped`. A missing file counts as empty.
fn merged(mapped: &mut Mapped, file: &Path) -> Result<String, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}".into(),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let mut config = Value::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    if !config.is_object() {
        return Err(format!("{}: not a JSON object", file.display()));
    }
    let mut binds = config
        .get("binds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // Root-table sequences taken so far, by their canonical keys: the config's
    // own, then each one kept. `Ctrl+B>x` and `ctrl+b>x` are one sequence, and
    // one that begins another overlaps it; the parser refuses both.
    let mut taken: Vec<String> = binds
        .iter()
        .filter(|b| {
            b.get("table")
                .and_then(Value::as_str)
                .is_none_or(|t| t == "root")
        })
        .filter_map(|b| b.get("keys").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let (mut kept, mut skipped) = (Vec::new(), Vec::new());
    for (keys, action) in std::mem::take(&mut mapped.binds) {
        match taken.iter().find(|t| clash(t, &keys)) {
            Some(other) => skipped.push(format!(
                "`{keys}` clashes with `{other}`, already in the config, kept as it is"
            )),
            None => {
                taken.push(keys.clone());
                kept.push((keys, action));
            }
        }
    }
    mapped.binds = kept;
    mapped.unmapped.extend(skipped);
    for (keys, action) in &mapped.binds {
        let mut bind = Value::object();
        bind.insert("keys", keys.as_str());
        bind.insert("action", *action);
        binds.push(bind);
    }
    config.insert("binds", Value::Array(binds));
    Ok(config.to_json_string_pretty())
}

/// Whether two key sequences are the same or one begins the other, by the
/// parser's canonical keys; a sequence it cannot canonicalise is compared as written.
fn clash(a: &str, b: &str) -> bool {
    let canon = |keys: &str| {
        rusty_mux_script::canonical_sequence(keys).unwrap_or_else(|| vec![keys.to_owned()])
    };
    let (a, b) = (canon(a), canon(b));
    a.starts_with(&b) || b.starts_with(&a)
}

/// Copies `file` to `file.bak`, or `file.bak.N` when that is taken. A
/// missing file has nothing to keep.
fn backup(file: &Path) -> Result<(), String> {
    if !file.exists() {
        return Ok(());
    }
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let taken = |n: u32| match n {
        0 => file.with_file_name(format!("{name}.bak")),
        n => file.with_file_name(format!("{name}.bak.{n}")),
    };
    let to = (0..)
        .map(taken)
        .find(|p| !p.exists())
        .unwrap_or_else(|| taken(0));
    std::fs::copy(file, &to)
        .map(drop)
        .map_err(|e| format!("{}: {e}", to.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dry_run(from: &str, text: &str) -> (Result<(), String>, String, String) {
        let dir =
            std::env::temp_dir().join(format!("rusty-mux-migrate-{}-{from}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join(".tmux.conf"), text).expect("write");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let command = Migrate {
            from: from.into(),
            path: None,
            write: false,
        };
        let result = run(&command, Some(&dir), None, &mut out, &mut err);
        let _gone = std::fs::remove_dir_all(dir);
        (
            result,
            String::from_utf8(out).expect("utf8"),
            String::from_utf8(err).expect("utf8"),
        )
    }

    #[test]
    fn a_dry_run_prints_a_config_that_parses_and_the_rest() {
        let (result, out, err) = dry_run(
            "tmux",
            "set -g prefix C-a\nbind | split-window -h\nset -g mouse on\n",
        );
        assert_eq!(result, Ok(()));
        let config = rusty_mux_script::parse(&out).expect("valid");
        assert_eq!(config.binds[0].keys, "ctrl+a>|");
        assert_eq!(config.binds[0].action, "client:split-right");
        assert!(err.contains("not mapped, line 3: set -g mouse on"), "{err}");
        assert!(
            err.ends_with("1 bindings, 1 not mapped; nothing written\n"),
            "{err}"
        );
    }

    #[test]
    fn an_unknown_source_or_a_missing_file_is_an_error() {
        assert!(dry_run("screen", "").0.is_err());
        let mut sink = Vec::new();
        let missing = Migrate {
            from: "tmux".into(),
            path: Some("/nonexistent/x".into()),
            write: false,
        };
        assert!(run(&missing, None, None, &mut sink, &mut Vec::new()).is_err());
    }

    #[test]
    fn write_adds_binds_keeps_existing_ones_and_backs_the_file_up() {
        let dir =
            std::env::temp_dir().join(format!("rusty-mux-migrate-write-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (conf, tmux) = (dir.join("config.json"), dir.join("tmux.conf"));
        // `/a` has no drive, so it is not absolute on Windows.
        let cwd = if cfg!(windows) { "C:/a" } else { "/a" };
        let before = format!(
            r#"{{"binds":[{{"keys":"ctrl+b>x","action":"client:detach"}}],"server":{{"cwd":"{cwd}"}}}}"#
        );
        std::fs::write(&conf, &before).expect("config");
        std::fs::write(&tmux, "bind x kill-pane\nbind z resize-pane -Z\n").expect("tmux");
        let command = Migrate {
            from: "tmux".into(),
            path: Some(tmux),
            write: true,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        run(&command, None, Some(&conf), &mut out, &mut err).expect("written");
        assert!(out.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json.bak")).expect("backup"),
            before
        );
        let config =
            rusty_mux_script::parse(&std::fs::read_to_string(&conf).expect("read")).expect("valid");
        let keys: Vec<(&str, &str)> = config
            .binds
            .iter()
            .map(|b| (b.keys.as_str(), b.action.as_str()))
            .collect();
        assert_eq!(
            keys,
            [("ctrl+b>x", "client:detach"), ("ctrl+b>z", "client:zoom")]
        );
        assert_eq!(config.server.cwd.as_deref(), Some(cwd));
        assert!(
            String::from_utf8(err)
                .expect("utf8")
                .contains("already in the config")
        );
        // A second write backs up again without replacing the first backup.
        run(
            &command,
            None,
            Some(&conf),
            &mut Vec::new(),
            &mut Vec::new(),
        )
        .expect("again");
        assert!(dir.join("config.json.bak.1").exists());
        let _gone = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_existing_bind_in_another_spelling_or_overlapping_is_kept_and_the_rest_imported() {
        let mut mapped =
            tmux::map("bind x kill-pane\nbind c split-window\nbind z resize-pane -Z\n");
        let dir =
            std::env::temp_dir().join(format!("rusty-mux-migrate-canon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let conf = dir.join("config.json");
        std::fs::write(
            &conf,
            r#"{"binds":[{"keys":"Ctrl+B>x","action":"client:detach"},{"keys":"ctrl+b>c>d","action":"client:detach"}]}"#,
        )
        .expect("config");
        let text = merged(&mut mapped, &conf).expect("merged");
        let config = rusty_mux_script::parse(&text).expect("valid");
        let keys: Vec<&str> = config.binds.iter().map(|b| b.keys.as_str()).collect();
        assert_eq!(keys, ["Ctrl+B>x", "ctrl+b>c>d", "ctrl+b>z"]);
        assert_eq!(mapped.unmapped.len(), 2, "{:?}", mapped.unmapped);
        let _gone = std::fs::remove_dir_all(dir);
    }
}
