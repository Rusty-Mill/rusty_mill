//! A parsed manifest against what Factory holds. Pure: the caller reads the files' sizes.

use std::collections::{BTreeMap, BTreeSet};

use crate::parse::Manifest;

/// A file `domains.json` names, with its size on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizedFile {
    pub path: String,
    pub bytes: usize,
}

/// What Factory holds, as the caller read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    /// Lens ids in `lens.json`.
    pub lenses: BTreeSet<String>,
    /// Domain token to its knowledge files, in map order (a digest follows its full file).
    pub knowledge: BTreeMap<String, Vec<SizedFile>>,
    /// Domain token to its standards files.
    pub standards: BTreeMap<String, Vec<SizedFile>>,
}

/// How bad a [`Finding`] is. Only errors make a manifest invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// One result of [`check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    pub message: String,
}

/// Where Factory keeps a digest: under this folder, named like its full file (D393).
const DIGESTS: &str = "knowledge/digests/";

/// Spec § check rules 2, 4 and 5. Empty means clean. Orch fails closed on any error.
pub fn check(m: &Manifest, known: &Known) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut note = |severity, message: String| out.push(Finding { severity, message });
    let cap = m.budget.file_bytes;
    for lens in &m.lenses {
        if !known.lenses.contains(&lens.id) {
            note(
                Severity::Error,
                format!("lens {:?}: not in lens.json", lens.id),
            );
        }
        let mut files: BTreeMap<&str, usize> = BTreeMap::new();
        for d in &lens.domains {
            let (k, s) = (known.knowledge.get(d), known.standards.get(d));
            if k.is_none() && s.is_none() {
                note(
                    Severity::Error,
                    format!("lens {:?}: domain {d:?} not in domains.json", lens.id),
                );
                continue;
            }
            let k = k.map_or(&[][..], Vec::as_slice);
            for (i, f) in k.iter().enumerate() {
                if f.bytes > cap && !k.get(i + 1).is_some_and(|n| digest_of(f, n, cap)) {
                    note(
                        Severity::Warning,
                        format!(
                            "{}: over {cap} bytes with no digest after it; it will be dropped",
                            f.path
                        ),
                    );
                }
            }
            files.extend(sized(k, cap));
            files.extend(sized(s.map_or(&[][..], Vec::as_slice), cap));
        }
        let total: usize = files.values().sum();
        if total > m.budget.prompt_bytes {
            note(
                Severity::Error,
                format!(
                    "lens {:?}: its domains can compose {total} bytes, over prompt_bytes {}",
                    lens.id, m.budget.prompt_bytes
                ),
            );
        }
    }
    out
}

fn sized(files: &[SizedFile], cap: usize) -> impl Iterator<Item = (&str, usize)> {
    files
        .iter()
        .filter(move |f| f.bytes <= cap)
        .map(|f| (f.path.as_str(), f.bytes))
}

/// Whether `next` is the in-cap digest of `full`.
fn digest_of(full: &SizedFile, next: &SizedFile, cap: usize) -> bool {
    let name = full.path.rsplit('/').next().unwrap_or(&full.path);
    next.bytes <= cap && next.path == format!("{DIGESTS}{name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn f(path: &str, bytes: usize) -> SizedFile {
        SizedFile {
            path: path.into(),
            bytes,
        }
    }

    fn known() -> Known {
        let mut k = Known {
            lenses: ["architect", "adversary"].map(String::from).into(),
            ..Known::default()
        };
        k.knowledge.insert(
            "rust".into(),
            vec![
                f("knowledge/rust-expert.md", 24_000),
                f("knowledge/digests/rust-expert.md", 4_000),
            ],
        );
        k.standards
            .insert("rust".into(), vec![f("standards/rust.md", 2_000)]);
        k.knowledge
            .insert("terminal".into(), vec![f("knowledge/term.md", 24_000)]);
        k
    }

    fn manifest(budget: &str, domains: &str) -> Manifest {
        parse(&format!(
            r#"{{"version":1{budget},"lenses":[{{"id":"architect","domains":{domains}}}]}}"#
        ))
        .expect("parses")
    }

    fn errors(fs: &[Finding]) -> Vec<&str> {
        fs.iter()
            .filter(|f| f.severity == Severity::Error)
            .map(|f| f.message.as_str())
            .collect()
    }

    #[test]
    fn clean_manifest_has_no_errors() {
        let fs = check(&manifest("", r#"["rust"]"#), &known());
        assert!(fs.is_empty(), "{fs:?}");
    }

    #[test]
    fn unknown_lens_and_domain_are_errors() {
        let m =
            parse(r#"{"version":1,"lenses":[{"id":"nope","domains":["gpu"]}]}"#).expect("parses");
        let fs = check(&m, &known());
        let e = errors(&fs);
        assert!(e.iter().any(|m| m.contains("not in lens.json")));
        assert!(e.iter().any(|m| m.contains("not in domains.json")));
    }

    #[test]
    fn worst_case_sum_over_prompt_bytes_is_an_error() {
        let b = r#","budget":{"prompt_bytes":5000,"file_bytes":4096}"#;
        let fs = check(&manifest(b, r#"["rust"]"#), &known());
        assert!(errors(&fs)
            .iter()
            .any(|m| m.contains("can compose 6000 bytes")));
    }

    #[test]
    fn a_file_in_two_domains_counts_once() {
        let mut k = known();
        k.standards
            .insert("terminal".into(), vec![f("standards/rust.md", 2_000)]);
        k.knowledge.get_mut("terminal").expect("set").clear();
        let b = r#","budget":{"prompt_bytes":6000,"file_bytes":4096}"#;
        assert!(errors(&check(&manifest(b, r#"["rust","terminal"]"#), &k)).is_empty());
    }

    #[test]
    fn over_cap_file_without_digest_warns_and_with_digest_does_not() {
        let fs = check(&manifest("", r#"["terminal"]"#), &known());
        assert_eq!(fs.len(), 1);
        assert_eq!(fs[0].severity, Severity::Warning);
        assert!(check(&manifest("", r#"["rust"]"#), &known()).is_empty());
    }
}
