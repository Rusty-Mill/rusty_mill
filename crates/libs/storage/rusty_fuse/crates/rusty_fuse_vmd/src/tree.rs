//! The directory tree implied by the store's flat path list.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::sync::Arc;

use rusty_fuse::{Name, NodeKind, Verifier};
use rusty_vmd::{
    Described, DocPath, DocStore, Error, QueryState, ReportStore, Vmd, REPORTS_PREFIX,
};

/// A resolved path.
pub(crate) enum Node {
    Dir,
    /// The content and the time it dates from, in milliseconds since the epoch.
    File {
        content: Arc<[u8]>,
        at: u64,
    },
    /// A report that is defined but cannot render, and why.
    Unrendered(Error),
}

fn file(body: String, at: u64) -> Node {
    Node::File {
        content: body.into_bytes().into(),
        at,
    }
}

/// The document or report at `path`, `None` if there is none there. An error is
/// the store failing; a report that cannot render is a node.
pub(crate) fn read<D: DocStore, R: ReportStore>(
    vmd: &Vmd<D, R>,
    path: &str,
) -> Result<Option<Node>, Error> {
    let found = if path.starts_with(REPORTS_PREFIX) {
        report(vmd, path)
    } else {
        match DocPath::parse(path) {
            Ok(doc) => vmd.read(&doc, None).map(|d| file(d.body, d.rev.at)),
            // Not a path a document can have, such as the `reports` directory.
            Err(_) => return Ok(None),
        }
    };
    match found {
        Ok(node) => Ok(Some(node)),
        // Only these two come from rendering. Anything else is the store's.
        Err(e @ (Error::MissingSnapshot { .. } | Error::Template(_))) => {
            Ok(Some(Node::Unrendered(e)))
        }
        Err(Error::NotFound(_) | Error::BadPath(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

fn report<D: DocStore, R: ReportStore>(vmd: &Vmd<D, R>, path: &str) -> Result<Node, Error> {
    let body = vmd.open(path)?;
    let Described::Report { queries } = vmd.describe(path)? else {
        return Ok(file(body, 0));
    };
    let observed = queries.values().filter_map(|state| match state {
        QueryState::Missing => None,
        QueryState::Empty { observed_at } | QueryState::Ready { observed_at } => Some(*observed_at),
    });
    Ok(file(body, observed.max().unwrap_or(0)))
}

/// `parent/name`, where the root is `""`.
pub(crate) fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// Whether every segment of `path` can be a port name.
pub(crate) fn nameable(path: &str) -> bool {
    path.split('/').all(|s| Name::new(s.as_bytes()).is_ok())
}

/// The part of `path` below `dir`, if it is below it.
fn below<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    if dir.is_empty() {
        return Some(path);
    }
    path.strip_prefix(dir)?.strip_prefix('/')
}

pub(crate) fn has_children(paths: &[String], dir: &str) -> bool {
    paths.iter().any(|p| below(p, dir).is_some())
}

/// The names directly inside `dir`, sorted, with their kinds. A name that is
/// both a file and a directory breaks the store's own rule; its path is the
/// error.
pub(crate) fn children(paths: &[String], dir: &str) -> Result<BTreeMap<String, NodeKind>, String> {
    let mut out = BTreeMap::new();
    for rest in paths.iter().filter_map(|p| below(p, dir)) {
        // A path ending in `/` only says its directory exists.
        if rest.is_empty() {
            continue;
        }
        let (name, kind) = match rest.split_once('/') {
            Some((name, _)) => (name, NodeKind::Dir),
            None => (rest, NodeKind::File),
        };
        match out.entry(name.to_owned()) {
            Entry::Vacant(slot) => {
                slot.insert(kind);
            }
            Entry::Occupied(slot) if *slot.get() != kind => return Err(join(dir, name)),
            Entry::Occupied(_) => {}
        }
    }
    Ok(out)
}

/// FNV-1a over the names and kinds; never [`Verifier::NONE`].
pub(crate) fn verifier(children: &BTreeMap<String, NodeKind>) -> Verifier {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (name, kind) in children {
        let tag = u8::from(*kind == NodeKind::Dir);
        for &byte in name.as_bytes().iter().chain([0, tag].iter()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    Verifier(hash.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(all: &[&str]) -> Vec<String> {
        all.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn directories_are_implied_and_prefixes_match_whole_segments() {
        let all = paths(&["a.md", "d/x.md", "d/e/y.md", "dx.md"]);
        let root = children(&all, "").expect("no clash");
        let names: Vec<_> = root.keys().map(String::as_str).collect();
        assert_eq!(names, ["a.md", "d", "dx.md"]);
        assert_eq!(root["d"], NodeKind::Dir);
        let inside = children(&all, "d").expect("no clash");
        assert_eq!(inside.keys().collect::<Vec<_>>(), ["e", "x.md"]);
        assert!(has_children(&all, "d/e") && !has_children(&all, "a.md"));
        assert!(!has_children(&all, "dx"), "a prefix is not a directory");
        let empty = paths(&["d/e/"]);
        assert!(has_children(&empty, "d/e"));
        assert!(children(&empty, "d/e").expect("no clash").is_empty());
        assert_eq!(children(&empty, "d").expect("no clash")["e"], NodeKind::Dir);
    }

    #[test]
    fn a_name_that_is_both_file_and_directory_is_reported() {
        let all = paths(&["a", "a/b"]);
        assert_eq!(children(&all, ""), Err("a".to_owned()));
    }

    #[test]
    fn the_name_limit_is_per_segment() {
        let max = "n".repeat(rusty_fuse::NAME_MAX);
        assert!(nameable(&format!("{max}/{max}")));
        assert!(!nameable(&format!("d/{max}n")));
    }

    #[test]
    fn the_verifier_changes_with_a_name_or_a_kind() {
        let of = |all: &[&str]| verifier(&children(&paths(all), "").expect("no clash"));
        assert_ne!(of(&["a"]), of(&["b"]));
        assert_ne!(of(&["a"]), of(&["a/x"]));
        assert_ne!(of(&[]), Verifier::NONE);
    }
}
