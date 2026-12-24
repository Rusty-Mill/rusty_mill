//! `reports/mount-health.md`: what a writable mount could not save as asked.

use std::fmt::Write as _;
use std::fs;

use rusty_vmd::{DocStore, ReportStore, Vmd};

use crate::names;
use crate::save::{Kept, Rejected};
use crate::VmdFs;

/// Where the report shows, under the reports directory so it is read-only.
pub(crate) const PATH: &str = "reports/mount-health.md";

/// Whether nothing is stored at the report's name or below it, so a document or
/// report there is never hidden by it.
pub(crate) fn free(paths: &[String]) -> bool {
    let below = format!("{PATH}/");
    !paths.iter().any(|p| p == PATH || p.starts_with(&below))
}

/// The report as markdown. `copies` are (copy, origin) and `files` are the
/// names in the recovery folder.
fn render(saves: &[Rejected], copies: &[(String, String)], files: &[String]) -> String {
    let mut out = String::from("# Mount health\n\n");
    let _ = match saves.len() + copies.len() + files.len() {
        0 => writeln!(out, "No save was refused."),
        _ => writeln!(
            out,
            "**{} refused save(s), {} conflict copy(ies), {} recovery file(s).**",
            saves.len(),
            copies.len(),
            files.len()
        ),
    };
    let _ = writeln!(out, "\n## Refused saves since the mount began\n");
    for save in saves {
        let kept = match &save.kept {
            Kept::Copy(copy) => format!("kept as `{copy}`"),
            Kept::File(file) => format!("kept in `{}`", file.display()),
            Kept::Memory(_) => "**not kept anywhere**".to_owned(),
        };
        let _ = writeln!(out, "- `{}`: {:?}, {kept}", save.path, save.reason);
    }
    section(&mut out, saves.is_empty());
    let _ = writeln!(out, "\n## Conflict copies in the store\n");
    if !copies.is_empty() {
        let _ = writeln!(
            out,
            "Origins are read from the names; a name over {} bytes is clipped, so its origin may be approximate.\n",
            names::STEM_MAX
        );
    }
    for (copy, origin) in copies {
        let _ = writeln!(out, "- `{copy}` (of `{origin}`)");
    }
    section(&mut out, copies.is_empty());
    let _ = writeln!(out, "\n## Files in the recovery folder\n");
    for file in files {
        let _ = writeln!(out, "- `{file}`");
    }
    section(&mut out, files.is_empty());
    out
}

fn section(out: &mut String, empty: bool) {
    if empty {
        out.push_str("None.\n");
    }
}

impl<D, R> VmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    /// Whether the report is listed: the mount is writable, the name is free and
    /// there is something to report, given the stored `paths`.
    pub(crate) fn shows_health(&self, paths: &[String]) -> bool {
        self.recovery.is_some()
            && free(paths)
            && (!self.record().saves.is_empty()
                || paths.iter().any(|p| names::conflict_origin(p).is_some())
                || !self.recovery_files().0.is_empty())
    }

    /// The health report now. What cannot be read is said in the report, not
    /// left out of it.
    pub(crate) fn health(&self, vmd: &Vmd<D, R>) -> String {
        let saves = self.record().saves.clone();
        let (copies, listing) = match vmd.list() {
            Ok(entries) => {
                let found = entries.into_iter().filter_map(|e| {
                    let origin = names::conflict_origin(&e.path)?;
                    Some((e.path, origin))
                });
                (found.collect(), None)
            }
            Err(e) => (
                Vec::new(),
                Some(format!("the store could not be listed: {e}")),
            ),
        };
        let (files, folder) = self.recovery_files();
        let mut out = render(&saves, &copies, &files);
        for unread in listing.into_iter().chain(folder) {
            let _ = writeln!(out, "\n**Not read:** {unread}");
        }
        out
    }

    /// The names in the recovery folder, sorted, and why it could not be read.
    /// A folder not made yet is empty.
    fn recovery_files(&self) -> (Vec<String>, Option<String>) {
        let Some(dir) = &self.recovery else {
            return (Vec::new(), None);
        };
        let read = match fs::read_dir(dir) {
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
            Err(e) => return (Vec::new(), Some(format!("{}: {e}", dir.display()))),
        };
        let mut names: Vec<String> = read
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        (names, None)
    }
}
