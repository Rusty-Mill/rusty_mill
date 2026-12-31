//! A project's ADRs under `reports/adr/<project>/` while the mount is up.
//!
//! `program` is run as `<program> export --template adr --project <p> --out
//! <dir>`: `rusty-remind-me` itself, or a script that fetches from the machine
//! holding the store. The last good copy is kept beside the store, and shows
//! when a fetch fails.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rusty_fuse_vmd::{spawn_adr_sync, VmdAccess};
use rusty_vmd::{AdrBundle, Error, Subscription, Ts};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

use crate::cli::Adr;

/// Where snapshots are kept: in `<db>.reports.db` when ADRs were asked for,
/// otherwise nowhere.
pub fn reports(db: &Path, adr: Option<&Adr<'_>>) -> Result<SqliteReports, String> {
    if adr.is_none() {
        return SqliteReports::open_in_memory().map_err(|e| e.to_string());
    }
    let path = beside(db);
    SqliteReports::open(&path).map_err(|e| format!("{}: {e}", path.display()))
}

fn beside(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(".reports.db");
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
        whole(project, export)
    };
    let every = Duration::from_secs(adr.every_secs);
    spawn_adr_sync(fs.clone(), adr.project.to_owned(), every, fetch, now)
        .map(Some)
        .map_err(|e| format!("adr sync: {e}"))
}

/// Refuses an export without its index. The sync removes what an export no
/// longer lists, so an empty one that "succeeded" would erase the last copy.
fn whole(project: &str, export: String) -> Result<String, Error> {
    let indexed = AdrBundle::parse(project, &export)?
        .names()
        .any(|name| name == "README.md");
    match indexed {
        true => Ok(export),
        false => Err(Error::Source("the export has no README.md index".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_without_its_index_is_refused() {
        let indexed = r##"[{"name":"README.md","text":"# x"}]"##;
        assert_eq!(whole("p", indexed.to_owned()), Ok(indexed.to_owned()));
        for bad in ["[]", r##"[{"name":"0001-a.md","text":"# a"}]"##, "not json"] {
            assert!(whole("p", bad.to_owned()).is_err(), "{bad}");
        }
    }

    /// The fake program is a shell script.
    #[cfg(unix)]
    mod with_a_program {
        use rusty_fuse_vmd::VmdFs;
        use rusty_vmd::Vmd;

        use super::*;

        const FAKE: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/fake-remind-me.sh"
        );

        /// The report paths after one sync of `project` by `program`.
        fn synced(db: &Path, project: &str, program: &str) -> Vec<String> {
            let adr = Adr {
                project,
                program: Path::new(program),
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

        #[test]
        fn adrs_appear_and_outlive_a_failed_or_empty_fetch() {
            let tmp = tempfile::tempdir().expect("tmp");
            let db = tmp.path().join("d.db");
            let both = [
                "reports/adr/demo/0001-first.md",
                "reports/adr/demo/README.md",
            ];
            assert_eq!(synced(&db, "demo", FAKE), both);
            assert!(beside(&db).exists());
            // The next mounts cannot fetch: the program fails, then is missing.
            assert_eq!(synced(&db, "demo", "false"), both);
            assert_eq!(synced(&db, "demo", "no-such-program"), both);
            // An export that succeeds with nothing in it adds and removes nothing.
            assert_eq!(synced(&db, "empty", FAKE), both);
        }

        #[test]
        fn without_adr_nothing_is_written_beside_the_store() {
            let tmp = tempfile::tempdir().expect("tmp");
            let db = tmp.path().join("d.db");
            drop(reports(&db, None).expect("reports"));
            assert!(!beside(&db).exists());
        }
    }
}
