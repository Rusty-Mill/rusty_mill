//! Rules 2 to 5 of the spec (rule 1 is [`Manifest::parse`]). Rules 2, 4
//! and 5 need [`Facts`]; without them only rule 3 runs.

use crate::{Facts, Manifest, Pack};
use std::collections::BTreeMap;

/// What [`check`] found. Errors fail the manifest; warnings do not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Check `m` against `facts` (when the caller has Factory to read).
pub fn check(m: &Manifest, facts: Option<&Facts>) -> Report {
    let mut r = Report::default();
    let b = m.budget;
    if b.file_bytes == 0 || b.prompt_bytes == 0 {
        r.errors
            .push("budget: prompt_bytes and file_bytes must be above 0".to_owned());
    } else if b.file_bytes > b.prompt_bytes {
        r.errors.push(format!(
            "budget: file_bytes {} exceeds prompt_bytes {}",
            b.file_bytes, b.prompt_bytes
        ));
    }
    let Some(f) = facts else { return r };
    names(m, f, &mut r);
    if r.ok() {
        worst_case(m, f, &mut r);
        undigested(m, f, &mut r);
    }
    r
}

/// Rule 2: every lens id and domain token exists in Factory.
fn names(m: &Manifest, f: &Facts, r: &mut Report) {
    for l in &m.lenses {
        if !f.lenses.contains(&l.id) {
            r.errors.push(format!("lens {:?}: not in lens.json", l.id));
        }
        for d in l.domains.iter().filter(|d| !f.domains.contains_key(*d)) {
            r.errors
                .push(format!("lens {:?}: domain {d:?} not in domains.json", l.id));
        }
    }
}

/// Rule 4: per lens, the files that fit `file_bytes`, over every allowed
/// domain, sum to at most `prompt_bytes`.
fn worst_case(m: &Manifest, f: &Facts, r: &mut Report) {
    for l in &m.lenses {
        // The composer keeps knowledge and standards apart, so a path listed
        // in both counts twice: dedupe within a section only.
        let mut seen: BTreeMap<(bool, &str), usize> = BTreeMap::new();
        for p in l.domains.iter().filter_map(|d| f.domains.get(d)) {
            let sections = [(false, &p.knowledge), (true, &p.standards)];
            for (standard, files) in sections {
                for file in files.iter().filter(|f| f.bytes <= m.budget.file_bytes) {
                    seen.insert((standard, &file.path), file.bytes);
                }
            }
        }
        let sum: usize = seen.values().sum();
        if sum > m.budget.prompt_bytes {
            r.errors.push(format!(
                "lens {:?}: worst case {sum} bytes exceeds prompt_bytes {}",
                l.id, m.budget.prompt_bytes
            ));
        }
    }
}

/// Rule 5 (warning): an over-size knowledge file with no digest after it.
fn undigested(m: &Manifest, f: &Facts, r: &mut Report) {
    let mut warned = std::collections::BTreeSet::new();
    for d in m.lenses.iter().flat_map(|l| &l.domains) {
        let Some(Pack { knowledge, .. }) = f.domains.get(d) else {
            continue;
        };
        for (i, file) in knowledge.iter().enumerate() {
            let digest = digest_of(&file.path);
            let followed = knowledge.get(i + 1).is_some_and(|n| n.path == digest);
            if file.bytes > m.budget.file_bytes && !followed && warned.insert(&file.path) {
                r.warnings.push(format!(
                    "{}: {} bytes over file_bytes and no digest after it in {d:?}; it will be dropped",
                    file.path, file.bytes
                ));
            }
        }
    }
}

/// `knowledge/<stem>.md` -> `knowledge/digests/<stem>.md` (Factory D393).
fn digest_of(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, name)) => format!("{dir}/digests/{name}"),
        None => format!("digests/{path}"),
    }
}
