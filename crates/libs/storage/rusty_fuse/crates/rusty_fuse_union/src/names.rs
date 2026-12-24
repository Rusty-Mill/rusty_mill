//! Merging two directory listings into one: pure, no I/O (D1182).
//!
//! The real side wins a name. A virtual entry that clashes with a real one
//! (unless both are directories, which merge) is shown with `-virtual` put
//! before its last extension: `notes.md` becomes `notes-virtual.md`.

use std::collections::BTreeMap;

use rusty_fuse::{NodeId, NodeKind, NAME_MAX};

/// What a virtual entry's name gets when it clashes.
pub(crate) const SUFFIX: &[u8] = b"-virtual";

/// One entry as one side listed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) name: Vec<u8>,
    pub(crate) kind: NodeKind,
    pub(crate) id: NodeId,
}

/// The virtual half of a shown entry: its own name and node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VirtRef {
    pub(crate) name: Vec<u8>,
    pub(crate) id: NodeId,
}

/// One name the union shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) name: Vec<u8>,
    pub(crate) kind: NodeKind,
    pub(crate) real: Option<NodeId>,
    pub(crate) virt: Option<VirtRef>,
}

/// Whether `name` could be one a clash produced.
pub(crate) fn has_suffix(name: &[u8]) -> bool {
    name.windows(SUFFIX.len()).any(|w| w == SUFFIX)
}

/// `name` with [`SUFFIX`] before its last extension (a leading dot is not an
/// extension), or `None` when the result would be too long for a name.
fn suffixed(name: &[u8]) -> Option<Vec<u8>> {
    let dot = name.iter().rposition(|&b| b == b'.').filter(|&i| i > 0);
    let at = dot.unwrap_or(name.len());
    let mut out = Vec::with_capacity(name.len() + SUFFIX.len());
    out.extend_from_slice(&name[..at]);
    out.extend_from_slice(SUFFIX);
    out.extend_from_slice(&name[at..]);
    (out.len() <= NAME_MAX).then_some(out)
}

/// Merges the two listings, sorted by shown name.
///
/// A clashing virtual entry whose suffixed name cannot be made (too long) is
/// left out.
pub(crate) fn merge(real: &[Item], virt: &[Item]) -> Vec<Shown> {
    let mut out: BTreeMap<Vec<u8>, Shown> = real
        .iter()
        .map(|r| {
            let shown = Shown {
                name: r.name.clone(),
                kind: r.kind,
                real: Some(r.id),
                virt: None,
            };
            (r.name.clone(), shown)
        })
        .collect();
    let mut clashed = Vec::new();
    for v in virt {
        let half = VirtRef {
            name: v.name.clone(),
            id: v.id,
        };
        match out.get_mut(&v.name) {
            None => {
                let shown = Shown {
                    name: v.name.clone(),
                    kind: v.kind,
                    real: None,
                    virt: Some(half),
                };
                out.insert(v.name.clone(), shown);
            }
            Some(s) if s.kind == NodeKind::Dir && v.kind == NodeKind::Dir => s.virt = Some(half),
            Some(_) => clashed.push((v.kind, half)),
        }
    }
    // After every literal name is placed, so a literal `a-virtual.md` is never
    // displaced by the rename of a clashing `a.md`.
    for (kind, half) in clashed {
        let mut name = half.name.clone();
        let free = loop {
            let Some(next) = suffixed(&name) else {
                break None;
            };
            if !out.contains_key(&next) {
                break Some(next);
            }
            name = next;
        };
        if let Some(name) = free {
            let shown = Shown {
                name: name.clone(),
                kind,
                real: None,
                virt: Some(half),
            };
            out.insert(name, shown);
        }
    }
    out.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> NodeId {
        NodeId::new(n).expect("non-zero")
    }

    fn item(name: &str, kind: NodeKind, n: u64) -> Item {
        Item {
            name: name.as_bytes().to_vec(),
            kind,
            id: id(n),
        }
    }

    fn names(shown: &[Shown]) -> Vec<&str> {
        shown
            .iter()
            .map(|s| std::str::from_utf8(&s.name).expect("utf8"))
            .collect()
    }

    #[test]
    fn suffix_goes_before_the_last_extension() {
        assert_eq!(suffixed(b"a.md"), Some(b"a-virtual.md".to_vec()));
        assert_eq!(suffixed(b"a.tar.gz"), Some(b"a.tar-virtual.gz".to_vec()));
        assert_eq!(suffixed(b"notes"), Some(b"notes-virtual".to_vec()));
        assert_eq!(suffixed(b".rc"), Some(b".rc-virtual".to_vec()));
        assert_eq!(suffixed(&[b'x'; NAME_MAX]), None);
    }

    #[test]
    fn disjoint_names_pass_through_sorted() {
        let real = [item("b.txt", NodeKind::File, 2)];
        let virt = [item("a.md", NodeKind::File, 7)];
        let shown = merge(&real, &virt);
        assert_eq!(names(&shown), ["a.md", "b.txt"]);
        assert_eq!(shown[0].virt.as_ref().map(|v| v.id), Some(id(7)));
        assert_eq!(shown[1].real, Some(id(2)));
    }

    #[test]
    fn real_wins_a_clash_and_the_virtual_one_is_renamed() {
        let real = [item("a.md", NodeKind::File, 2)];
        let virt = [item("a.md", NodeKind::File, 7)];
        let shown = merge(&real, &virt);
        assert_eq!(names(&shown), ["a-virtual.md", "a.md"]);
        assert_eq!(shown[1].real, Some(id(2)));
        assert!(shown[1].virt.is_none());
        assert_eq!(shown[0].real, None);
        let half = shown[0].virt.as_ref().expect("virtual half");
        assert_eq!((half.name.as_slice(), half.id), (&b"a.md"[..], id(7)));
    }

    #[test]
    fn two_directories_merge_but_a_file_and_a_directory_clash() {
        let real = [
            item("d", NodeKind::Dir, 2),
            item("x", NodeKind::File, 3),
            item("y", NodeKind::Dir, 4),
        ];
        let virt = [
            item("d", NodeKind::Dir, 7),
            item("x", NodeKind::Dir, 8),
            item("y", NodeKind::File, 9),
        ];
        let shown = merge(&real, &virt);
        assert_eq!(names(&shown), ["d", "x", "x-virtual", "y", "y-virtual"]);
        assert!(shown[0].real.is_some() && shown[0].virt.is_some());
        assert_eq!(shown[2].kind, NodeKind::Dir);
        assert_eq!(shown[4].kind, NodeKind::File);
    }

    #[test]
    fn a_literal_virtual_name_is_never_displaced_by_a_rename() {
        let real = [item("a.md", NodeKind::File, 2)];
        let virt = [
            item("a.md", NodeKind::File, 7),
            item("a-virtual.md", NodeKind::File, 8),
        ];
        let shown = merge(&real, &virt);
        assert_eq!(
            names(&shown),
            ["a-virtual-virtual.md", "a-virtual.md", "a.md"]
        );
        let literal = &shown[1];
        assert_eq!(literal.virt.as_ref().map(|v| v.id), Some(id(8)));
        let renamed = &shown[0];
        assert_eq!(renamed.virt.as_ref().map(|v| v.id), Some(id(7)));
    }

    #[test]
    fn a_real_entry_already_named_like_the_rename_pushes_it_on() {
        let real = [
            item("a.md", NodeKind::File, 2),
            item("a-virtual.md", NodeKind::File, 3),
        ];
        let virt = [item("a.md", NodeKind::File, 7)];
        let shown = merge(&real, &virt);
        assert_eq!(
            names(&shown),
            ["a-virtual-virtual.md", "a-virtual.md", "a.md"]
        );
        assert_eq!(shown[1].real, Some(id(3)));
    }

    #[test]
    fn a_clash_that_cannot_be_renamed_is_dropped() {
        let long = "x".repeat(NAME_MAX);
        let real = [item(&long, NodeKind::File, 2)];
        let virt = [item(&long, NodeKind::File, 7)];
        assert_eq!(merge(&real, &virt).len(), 1);
    }

    #[test]
    fn has_suffix_spots_candidates() {
        assert!(has_suffix(b"a-virtual.md"));
        assert!(!has_suffix(b"a.md"));
    }
}
