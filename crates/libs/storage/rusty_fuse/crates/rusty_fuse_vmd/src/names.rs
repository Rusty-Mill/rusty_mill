//! Names: editors' scratch files, conflict copies and recovery files.

use rusty_time::DateTime;
use rusty_vmd::Ts;

/// The longest stem kept in a name this crate builds, so the suffix fits.
const STEM_MAX: usize = 160;

/// Whether a new file of this name is an editor's scratch file, which lives in
/// memory and is never stored. The list is not yet checked against editor
/// traces (writable-mount.md).
pub(crate) fn is_scratch(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let swap = [".swp", ".swo", ".swx"].iter().any(|s| name.ends_with(s));
    name.starts_with("~$")
        || name.starts_with(".~")
        || name.ends_with(".tmp")
        || name.ends_with('~')
        || (name.starts_with('.') && swap)
        // Vim's write test.
        || name == "4913"
}

/// `2026-12-14 16-40-45 UTC`: a time Windows allows in a file name.
pub(crate) fn stamp(ms: Ts) -> String {
    let secs = i64::try_from(ms / 1000).unwrap_or(0);
    let Ok(time) = DateTime::from_unix_secs(secs) else {
        return "unknown time".to_owned();
    };
    let (date, clock) = (time.date(), time.time());
    format!(
        "{:04}-{:02}-{:02} {:02}-{:02}-{:02} UTC",
        date.year(),
        date.month(),
        date.day(),
        clock.hour(),
        clock.minute(),
        clock.second()
    )
}

/// `name` split before its extension; a leading dot is not one.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    }
}

/// The longest prefix of `text` within `max` bytes.
fn clip(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `name` with `label` in brackets before its extension; `attempt` above zero
/// adds a number.
fn labelled(name: &str, label: &str, attempt: u32) -> String {
    let (stem, extension) = split_extension(name);
    let number = match attempt {
        0 => String::new(),
        n => format!(" {}", n + 1),
    };
    let (stem, extension) = (clip(stem, STEM_MAX), clip(extension, 32));
    format!("{stem} ({label}{number}){extension}")
}

/// The path of the conflict copy of `path`, beside it (D1109).
pub(crate) fn conflict_copy(path: &str, at: Ts, attempt: u32) -> String {
    let (parent, name) = match path.rsplit_once('/') {
        Some((parent, name)) => (Some(parent), name),
        None => (None, path),
    };
    let copy = labelled(name, &format!("conflict, {}", stamp(at)), attempt);
    match parent {
        Some(parent) => format!("{parent}/{copy}"),
        None => copy,
    }
}

/// Whether Windows would read `name` as a device.
fn is_device(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or(name);
    let base = base.trim_end().to_ascii_uppercase();
    let port = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"));
    matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || port.is_some_and(|n| n.chars().count() == 1 && n.chars().all(char::is_numeric))
}

/// A flat host file name for the document at `path`, safe on Windows.
pub(crate) fn recovery_file(path: &str, at: Ts, attempt: u32) -> String {
    let flat: String = path
        .replace('/', "__")
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let name = labelled(&flat, &stamp(at), attempt);
    if is_device(&name) {
        format!("_{name}")
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_names_are_the_editors_ones() {
        for yes in [
            "~$report.docx",
            "d/~WRL0001.tmp",
            "a.TMP",
            "notes.md~",
            ".notes.md.swp",
            ".~lock.a#",
            "d/4913",
        ] {
            assert!(is_scratch(yes), "{yes}");
        }
        for no in ["~notes.md", "a.swp", "tmp", "a.tmp.md", "49130", "a.bak"] {
            assert!(!is_scratch(no), "{no}");
        }
    }

    #[test]
    fn a_conflict_copy_sits_beside_the_original() {
        let at = 1_797_266_445_000;
        let time = stamp(at);
        assert_eq!(
            conflict_copy("d/a.b.md", at, 0),
            format!("d/a.b (conflict, {time}).md")
        );
        assert_eq!(
            conflict_copy(".profile", at, 1),
            format!(".profile (conflict, {time} 2)")
        );
        assert!(!time.contains(':'));
        let long = format!("{}é.md", "n".repeat(250));
        let copy = conflict_copy(&long, at, 0);
        assert!(copy.len() <= 255 && copy.ends_with(".md"));
    }

    #[test]
    fn a_recovery_file_name_is_flat_and_not_a_device() {
        let name = recovery_file("d/a?b.png", 0, 0);
        assert!(
            name.starts_with("d__a_b (1970-01-01 00-00-00 UTC)"),
            "{name}"
        );
        assert!(name.ends_with(".png"));
        assert!(recovery_file("NUL.tar.gz", 0, 0).starts_with('_'));
        assert!(!recovery_file("null.gz", 0, 0).starts_with('_'));
    }
}
