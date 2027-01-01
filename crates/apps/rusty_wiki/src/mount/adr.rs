//! A project's ADRs under `reports/adr/<project>/` while the mount is up.
//!
//! `program` is run as `<program> export --template adr --project <p> --out
//! <dir>`: `rusty-remind-me` itself, or a script that fetches from the machine
//! holding the store. The last good copy of each project is kept in its own
//! file beside the store, and shows when a fetch fails or is incomplete.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rusty_fuse_vmd::{spawn_adr_sync, VmdAccess};
use rusty_json::Value;
use rusty_sha2::{Hash, Sha256};
use rusty_vmd::{Error, Subscription, Ts};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

use super::fnv1a;
use crate::cli::Adr;

/// The export's index file.
const INDEX: &str = "README.md";

/// Where `adr`'s snapshots are kept: one file per store and project, so a mount
/// shows only the project it asked for. Nowhere without `--adr`.
pub fn reports(db: &Path, adr: Option<&Adr<'_>>) -> Result<SqliteReports, String> {
    let Some(adr) = adr else {
        return SqliteReports::open_in_memory().map_err(|e| e.to_string());
    };
    let path = beside(db, adr.project);
    SqliteReports::open(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The hash keeps `Demo` and `demo` apart where file names ignore case.
fn beside(db: &Path, project: &str) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    let hash = fnv1a(project.as_bytes());
    name.push(format!(".adr-{project}-{hash:016x}.db"));
    PathBuf::from(name)
}

/// Syncs now and then on the asked interval, until the result is dropped.
/// Nothing to do without `--adr`.
pub fn start<F>(
    fs: &Arc<F>,
    adr: Option<&Adr<'_>>,
    now: fn() -> Ts,
) -> Result<Option<Subscription<()>>, String>
where
    F: VmdAccess<SqliteStore, SqliteReports> + Send + Sync + 'static,
{
    let Some(adr) = adr else {
        return Ok(None);
    };
    let program = adr.program.to_path_buf();
    let fetch = move |project: &str| {
        let export = rusty_vmd_remind_me::cli_fetch(&program, std::env::temp_dir())(project)?;
        whole(export)
    };
    let every = Duration::from_secs(adr.every_secs);
    spawn_adr_sync(fs.clone(), adr.project.to_owned(), every, fetch, now)
        .map(Some)
        .map_err(|e| format!("adr sync: {e}"))
}

/// Refuses an export that may be partial. The sync removes what an export no
/// longer lists, so only a whole one may replace the last copy: every file
/// matching its seal, and the index naming exactly the other files, each once,
/// at least one.
fn whole(export: String) -> Result<String, Error> {
    match problem(&export) {
        None => Ok(export),
        Some(why) => Err(Error::Source(format!("incomplete export: {why}"))),
    }
}

fn problem(export: &str) -> Option<String> {
    let Some(mut files) = files(export) else {
        return Some("not a list of {name, text}".into());
    };
    if let Some((name, _)) = files.iter().find(|(_, text)| !sealed(text)) {
        return Some(format!("{name} does not match its seal"));
    }
    let Some(at) = files.iter().position(|(name, _)| name == INDEX) else {
        return Some(format!("no {INDEX} index"));
    };
    let (_, index) = files.swap_remove(at);
    let rows: Vec<&str> = index.lines().filter_map(linked).collect();
    let listed: BTreeSet<&str> = rows.iter().copied().collect();
    let present: BTreeSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    if listed.len() != rows.len() || present.len() != files.len() {
        return Some("an ADR is named twice".into());
    }
    if listed.is_empty() {
        return Some("the index lists no ADRs".into());
    }
    (listed != present).then(|| {
        let (listed, present) = (listed.len(), present.len());
        format!("the index lists {listed} ADRs and the files are {present}")
    })
}

fn files(export: &str) -> Option<Vec<(String, String)>> {
    let list = Value::parse(export).ok()?;
    let file = |f: &Value| {
        let text = |key| Some(f.get(key)?.as_str()?.to_owned());
        Some((text("name")?, text("text")?))
    };
    list.as_array()?.iter().map(file).collect()
}

/// remind-me's seal: the last line, byte for byte, holds the SHA-256 of every
/// byte before it (`export_seal` of `remind_me_core`).
fn sealed(text: &str) -> bool {
    let Some(rest) = text.strip_suffix('\n') else {
        return false;
    };
    let (body, last) = text.split_at(rest.rfind('\n').map_or(0, |at| at + 1));
    last == seal_line(body)
}

fn seal_line(body: &str) -> String {
    let hash: String = Sha256::digest(body.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("<!-- remind-me sha256:{hash}; verify: sed '$d' FILE | sha256sum -->\n")
}

/// The file an index row links: `| [ADR-0001](0001-slug.md) | ...`.
fn linked(line: &str) -> Option<&str> {
    let (_, link) = line.strip_prefix("| [")?.split_once("](")?;
    link.split_once(')').map(|(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn export(files: &[(&str, &str)]) -> String {
        let mut list = Value::array();
        for (name, text) in files {
            let mut file = Value::object();
            file.insert("name", *name);
            file.insert("text", *text);
            list.push(file);
        }
        list.to_json_string()
    }

    fn seal(body: &str) -> String {
        format!("{body}{}", seal_line(body))
    }

    /// The hash was taken with `sha256sum`, not with the code under test.
    const KNOWN: &str = "# a\n<!-- remind-me sha256:fd99dedae7c3f7532f8a65d60f811a05dc9dc3e1c5936b0c554c98aafdad8c10; \
                         verify: sed '$d' FILE | sha256sum -->\n";

    #[test]
    fn a_seal_is_checked_byte_for_byte() {
        assert!(sealed(KNOWN));
        for (why, bad) in [
            ("altered body", KNOWN.replace("# a", "# b")),
            ("CRLF", KNOWN.replace('\n', "\r\n")),
            ("no final newline", KNOWN.trim_end().to_owned()),
            ("cut seal", KNOWN[..KNOWN.len() - 20].to_owned()),
            ("short hash", KNOWN.replacen("; verify", "0; verify", 1)),
            ("other tail", KNOWN.replace("sha256sum", "md5sum")),
            ("text after", format!("{KNOWN}x\n")),
            ("no seal", "# a\n".to_owned()),
        ] {
            assert!(!sealed(&bad), "{why}");
        }
    }

    #[test]
    fn only_a_whole_export_may_replace_the_last_copy() {
        let row = "| [ADR-0001](0001-a.md) | t |\n";
        let (adr, index) = (seal("# a\n"), seal(row));
        let (adr, index) = (("0001-a.md", adr.as_str()), (INDEX, index.as_str()));
        let whole_one = export(&[adr, index]);
        assert_eq!(whole(whole_one.clone()), Ok(whole_one));
        let (none, twice) = (seal("| ADR |\n"), seal(&row.repeat(2)));
        let other = ("0002-b.md", adr.1);
        for (why, bad) in [
            ("nothing", export(&[])),
            ("no index", export(&[adr])),
            ("no rows", export(&[(INDEX, &none)])),
            ("a file missing", export(&[index])),
            ("a file unlisted", export(&[adr, other, index])),
            ("a file twice", export(&[adr, adr, index])),
            ("a row twice", export(&[adr, (INDEX, &twice)])),
            ("two indexes", export(&[adr, index, index])),
            ("an unsealed file", export(&[("0001-a.md", "# a\n"), index])),
            ("an unsealed index", export(&[adr, (INDEX, row)])),
            ("not a list", "not json".to_owned()),
        ] {
            assert!(whole(bad).is_err(), "{why}");
        }
    }

    /// The fake program is a shell script, and seals with GNU `sha256sum`.
    #[cfg(target_os = "linux")]
    mod with_a_program {
        use rusty_fuse_vmd::VmdFs;
        use rusty_vmd::Vmd;

        use super::*;

        const FAKE: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/fake-remind-me.sh"
        );

        /// The report paths after one sync of `project` by `program`.
        fn synced(db: &Path, project: &str, program: &Path) -> Vec<String> {
            let adr = Adr {
                project,
                program,
                every_secs: 3600,
            };
            let store = SqliteStore::open(db).expect("store");
            let reports = reports(db, Some(&adr)).expect("reports");
            let fs = Arc::new(VmdFs::new(Vmd::new(store, reports)));
            // The first sync has run when this returns.
            let _sync = start(&fs, Some(&adr), || 1).expect("start");
            let listed = fs.with_vmd(|vmd| vmd.list()).expect("lock").expect("list");
            let mut paths: Vec<_> = listed.into_iter().map(|e| e.path).collect();
            paths.sort();
            paths
        }

        fn both(project: &str) -> Vec<String> {
            ["0001-first.md", INDEX]
                .map(|name| format!("reports/adr/{project}/{name}"))
                .to_vec()
        }

        #[test]
        fn a_failed_or_partial_fetch_keeps_the_last_copy_of_the_project() {
            let tmp = tempfile::tempdir().expect("tmp");
            let db = tmp.path().join("d.db");
            assert_eq!(synced(&db, "demo", Path::new(FAKE)), both("demo"));
            for way in [
                "nothing", "no-rows", "short", "extra", "twice", "altered", "cut",
            ] {
                // Linked, not copied: a file just written may not be run yet.
                let program = tmp.path().join(way);
                std::os::unix::fs::symlink(FAKE, &program).expect("link");
                assert_eq!(synced(&db, "demo", &program), both("demo"), "{way}");
            }
            for program in ["false", "no-such-program"] {
                assert_eq!(synced(&db, "demo", Path::new(program)), both("demo"));
            }
        }

        #[test]
        fn a_mount_shows_only_the_project_it_asked_for() {
            let tmp = tempfile::tempdir().expect("tmp");
            let db = tmp.path().join("d.db");
            assert_eq!(synced(&db, "demo", Path::new(FAKE)), both("demo"));
            assert!(synced(&db, "other", Path::new("false")).is_empty());
            assert!(synced(&db, "Demo", Path::new("false")).is_empty());
            assert_eq!(synced(&db, "other", Path::new(FAKE)), both("other"));
            assert_eq!(synced(&db, "demo", Path::new("false")), both("demo"));
        }

        #[test]
        fn without_adr_nothing_is_written_beside_the_store() {
            let tmp = tempfile::tempdir().expect("tmp");
            drop(reports(&tmp.path().join("d.db"), None).expect("reports"));
            assert_eq!(std::fs::read_dir(tmp.path()).expect("list").count(), 0);
        }
    }
}
