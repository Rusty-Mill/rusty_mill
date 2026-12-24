//! Fetches remind-me's ADR export for [`rusty_vmd::sync_adr`] by running the
//! `rusty-remind-me` CLI. Same machine only: it reads the CLI's database.

use rusty_json::Value;
use rusty_vmd::Error;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long [`cli_fetch`] lets the CLI run.
pub const EXPORT_TIMEOUT: Duration = Duration::from_secs(60);

/// A fetch for [`rusty_vmd::sync_adr`]: runs `bin export --template adr
/// --project P --out <fresh dir under scratch>`, reads the `.md` files it wrote
/// and returns them as the export's JSON list of `{name, text}`. The fresh
/// directory is removed afterwards, so leftovers never reach a report.
///
/// # Errors
/// `Error::Io` when the CLI cannot start or its files cannot be read;
/// `Error::Source` when it exits non-zero (with the start of its stderr), runs
/// longer than [`EXPORT_TIMEOUT`] (it is killed), or a file is not UTF-8 text.
pub fn cli_fetch(
    bin: impl Into<PathBuf>,
    scratch: impl Into<PathBuf>,
) -> impl FnOnce(&str) -> Result<String, Error> {
    cli_fetch_within(bin, scratch, EXPORT_TIMEOUT)
}

/// [`cli_fetch`] with its own time limit, so a hung CLI cannot hold up a caller
/// that has to stop (a mount shutting down).
pub fn cli_fetch_within(
    bin: impl Into<PathBuf>,
    scratch: impl Into<PathBuf>,
    timeout: Duration,
) -> impl FnOnce(&str) -> Result<String, Error> {
    let (bin, scratch) = (bin.into(), scratch.into());
    move |project| {
        let out = fresh_dir(&scratch)?;
        let result = export(&bin, project, &out, timeout).and_then(|()| read_files(&out));
        let _ = fs::remove_dir_all(&out);
        result
    }
}

fn io(what: &str, e: std::io::Error) -> Error {
    Error::Io(format!("{what}: {e}"))
}

/// A new empty directory; `create_dir` fails if the name is taken.
fn fresh_dir(scratch: &Path) -> Result<PathBuf, Error> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = scratch.join(format!("adr-{}-{nanos}", std::process::id()));
    fs::create_dir(&dir).map_err(|e| io("scratch dir", e))?;
    Ok(dir)
}

fn export(bin: &Path, project: &str, out: &Path, timeout: Duration) -> Result<(), Error> {
    let mut child = Command::new(bin)
        .args(["export", "--template", "adr", "--project", project, "--out"])
        .arg(out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| io("rusty-remind-me", e))?;
    // Drained on its own thread so a chatty CLI cannot fill the pipe and stall.
    let mut pipe = child.stderr.take();
    let stderr = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(p) = pipe.as_mut() {
            let _ = p.take(64 * 1024).read_to_string(&mut text);
        }
        text
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait().map_err(|e| io("rusty-remind-me", e))? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Source(format!(
                    "rusty-remind-me export timed out after {timeout:?}"
                )));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    if status.success() {
        return Ok(());
    }
    let text = stderr.join().unwrap_or_default();
    let head: String = text.trim().chars().take(200).collect();
    Err(Error::Source(format!(
        "rusty-remind-me export failed ({status}): {head}"
    )))
}

/// Regular `.md` files of `dir`, sorted by name, as the export's JSON list.
fn read_files(dir: &Path) -> Result<String, Error> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| io("read export", e))? {
        let entry = entry.map_err(|e| io("read export", e))?;
        let regular = entry
            .file_type()
            .map_err(|e| io("read export", e))?
            .is_file();
        let name = entry.file_name().to_string_lossy().into_owned();
        if regular && name.ends_with(".md") {
            names.push(name);
        }
    }
    names.sort();
    let mut list = Value::array();
    for name in names {
        let text = fs::read_to_string(dir.join(&name))
            .map_err(|e| Error::Source(format!("{name}: not readable text: {e}")))?;
        let mut file = Value::object();
        file.insert("name", name.as_str());
        file.insert("text", text.as_str());
        list.push(file);
    }
    Ok(list.to_json_string())
}
