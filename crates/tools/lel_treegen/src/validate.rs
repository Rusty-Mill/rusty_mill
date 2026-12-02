//! Checks a manifest's entries before anything touches the filesystem.
//!
//! A manifest is read from disk, so its paths are external input. Before
//! `write`, `delta` or `verify` acts on one, every entry must:
//! - have a relative `/`-separated path under `local/`, `nas/` or `outside/`,
//!   with no empty, `.` or `..` component, no `\`, `:` or NUL, and no component
//!   over 255 bytes;
//! - be unique, and sit only below directories (never below a file or link);
//! - if a hard link, name a regular-file entry of the same set;
//! - if a symbolic link, live under `local/` or `nas/` and resolve, lexically
//!   from its own directory, to a regular-file entry under `outside/` (the
//!   documented link fixtures: links that leave the scanned roots).
//!
//! Pure: no I/O.

use std::collections::HashMap;

use crate::plan::{Entry, Kind};
use crate::profile::ProfileError;

/// The top-level directories a tree may hold.
const ROOTS: [&str; 3] = ["local", "nas", "outside"];
/// The roots a scanner sees; links may only start here.
const SCANNED: [&str; 2] = ["local", "nas"];
/// Where every symbolic link must lead.
const LINK_TARGETS: &str = "outside";
const MAX_COMPONENT: usize = 255;

/// Validates every entry of `entries` as one tree (pass the base and the delta
/// together to validate a delta against its base).
///
/// # Errors
/// The first entry that breaks a rule, with the rule it breaks.
pub fn entries<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Result<(), ProfileError> {
    let all: Vec<&Entry> = entries.into_iter().collect();
    let mut kinds: HashMap<&str, &Kind> = HashMap::with_capacity(all.len());
    for e in &all {
        path(&e.path).map_err(|why| bad(&e.path, &why))?;
        if kinds.insert(e.path.as_str(), &e.kind).is_some() {
            return Err(bad(&e.path, "appears twice"));
        }
    }
    for e in &all {
        ancestors_are_dirs(&e.path, &kinds)?;
        links_stay_inside(e, &kinds)?;
    }
    Ok(())
}

fn bad(path: &str, why: &str) -> ProfileError {
    ProfileError(format!("manifest entry {path:?} {why}"))
}

/// Checks one relative path; returns why it is refused.
fn path(p: &str) -> Result<(), String> {
    let mut parts = p.split('/');
    if !parts.next().is_some_and(|top| ROOTS.contains(&top)) {
        return Err(format!("is not under {}", ROOTS.join("/, ")));
    }
    for part in p.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("has an empty, `.` or `..` component".into());
        }
        if part.len() > MAX_COMPONENT {
            return Err(format!("has a component over {MAX_COMPONENT} bytes"));
        }
        if part.contains(['\\', ':', '\0']) {
            return Err("has a `\\`, `:` or NUL".into());
        }
    }
    if p.split('/').count() < 2 {
        return Err("names a root itself".into());
    }
    Ok(())
}

/// No entry may sit below a file or a link; only below directories.
fn ancestors_are_dirs(p: &str, kinds: &HashMap<&str, &Kind>) -> Result<(), ProfileError> {
    let mut end = 0;
    while let Some(i) = p[end..].find('/') {
        end += i;
        if let Some(kind) = kinds.get(&p[..end])
            && **kind != Kind::UnreadableDir
        {
            return Err(bad(
                p,
                &format!("sits below the non-directory {:?}", &p[..end]),
            ));
        }
        end += 1;
    }
    Ok(())
}

fn is_regular(kind: Option<&&Kind>) -> bool {
    matches!(kind, Some(Kind::File | Kind::Unreadable))
}

fn links_stay_inside(e: &Entry, kinds: &HashMap<&str, &Kind>) -> Result<(), ProfileError> {
    match &e.kind {
        Kind::Hardlink { target } => {
            if !is_regular(kinds.get(target.as_str())) {
                return Err(bad(&e.path, "is a hard link to no regular-file entry"));
            }
        }
        Kind::Symlink { target } => {
            let top = e.path.split('/').next().unwrap_or_default();
            if !SCANNED.contains(&top) {
                return Err(bad(&e.path, "is a link outside the scanned roots"));
            }
            let resolved = resolve(&e.path, target)
                .ok_or_else(|| bad(&e.path, "has a link target that leaves the tree"))?;
            let lands = resolved.split('/').next() == Some(LINK_TARGETS)
                && is_regular(kinds.get(resolved.as_str()));
            if !lands {
                return Err(bad(
                    &e.path,
                    &format!(
                        "has a link target that is no regular-file entry under {LINK_TARGETS}/"
                    ),
                ));
            }
        }
        Kind::File | Kind::Unreadable | Kind::UnreadableDir => {}
    }
    Ok(())
}

/// Resolves a relative link `target` lexically from the directory of `link`;
/// `None` if it is absolute, malformed or climbs above the tree root.
fn resolve(link: &str, target: &str) -> Option<String> {
    if target.is_empty() || target.starts_with('/') || target.contains(['\\', ':', '\0']) {
        return None;
    }
    let mut parts: Vec<&str> = link.split('/').collect();
    parts.pop();
    for part in target.split('/') {
        match part {
            "" | "." => return None,
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Profile;
    use crate::plan::{Content, plan};

    fn file(path: &str) -> Entry {
        Entry {
            path: path.into(),
            size: 0,
            kind: Kind::File,
            content: Content::Empty,
            group: None,
        }
    }

    fn with(path: &str, kind: Kind) -> Entry {
        Entry { kind, ..file(path) }
    }

    #[test]
    fn planned_trees_are_valid() {
        let tree = plan(1, 0.0001, &Profile::default()).expect("plan");
        entries(tree.entries()).expect("valid");
    }

    #[test]
    fn hostile_paths_are_refused() {
        for p in [
            "/etc/passwd",
            "local/../../x",
            "local/./x",
            "local//x",
            "elsewhere/x",
            "local",
            "local\\..\\x",
            "C:/x",
            "local/a:b",
            "local/a\0b",
        ] {
            assert!(entries([&file(p)]).is_err(), "{p:?} accepted");
        }
        let long = format!("local/{}", "n".repeat(256));
        assert!(entries([&file(&long)]).is_err());
    }

    #[test]
    fn duplicates_and_entries_below_files_are_refused() {
        assert!(entries([&file("local/a"), &file("local/a")]).is_err());
        assert!(entries([&file("local/a"), &file("local/a/b")]).is_err());
        let dir = with("local/d", Kind::UnreadableDir);
        entries([&dir, &file("local/d/b")]).expect("below a directory");
    }

    #[test]
    fn links_must_stay_in_their_boundaries() {
        let copy = file("outside/c.bin");
        let ok = with(
            "local/links/l",
            Kind::Symlink {
                target: "../../outside/c.bin".into(),
            },
        );
        entries([&copy, &ok]).expect("documented fixture");
        for target in [
            "../../../etc/passwd",
            "/etc/passwd",
            "../../outside/missing.bin",
            "../a",
            "../../outside/./c.bin",
        ] {
            let l = with(
                "local/links/l",
                Kind::Symlink {
                    target: target.into(),
                },
            );
            assert!(
                entries([&copy, &file("local/a"), &l]).is_err(),
                "{target:?} accepted"
            );
        }
        let from_outside = with(
            "outside/l",
            Kind::Symlink {
                target: "c.bin".into(),
            },
        );
        assert!(entries([&copy, &from_outside]).is_err());
        let hard = with(
            "local/h",
            Kind::Hardlink {
                target: "../outside/c.bin".into(),
            },
        );
        assert!(entries([&copy, &hard]).is_err());
        let hard_ok = with(
            "local/h",
            Kind::Hardlink {
                target: "outside/c.bin".into(),
            },
        );
        entries([&copy, &hard_ok]).expect("hard link to a file entry");
    }
}
