//! `aienv manifest check`: read the manifest (and, with `--factory`, Factory's
//! `lens.json` and `domains.json` and the sizes of the files it maps), then
//! run [`ai_env_manifest::check`], the same check orch runs at load.

use crate::args::ManifestCheck;
use crate::run::{Error, Outcome};
use ai_env_manifest::{check, Facts, Manifest, MAX_BYTES};
use std::fs;
use std::io::{Read as _, Write};
use std::path::Path;

/// Factory's lens config and domain map, at the checkout root.
const LENS: &str = "lens.json";
const MAP: &str = "domains.json";

pub(crate) fn manifest(
    c: &ManifestCheck,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<Outcome, Error> {
    let text = read(&c.file, MAX_BYTES)?;
    let repo = c
        .file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let facts = c.factory.as_deref().map(|f| facts(f, repo)).transpose()?;
    let shown = c.file.display();
    let report = match Manifest::parse(&text) {
        Ok(m) => check(&m, facts.as_ref()),
        Err(e) => {
            writeln!(err, "error: {shown}: {e}")?;
            return Ok(Outcome::Refused);
        }
    };
    for w in &report.warnings {
        writeln!(err, "warning: {shown}: {w}")?;
    }
    for e in &report.errors {
        writeln!(err, "error: {shown}: {e}")?;
    }
    if !report.ok() {
        return Ok(Outcome::Refused);
    }
    let scope = if facts.is_some() {
        "against Factory"
    } else {
        "shape and budget only"
    };
    writeln!(out, "{shown}: valid ({scope})")?;
    Ok(Outcome::Done)
}

/// `repo` is the folder holding the manifest, so its `DOMAIN.md` is the one orch composes.
fn facts(factory: &Path, repo: &Path) -> Result<Facts, Error> {
    let lens = read(&factory.join(LENS), MAX_BYTES)?;
    let map = read(&factory.join(MAP), MAX_BYTES)?;
    let mut facts = Facts::parse(&lens, &map, |rel| plain_size(factory, rel)).map_err(|e| {
        Error::from(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{}: {e}", factory.display()),
        ))
    })?;
    facts.pack_bytes = pack_size(repo)?;
    Ok(facts)
}

/// The file's text, refusing one over `cap` bytes.
fn read(path: &Path, cap: usize) -> Result<String, Error> {
    let file = fs::File::open(path).map_err(|e| with_path(path, e))?;
    let mut text = String::new();
    file.take(cap as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| with_path(path, e))?;
    if text.len() > cap {
        return Err(Error::from(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{}: over the {cap}-byte cap", path.display()),
        )));
    }
    Ok(text)
}

fn with_path(path: &Path, e: std::io::Error) -> Error {
    Error::from(std::io::Error::new(
        e.kind(),
        format!("{}: {e}", path.display()),
    ))
}

/// The size of `root/rel` when it is a regular file reached without a symlink
/// anywhere below `root`: the runtime catalog's confinement rule, so a
/// checkout that passes here cannot fail `Catalog::open` on a link.
fn plain_size(root: &Path, rel: &str) -> Option<usize> {
    let mut path = root.to_path_buf();
    for part in Path::new(rel).components() {
        path.push(part);
        if fs::symlink_metadata(&path).ok()?.file_type().is_symlink() {
            return None;
        }
    }
    let meta = fs::metadata(&path).ok().filter(|m| m.is_file())?;
    usize::try_from(meta.len()).ok()
}

/// The size of the repo's `DOMAIN.md`: `None` only when it is absent, as in
/// the runtime catalog. A symlink or a non-regular file is an error there, so
/// it is one here.
fn pack_size(repo: &Path) -> Result<Option<usize>, Error> {
    let path = repo.join("DOMAIN.md");
    let meta = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(with_path(&path, e)),
    };
    if !meta.file_type().is_file() {
        let why = "must be a regular file, not a symlink or a directory";
        return Err(with_path(&path, std::io::Error::other(why)));
    }
    Ok(usize::try_from(meta.len()).ok())
}
