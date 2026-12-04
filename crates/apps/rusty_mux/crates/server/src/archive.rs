//! The archive of dismissed blocks (C84, card #1570, rusty_term D339): a
//! held block's transcript and outcome are kept as text files under the
//! server's state directory, owner-only like the rest of it and never
//! loaded at a start. A record is `name: value` header lines, a blank line,
//! then the transcript. A record whose text looks like it holds a secret
//! says `sensitive: yes`; nothing is redacted (D339). A record's good/bad
//! rating (rusty_term D451) lives beside it in `<id>.label`, so the record
//! itself is never rewritten.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;

/// The longest `card`, `label` or `why`.
pub(crate) const MAX_TEXT: usize = 256;

/// The largest transcript archived; a longer one is refused, never cut.
/// `archive-show` answers a record in one `Text` reply, which the server
/// caps at 4 MiB, so a record must fit there with its header (under 2 KiB).
pub(crate) const MAX_TRANSCRIPT: usize = 3 << 20;

/// The folder of the archive inside the state directory.
pub(crate) const DIR: &str = "archive";

/// What a record says besides its transcript.
pub(crate) struct Record<'a> {
    pub(crate) id: &'a str,
    /// Unix seconds when it was archived.
    pub(crate) when: u64,
    /// How the program ended: `code:N`, `signal:N` or `unknown`.
    pub(crate) exit: &'a str,
    pub(crate) card: &'a str,
    pub(crate) label: &'a str,
    pub(crate) why: &'a str,
    /// Who archived it: a principal id.
    pub(crate) by: &'a str,
    pub(crate) block: &'a str,
    pub(crate) program: &'a str,
    pub(crate) sensitive: bool,
}

/// `text` as a header value, or why not: at most [`MAX_TEXT`] bytes and no
/// control character, which would end a header line early.
pub(crate) fn check_text(name: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_TEXT {
        return Err(format!("{name} is over {MAX_TEXT} bytes"));
    }
    if text.chars().any(char::is_control) {
        return Err(format!("{name} holds a control character"));
    }
    Ok(())
}

/// Writes `record` and `transcript` as `<id>.txt` in the archive folder of
/// `state`, made owner-only if missing, through a temporary file renamed
/// into place so a reader never sees half a record. Never replaces one.
pub(crate) fn write(state: &Path, record: &Record<'_>, transcript: &str) -> io::Result<()> {
    let dir = state.join(DIR);
    make_dir(&dir)?;
    let path = dir.join(format!("{}.txt", record.id));
    if path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the archive has this record already",
        ));
    }
    let tmp = dir.join(format!("{}.tmp", record.id));
    let mut file = create_private(&tmp)?;
    let header = format!(
        "id: {}\nwhen: {}\nexit: {}\nsensitive: {}\ncard: {}\nlabel: {}\nwhy: {}\nby: {}\nblock: {}\nprogram: {}\n\n",
        record.id,
        record.when,
        record.exit,
        if record.sensitive { "yes" } else { "no" },
        record.card,
        record.label,
        record.why,
        record.by,
        record.block,
        record.program,
    );
    // A failed write leaves no transcript behind: it may hold secrets.
    let done = file
        .write_all(header.as_bytes())
        .and_then(|()| file.write_all(transcript.as_bytes()))
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&tmp, &path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

#[cfg(unix)]
fn make_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    use std::os::unix::fs::PermissionsExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    // A folder made earlier, or by something else, is made owner-only too.
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn make_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

/// The header of one record file: its lines, read up to the blank one.
fn header(path: &Path) -> io::Result<Vec<(String, String)>> {
    let mut lines = BufReader::new(fs::File::open(path)?).lines();
    let mut out = Vec::new();
    while let Some(line) = lines.next().transpose()? {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(": ") {
            out.push((name.to_owned(), value.to_owned()));
        }
    }
    Ok(out)
}

/// The ratings a record may have; `none` is the absence of one.
pub(crate) const RATINGS: [&str; 3] = ["good", "bad", "none"];

/// The archived records, newest first, one per line as
/// `ID<TAB>WHEN<TAB>EXIT<TAB>SENSITIVE<TAB>CARD<TAB>LABEL`, and
/// `<TAB>RATING` when `rated` (the asker knows ratings, D454), only those
/// of `card` when given. A file that is not a record is skipped.
pub(crate) fn list(
    state: &Path,
    card: Option<&str>,
    before: Option<&str>,
    rated: bool,
) -> io::Result<String> {
    list_page(state, card, before, LIST_MAX, rated)
}

/// At most this many rows in one listing.
pub(crate) const LIST_MAX: usize = 1000;

fn list_page(
    state: &Path,
    card: Option<&str>,
    before: Option<&str>,
    max: usize,
    rated: bool,
) -> io::Result<String> {
    let dir = state.join(DIR);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e),
    };
    let mut rows: Vec<(String, String)> = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "txt") {
            continue;
        }
        let Ok(head) = header(&path) else { continue };
        let get = |name: &str| {
            head.iter()
                .find(|(n, _)| n == name)
                .map_or("", |(_, v)| v.as_str())
        };
        if card.is_some_and(|c| c != get("card")) || get("id").is_empty() {
            continue;
        }
        if before.is_some_and(|b| get("id") >= b) {
            continue;
        }
        let mut row = format!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            get("id"),
            get("when"),
            get("exit"),
            get("sensitive"),
            get("card"),
            get("label"),
        );
        if rated {
            row.push('\t');
            row.push_str(rating(&dir, get("id")));
        }
        rows.push((get("id").to_owned(), row));
    }
    // An id starts with its time, so the order of ids is the order of time.
    rows.sort_by(|a, b| b.cmp(a));
    let left = rows.len().saturating_sub(max);
    let last = rows.get(max.wrapping_sub(1)).map(|(id, _)| id.clone());
    rows.truncate(max);
    let mut lines: Vec<String> = rows.into_iter().map(|(_, row)| row).collect();
    if let (true, Some(last)) = (left > 0, last) {
        lines.push(format!("+\t{left}\t{last}"));
    }
    Ok(lines.join("\n"))
}

/// Record `id`, whole, or why not. An id is lowercase hex, digits and
/// hyphens, so it can never name another path.
/// When `rated`, its rating shows as a `rating:` header line, which the
/// file never holds (D454).
pub(crate) fn show(state: &Path, id: &str, rated: bool) -> io::Result<String> {
    check_id(id)?;
    let dir = state.join(DIR);
    let record = fs::read_to_string(dir.join(format!("{id}.txt")))?;
    if !rated {
        return Ok(record);
    }
    let line = format!("rating: {}\n", rating(&dir, id));
    Ok(match record.find("\n\n") {
        Some(at) => format!("{}{line}{}", &record[..=at], &record[at + 1..]),
        None => record,
    })
}

/// `id` if it is a record id: lowercase hex, digits and hyphens, so it can
/// never name another path.
fn check_id(id: &str) -> io::Result<()> {
    let plain = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, 'a'..='f' | '-'));
    match plain {
        true => Ok(()),
        false => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "that is not a record id",
        )),
    }
}

/// Record `id`'s rating in the archive folder `dir`: `good`, `bad`, or
/// `none` when it has none or its file says anything else.
fn rating(dir: &Path, id: &str) -> &'static str {
    let said = fs::read_to_string(dir.join(format!("{id}.label"))).unwrap_or_default();
    match said.trim() {
        "good" => "good",
        "bad" => "bad",
        _ => "none",
    }
}

/// Rates record `id` `good` or `bad`, or clears its rating with `none`
/// (rusty_term D451): `<id>.label` beside the record, owner-only, replaced
/// through a temporary file; the record is never touched.
pub(crate) fn rate(state: &Path, id: &str, rating: &str) -> io::Result<()> {
    check_id(id)?;
    if !RATINGS.contains(&rating) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a rating is good, bad or none",
        ));
    }
    let dir = state.join(DIR);
    if !dir.join(format!("{id}.txt")).is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such record"));
    }
    let path = dir.join(format!("{id}.label"));
    if rating == "none" {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let tmp = dir.join(format!("{id}.label.tmp"));
    // A temporary file a crash left is ours to replace.
    let _ = fs::remove_file(&tmp);
    let done = create_private(&tmp)
        .and_then(|mut f| {
            f.write_all(format!("{rating}\n").as_bytes())
                .and_then(|()| f.sync_all())
        })
        .and_then(|()| fs::rename(&tmp, &path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// A record split into its header lines and its transcript, or `None`
/// for text that is not a record (no blank line ends a header).
pub(crate) fn split(record: &str) -> Option<(&str, &str)> {
    record.split_once("\n\n")
}

/// Whether a record's `header` says `sensitive: yes`.
pub(crate) fn is_sensitive(header: &str) -> bool {
    header.lines().any(|l| l == "sensitive: yes")
}

/// `transcript` as bytes for a terminal: each line ended `\r\n`, and any
/// control character but a tab made a space, so a record never drives
/// the terminal (no escape sequence, clipboard or title from it).
pub(crate) fn screen_bytes(transcript: &str) -> Vec<u8> {
    let mut out = String::with_capacity(transcript.len() + transcript.len() / 32);
    for (i, line) in transcript.split('\n').enumerate() {
        if i > 0 {
            out.push_str("\r\n");
        }
        out.extend(
            line.chars()
                .map(|c| if c.is_control() && c != '\t' { ' ' } else { c }),
        );
    }
    out.into_bytes()
}

/// Whether `text` looks like it holds a secret: a private key, a token of a
/// known shape, or a `password`, `token` or similar name given a value. It
/// errs toward yes: a false hit only marks a record (D339).
pub(crate) fn sensitive(text: &str) -> bool {
    if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----") {
        return true;
    }
    let token = |c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '/'));
    text.split(token).any(token_is_secret) || text.lines().any(assigns_a_secret)
}

fn token_is_secret(t: &str) -> bool {
    let upper = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    let prefixed = |p: &str, min: usize| t.starts_with(p) && t.len() >= min;
    (t.len() == 20 && (t.starts_with("AKIA") || t.starts_with("ASIA")) && upper(t))
        || ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"]
            .iter()
            .any(|p| prefixed(p, 36))
        || prefixed("github_pat_", 40)
        || prefixed("sk-", 24)
        || (t.len() >= 20
            && t.starts_with("xox")
            && t[3..].starts_with(['b', 'a', 'p', 'r', 's'])
            && t[4..].starts_with('-'))
        || (t.len() >= 40 && t.starts_with("eyJ") && t.matches('.').count() == 2)
}

/// A line that gives a secret-sounding name a value of 8 or more
/// characters: `password=hunter2222`, `"api_key": "..."`, `Authorization:
/// Bearer ...`.
fn assigns_a_secret(line: &str) -> bool {
    const NAMES: [&str; 7] = [
        "password",
        "passwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "authorization",
    ];
    let lower = line.to_ascii_lowercase();
    NAMES.iter().any(|name| {
        lower.match_indices(name).any(|(at, _)| {
            let after = lower[at + name.len()..].trim_start_matches(['"', '\'', ' ']);
            let Some(value) = after.strip_prefix([':', '=']) else {
                return false;
            };
            let value = value.trim_start_matches(['"', '\'', ' ']);
            // `Authorization: Bearer <token>`: the token is the value.
            let value = value
                .strip_prefix("bearer ")
                .or_else(|| value.strip_prefix("basic "))
                .unwrap_or(value)
                .trim_start();
            value.chars().take_while(|c| !c.is_whitespace()).count() >= 8
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record<'a>(id: &'a str, when: u64, card: &'a str) -> Record<'a> {
        Record {
            id,
            when,
            exit: "code:0",
            card,
            label: "good",
            why: "done",
            by: "uid:1000",
            block: "b",
            program: "sh",
            sensitive: false,
        }
    }

    fn state() -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("rusty-mux-archive-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_long_listing_is_paged_and_each_page_says_where_the_next_starts() {
        let dir = state();
        for n in 1..=5u64 {
            write(&dir, &record(&format!("{n:03}-x"), n, "c"), "t").unwrap();
        }
        let ids = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|l| !l.starts_with('+'))
                .map(|l| l.split('\t').next().unwrap().to_owned())
                .collect()
        };
        let first = list_page(&dir, None, None, 2, false).unwrap();
        assert_eq!(ids(&first), ["005-x", "004-x"]);
        assert_eq!(first.lines().last(), Some("+\t3\t004-x"));
        let second = list_page(&dir, None, Some("004-x"), 2, false).unwrap();
        assert_eq!(ids(&second), ["003-x", "002-x"]);
        assert_eq!(second.lines().last(), Some("+\t1\t002-x"));
        let last = list_page(&dir, None, Some("002-x"), 2, false).unwrap();
        assert_eq!(last.lines().count(), 1, "{last}");
        assert!(!last.contains('+'));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn records_are_listed_newest_first_by_card_and_shown_whole() {
        let dir = state();
        write(&dir, &record("00a-1", 10, "c1"), "first\nrun\n").unwrap();
        write(&dir, &record("00b-2", 20, "c2"), "second\n").unwrap();
        let all = list(&dir, None, None, false).unwrap();
        let ids: Vec<&str> = all.lines().map(|l| l.split('\t').next().unwrap()).collect();
        assert_eq!(ids, ["00b-2", "00a-1"]);
        assert_eq!(
            list(&dir, Some("c1"), None, false).unwrap().lines().count(),
            1
        );
        let shown = show(&dir, "00a-1", false).unwrap();
        assert!(shown.starts_with("id: 00a-1\n") && shown.ends_with("\n\nfirst\nrun\n"));
        // Never replaced, and never named by a path.
        assert!(write(&dir, &record("00a-1", 11, "c1"), "x").is_err());
        assert!(show(&dir, "../sessions", false).is_err());
        assert!(show(&dir, "zz", false).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_archive_lists_nothing() {
        let dir = state();
        assert_eq!(list(&dir, None, None, false).unwrap(), "");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn header_text_is_bounded_and_one_line() {
        assert!(check_text("card", "abc").is_ok());
        assert!(check_text("card", &"x".repeat(MAX_TEXT + 1)).is_err());
        assert!(check_text("why", "a\nb").is_err());
    }

    #[test]
    fn secret_looking_text_is_marked() {
        for text in [
            "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----",
            "key AKIAABCDEFGHIJKLMNOP here",
            "GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "export password=hunter2hunter2",
            "\"api_key\": \"abcd1234efgh\"",
            "Authorization: Bearer abcdefghijkl",
            "sk-abcdefghijklmnopqrstuvwxyz",
        ] {
            assert!(sensitive(text), "{text}");
        }
    }

    #[test]
    fn a_record_splits_and_says_whether_it_is_sensitive() {
        let (head, body) = split("id: 1\nsensitive: yes\n\nout\n\nmore").expect("record");
        assert!(is_sensitive(head));
        assert_eq!(body, "out\n\nmore");
        assert!(!is_sensitive("id: 1\nsensitive: no"));
        assert!(split("no blank line").is_none());
    }

    #[test]
    fn a_transcript_cannot_drive_the_terminal() {
        assert_eq!(
            screen_bytes("a\nb\tc\x1b]52;c;eA==\x07"),
            b"a\r\nb\tc ]52;c;eA== "
        );
    }

    #[test]
    fn ordinary_output_is_not_marked() {
        for text in [
            "cargo build\n   Compiling foo v0.1.0\n    Finished dev",
            "the password is asked for below",
            "token: short",
            "ls -la /home/user",
        ] {
            assert!(!sensitive(text), "{text}");
        }
    }
}
