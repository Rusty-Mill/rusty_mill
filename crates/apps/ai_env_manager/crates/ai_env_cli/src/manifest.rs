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
    let shown = c.file.display();
    let m = match Manifest::parse(&text) {
        Ok(m) => m,
        Err(e) => {
            writeln!(err, "error: {shown}: {e}")?;
            return Ok(Outcome::Refused);
        }
    };
    let cap = m.budget.file_bytes;
    let facts = c
        .factory
        .as_deref()
        .map(|f| facts(f, repo, cap))
        .transpose()?;
    let report = check(&m, facts.as_ref());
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
/// `cap` is the manifest's `file_bytes`: the runtime reads (and decodes) a file only up to it.
fn facts(factory: &Path, repo: &Path, cap: usize) -> Result<Facts, Error> {
    let lens = read_plain(factory, LENS)?;
    let map = read_plain(factory, MAP)?;
    let mut facts =
        Facts::parse(&lens, &map, |rel| plain_size(factory, rel, cap)).map_err(|e| {
            Error::from(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{}: {e}", factory.display()),
            ))
        })?;
    facts.pack_bytes = pack_size(repo, cap)?;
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

/// A catalog input (`lens.json`, `domains.json`) read with the runtime's
/// confinement rule: no symlink anywhere below `root`.
fn read_plain(root: &Path, rel: &str) -> Result<String, Error> {
    let path = root.join(rel);
    plain_size(root, rel, MAX_BYTES).ok_or_else(|| {
        with_path(
            &path,
            std::io::Error::other("is missing or not a plain file"),
        )
    })?;
    read(&path, MAX_BYTES)
}

/// The size of `root/rel` when it is a regular file reached without a symlink
/// anywhere below `root` and, within `cap`, valid UTF-8: the runtime
/// catalog's rules, so a checkout that passes here cannot fail `Catalog::open`
/// on a link or on undecodable text. An over-cap file is never read there, so
/// only its size is taken.
fn plain_size(root: &Path, rel: &str, cap: usize) -> Option<usize> {
    let mut path = root.to_path_buf();
    for part in Path::new(rel).components() {
        path.push(part);
        if fs::symlink_metadata(&path).ok()?.file_type().is_symlink() {
            return None;
        }
    }
    let meta = fs::metadata(&path).ok().filter(|m| m.is_file())?;
    let len = usize::try_from(meta.len()).ok()?;
    if len > cap {
        return Some(len);
    }
    read(&path, cap).ok().map(|t| t.len())
}

/// The size of the repo's `DOMAIN.md`: `None` only when it is absent, as in
/// the runtime catalog. A symlink or a non-regular file is an error there, so
/// it is one here.
fn pack_size(repo: &Path, cap: usize) -> Result<Option<usize>, Error> {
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
    let len = usize::try_from(meta.len()).ok();
    if len.is_some_and(|n| n <= cap) {
        read(&path, cap)?;
    }
    Ok(len)
}
