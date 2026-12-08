//! The Factory catalog adapter for lens composition (#723): reads the
//! domain map, every file it names, and the target repo's `DOMAIN.md`,
//! once at open, so a bad catalog fails before any call. Composing is then
//! the pure [`orch_lens::compose`] over what was read.
//!
//! Every read is confined through [`rusty_confined_fs::open_for_read`]:
//! the path is opened beneath its root (the Factory directory, or the
//! target repo for `DOMAIN.md`) without following a symlink anywhere below
//! it, and the opened handle must be a regular file, so no check can be
//! raced between test and use. Each file is read only up to its byte cap;
//! a larger file is not loaded but marked [`Text::OverCap`], so it is
//! dropped and reported only when a question selects it. The map itself
//! must fit its cap. A missing root reads as if every file under it were
//! missing. Any other failure (permissions, a symlink, not UTF-8, a bad
//! map) fails open.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;

use super::port::{self as manifest, ManifestSource};
use ai_env_manifest::{check, Facts, FileFact, Manifest, Pack};
use orch_lens::compose::{self, Composed, DomainMap, Limits, Plan, Selection, Text};

/// The domain map's file name, at the catalog root.
pub const MAP: &str = "domains.json";
/// The domain pack's file name, at the target repo root.
pub const DOMAIN_PACK: &str = "DOMAIN.md";
/// The most bytes read from the domain map.
pub const MAP_BYTES: usize = 64 * 1024;

/// A loaded catalog: the map, the files it names, and the domain pack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    map: DomainMap,
    texts: BTreeMap<String, Text>,
    domain_pack: Option<Text>,
    limits: Limits,
    /// The target repo's LEL manifest, when it has one (#723).
    manifest: Option<Manifest>,
    /// Manifest warnings, for the caller's log.
    warnings: Vec<String>,
}

/// One composed lens prompt, with what selected it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub composed: Composed,
    /// The prefix cache key: equal selections give equal bytes.
    pub selection: Selection,
    /// Claim domains the map does not know.
    pub unknown: BTreeSet<String>,
}

impl Catalog {
    /// Read `factory/domains.json` and the files it names, and
    /// `repo/DOMAIN.md`. Either file may be absent: no map selects
    /// nothing, and no pack composes no project section.
    pub fn open(factory: &Path, repo: &Path, limits: Limits) -> Result<Self, String> {
        Self::open_checked(factory, repo, limits, None, &BTreeSet::new())
    }

    /// As [`Catalog::open`], with the target repo's manifest from `source`.
    /// A manifest sets the limits from its budget and is checked against
    /// this catalog and `lenses` (the lens ids in `lens.json`), by the same
    /// check as `aienv manifest check`. Any error fails the open, so no
    /// lens is composed from a manifest that does not hold (fail closed).
    pub fn open_with_manifest(
        factory: &Path,
        repo: &Path,
        source: &dyn ManifestSource,
        lenses: &BTreeSet<String>,
    ) -> Result<Self, String> {
        let manifest = source.load()?;
        let limits = manifest
            .as_ref()
            .map_or_else(Limits::default, manifest::limits);
        Self::open_checked(factory, repo, limits, manifest, lenses)
    }

    fn open_checked(
        factory: &Path,
        repo: &Path,
        limits: Limits,
        manifest: Option<Manifest>,
        lenses: &BTreeSet<String>,
    ) -> Result<Self, String> {
        let shown = factory.join(MAP);
        let map = match read(factory, MAP, MAP_BYTES, Need::Optional)? {
            Some(Text::Loaded(text)) => {
                compose::parse_map(&text).map_err(|e| format!("{}: {e}", shown.display()))?
            }
            Some(Text::OverCap) => {
                return Err(format!(
                    "{}: over the {MAP_BYTES}-byte cap",
                    shown.display()
                ))
            }
            None => DomainMap::new(),
        };
        let texts = read_all(factory, &map, limits.file_bytes)?;
        let domain_pack = read(repo, DOMAIN_PACK, limits.file_bytes, Need::Optional)?;
        let warnings = match &manifest {
            None => Vec::new(),
            Some(m) => verify(m, &map, &texts, domain_pack.as_ref(), lenses, repo)?,
        };
        Ok(Self {
            map,
            texts,
            domain_pack,
            limits,
            manifest,
            warnings,
        })
    }

    /// Manifest warnings found at open (none without a manifest).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The claim `domains` `lens` may load: all of them without a manifest.
    fn allowed(&self, lens: &str, domains: &[String]) -> Vec<String> {
        manifest::allowed(self.manifest.as_ref(), lens, domains)
    }

    /// Compose `lens_prompt` for a question touching `domains`, for no
    /// particular lens: with a manifest, that is a lens it does not list.
    pub fn build(&self, lens_prompt: &str, domains: &[String]) -> Result<Built, String> {
        self.build_for("", lens_prompt, domains)
    }

    /// As [`Catalog::build`] for `lens`, limited to the domains its manifest
    /// entry allows.
    pub fn build_for(
        &self,
        lens: &str,
        lens_prompt: &str,
        domains: &[String],
    ) -> Result<Built, String> {
        let (selection, unknown) = compose::select(&self.map, &self.allowed(lens, domains));
        let composed = compose::compose(
            lens_prompt,
            self.domain_pack.as_ref(),
            &selection,
            &self.texts,
            self.limits,
        )
        .map_err(|e| e.to_string())?;
        Ok(Built {
            composed,
            selection,
            unknown,
        })
    }

    /// The unrendered composition for `domains` ([`compose::Plan`]), so a
    /// caller can fit each provider's window without cutting the card and
    /// render only the prefix it picks.
    pub fn plan(&self, lens_prompt: &str, domains: &[String]) -> Result<Plan, String> {
        self.plan_for("", lens_prompt, domains)
    }

    /// As [`Catalog::plan`] for `lens`, limited to the domains its manifest
    /// entry allows.
    pub fn plan_for(
        &self,
        lens: &str,
        lens_prompt: &str,
        domains: &[String],
    ) -> Result<Plan, String> {
        let (selection, _) = compose::select(&self.map, &self.allowed(lens, domains));
        Plan::new(
            lens_prompt,
            self.domain_pack.as_ref(),
            &selection,
            &self.texts,
            self.limits,
        )
        .map_err(|e| e.to_string())
    }
}

/// Run the shared check over what was just read. Errors fail the open.
fn verify(
    m: &Manifest,
    map: &DomainMap,
    texts: &BTreeMap<String, Text>,
    domain_pack: Option<&Text>,
    lenses: &BTreeSet<String>,
    repo: &Path,
) -> Result<Vec<String>, String> {
    let sized = |t: &Text| match t {
        Text::Loaded(t) => t.len(),
        Text::OverCap => m.budget.file_bytes.saturating_add(1), // over the read cap
    };
    let size = |p: &String| {
        texts
            .get(p)
            .map_or(m.budget.file_bytes.saturating_add(1), sized)
    };
    let files = |paths: &[String]| {
        paths
            .iter()
            .map(|p| FileFact {
                path: p.clone(),
                bytes: size(p),
            })
            .collect()
    };
    let facts = Facts {
        lenses: lenses.clone(),
        domains: map
            .iter()
            .map(|(d, p)| {
                let pack = Pack {
                    knowledge: files(&p.knowledge),
                    standards: files(&p.standards),
                };
                (d.clone(), pack)
            })
            .collect(),
        pack_bytes: domain_pack.map(sized),
    };
    let shown = repo.join(ai_env_manifest::FILE);
    let report = check(m, Some(&facts));
    if !report.ok() {
        return Err(format!("{}: {}", shown.display(), report.errors.join("; ")));
    }
    Ok(report
        .warnings
        .into_iter()
        .map(|w| format!("{}: {w}", shown.display()))
        .collect())
}

fn read_all(factory: &Path, map: &DomainMap, cap: usize) -> Result<BTreeMap<String, Text>, String> {
    let paths: BTreeSet<&String> = map
        .values()
        .flat_map(|p| p.knowledge.iter().chain(&p.standards))
        .collect();
    let mut texts = BTreeMap::new();
    for rel in paths {
        if let Some(text) = read(factory, rel, cap, Need::Required)? {
            texts.insert(rel.clone(), text);
        }
    }
    Ok(texts)
}

/// Whether a missing file is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Need {
    Optional,
    Required,
}

/// Read `root/rel` if it is a regular file reached without a symlink
/// below `root`: its UTF-8 text, or [`Text::OverCap`] past `cap` bytes. A
/// missing file, or a missing root, is `None` when `need` allows it.
pub(super) fn read(root: &Path, rel: &str, cap: usize, need: Need) -> Result<Option<Text>, String> {
    let shown = root.join(rel);
    let shown = shown.display();
    let file = match rusty_confined_fs::open_for_read(root, Path::new(rel)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && need == Need::Optional => {
            return Ok(None)
        }
        Err(e) => return Err(format!("cannot open {shown}: {e}")),
    };
    let mut bytes = Vec::new();
    file.take((cap as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read {shown}: {e}"))?;
    if bytes.len() > cap {
        return Ok(Some(Text::OverCap));
    }
    String::from_utf8(bytes)
        .map(|t| Some(Text::Loaded(t)))
        .map_err(|_| format!("{shown}: not UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orch-catalog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, text).expect("write");
    }

    fn factory(name: &str) -> PathBuf {
        let f = scratch(name);
        write(
            &f,
            MAP,
            r#"{"rust": {"knowledge": ["knowledge/rust.md"], "standards": ["standards/rust.md"]},
                "terminal": {"knowledge": ["knowledge/terminal.md"]}}"#,
        );
        write(&f, "knowledge/rust.md", "Ownership first.");
        write(&f, "standards/rust.md", "MUST: no unwrap.");
        write(&f, "knowledge/terminal.md", "VT is a state machine.");
        f
    }

    fn doms(d: &[&str]) -> Vec<String> {
        d.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn two_domains_build_two_contexts_from_one_catalog() {
        let f = factory("two");
        let repo = scratch("two-repo");
        write(&repo, DOMAIN_PACK, "Dedup 20 TB.");
        let c = Catalog::open(&f, &repo, Limits::default()).expect("opens");
        let rust = c.build("find faults", &doms(&["rust"])).expect("builds");
        let term = c
            .build("find faults", &doms(&["terminal", "gui"]))
            .expect("builds");
        assert_ne!(rust.composed.prompt, term.composed.prompt);
        assert_ne!(rust.selection, term.selection);
        assert!(rust.composed.prompt.contains("# Project\nDedup 20 TB.\n"));
        assert!(term.composed.prompt.contains("VT is a state machine."));
        assert_eq!(term.unknown, BTreeSet::from(["gui".to_owned()]));
    }

    #[test]
    fn an_empty_catalog_and_repo_leave_the_prompt_flat() {
        let c = Catalog::open(&scratch("empty"), &scratch("empty-repo"), Limits::default())
            .expect("opens");
        let b = c.build("find faults", &doms(&["rust"])).expect("builds");
        assert_eq!(b.composed.prompt, "find faults");
    }

    #[test]
    fn a_file_the_map_names_must_exist_at_open() {
        let f = factory("missing");
        std::fs::remove_file(f.join("standards/rust.md")).expect("rm");
        let err = Catalog::open(&f, &scratch("missing-repo"), Limits::default()).unwrap_err();
        assert!(err.contains("standards/rust.md"), "{err}");
    }

    #[test]
    fn an_oversized_file_is_dropped_only_when_selected() {
        let f = factory("big");
        write(
            &f,
            "standards/rust.md",
            "MUST: a standard well over the cap.",
        );
        let repo = scratch("big-repo");
        write(&repo, DOMAIN_PACK, "A domain digest well over the cap.");
        let limits = Limits {
            file_bytes: 24,
            ..Limits::default()
        };
        let c = Catalog::open(&f, &repo, limits).expect("over-cap files do not fail open");
        let term = c
            .build("find faults", &doms(&["terminal"]))
            .expect("builds");
        assert_eq!(term.composed.dropped, vec![DOMAIN_PACK.to_owned()]);
        assert_eq!(
            term.composed.prompt,
            "find faults\n\n# Knowledge\n## knowledge/terminal.md\nVT is a state machine.\n"
        );
        let rust = c.build("find faults", &doms(&["rust"])).expect("builds");
        assert_eq!(
            rust.composed.dropped,
            vec![DOMAIN_PACK.to_owned(), "standards/rust.md".to_owned()]
        );
        assert!(rust.composed.prompt.contains("Ownership first."));
        assert!(!rust.composed.prompt.contains("MUST"));
    }

    #[test]
    fn an_oversized_map_fails_open() {
        let f = scratch("big-map");
        write(
            &f,
            MAP,
            &format!("{{\"pad\": \"{}\"}}", "x".repeat(MAP_BYTES)),
        );
        let err = Catalog::open(&f, &scratch("big-map-repo"), Limits::default()).unwrap_err();
        assert!(err.contains(MAP) && err.contains("cap"), "{err}");
    }

    #[test]
    fn a_directory_is_not_a_regular_file() {
        let f = factory("dir");
        std::fs::remove_file(f.join("standards/rust.md")).expect("rm");
        std::fs::create_dir_all(f.join("standards/rust.md")).expect("dir");
        // Refused at open on every platform; Windows says so while opening
        // ("Access is denied"), others when checking the opened handle.
        let refused = |err: &str, rel: &str| {
            assert!(err.contains(rel) && err.contains("cannot open"), "{err}");
            #[cfg(unix)]
            assert!(err.contains("not a regular file"), "{err}");
        };
        let err = Catalog::open(&f, &scratch("dir-repo"), Limits::default()).unwrap_err();
        refused(&err, "standards/rust.md");
        let repo = scratch("dir-pack");
        std::fs::create_dir_all(repo.join(DOMAIN_PACK)).expect("dir");
        let err = Catalog::open(&scratch("dir-empty"), &repo, Limits::default()).unwrap_err();
        refused(&err, DOMAIN_PACK);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_refused_for_every_input() {
        use std::os::unix::fs::symlink;
        let outside = scratch("link-outside");
        write(&outside, "secret.md", "not for lenses");
        write(&outside, "rust.md", "outside");
        write(&outside, MAP, "{}");
        let refused = |err: &str, rel: &str| {
            assert!(err.contains(rel) && err.contains("cannot open"), "{err}");
        };
        // A named file that is a symlink out of the catalog.
        let f = factory("link-file");
        std::fs::remove_file(f.join("standards/rust.md")).expect("rm");
        symlink(outside.join("secret.md"), f.join("standards/rust.md")).expect("link");
        let err = Catalog::open(&f, &scratch("link-repo"), Limits::default()).unwrap_err();
        refused(&err, "standards/rust.md");
        // A symlinked parent directory: the file under it is regular.
        let f = factory("link-dir");
        std::fs::remove_dir_all(f.join("standards")).expect("rm");
        symlink(&outside, f.join("standards")).expect("link");
        let err = Catalog::open(&f, &scratch("link-dir-repo"), Limits::default()).unwrap_err();
        refused(&err, "standards/rust.md");
        // The map and the domain pack.
        let f = scratch("link-map");
        symlink(outside.join(MAP), f.join(MAP)).expect("link");
        let err = Catalog::open(&f, &scratch("link-map-repo"), Limits::default()).unwrap_err();
        refused(&err, MAP);
        let repo = scratch("link-pack");
        symlink(outside.join("secret.md"), repo.join(DOMAIN_PACK)).expect("link");
        let err = Catalog::open(&scratch("link-pack-f"), &repo, Limits::default()).unwrap_err();
        refused(&err, DOMAIN_PACK);
    }

    #[test]
    fn a_missing_root_reads_as_absent_files() {
        let gone = scratch("gone").join("nowhere");
        let repo = scratch("gone-repo");
        write(&repo, DOMAIN_PACK, "Dedup 20 TB.");
        let c = Catalog::open(&gone, &repo, Limits::default()).expect("no factory is no map");
        let b = c.build("find faults", &doms(&["rust"])).expect("builds");
        assert_eq!(
            b.composed.prompt,
            "find faults\n\n# Project\nDedup 20 TB.\n"
        );
        let c = Catalog::open(&factory("gone-f"), &gone, Limits::default())
            .expect("no repo is no pack");
        let b = c.build("find faults", &doms(&["rust"])).expect("builds");
        assert!(!b.composed.prompt.contains("# Project"));
        assert!(b.composed.prompt.contains("MUST: no unwrap."));
    }

    #[test]
    fn a_bad_map_names_its_file() {
        let f = scratch("bad");
        write(&f, MAP, r#"{"rust": {"knowledge": ["../x.md"]}}"#);
        let err = Catalog::open(&f, &scratch("bad-repo"), Limits::default()).unwrap_err();
        assert!(
            err.contains(MAP) && err.contains("inside the catalog"),
            "{err}"
        );
    }

    struct Fixed(Result<Option<Manifest>, String>);

    impl ManifestSource for Fixed {
        fn load(&self) -> Result<Option<Manifest>, String> {
            self.0.clone()
        }
    }

    fn manifest(text: &str) -> Fixed {
        Fixed(Ok(Some(Manifest::parse(text).expect("parses"))))
    }

    fn lenses() -> BTreeSet<String> {
        ["architect", "research"].map(str::to_owned).into()
    }

    const ARCH_RUST: &str = r#"{"version":1,"lenses":[{"id":"architect","domains":["rust"]}]}"#;

    #[test]
    fn a_manifest_limits_each_lens_to_its_domains() {
        let f = factory("m-limits");
        let repo = scratch("m-limits-repo");
        let c =
            Catalog::open_with_manifest(&f, &repo, &manifest(ARCH_RUST), &lenses()).expect("opens");
        let both = doms(&["rust", "terminal"]);
        let arch = c
            .build_for("architect", "find faults", &both)
            .expect("builds");
        assert!(arch.composed.prompt.contains("Ownership first."));
        assert!(!arch.composed.prompt.contains("VT is a state machine."));
        // Not listed: the prompt alone, no knowledge, no standards.
        let other = c
            .build_for("research", "find faults", &both)
            .expect("builds");
        assert!(!other.composed.prompt.contains("Ownership first."));
        assert!(!other.composed.prompt.contains("no unwrap"));
    }

    #[test]
    fn no_manifest_keeps_every_lens_loading_everything() {
        let f = factory("m-none");
        let repo = scratch("m-none-repo");
        let c = Catalog::open_with_manifest(&f, &repo, &Fixed(Ok(None)), &lenses()).expect("opens");
        let b = c
            .build_for("research", "p", &doms(&["rust", "terminal"]))
            .expect("builds");
        assert!(
            b.composed.prompt.contains("Ownership first.") && b.composed.prompt.contains("VT is")
        );
    }

    #[test]
    fn a_manifest_that_fails_the_check_fails_the_open() {
        let f = factory("m-bad");
        let repo = scratch("m-bad-repo");
        for text in [
            r#"{"version":1,"lenses":[{"id":"ghost","domains":["rust"]}]}"#,
            r#"{"version":1,"lenses":[{"id":"architect","domains":["gpu"]}]}"#,
            r#"{"version":1,"budget":{"prompt_bytes":10,"file_bytes":20},"lenses":[{"id":"architect","domains":["rust"]}]}"#,
        ] {
            let err =
                Catalog::open_with_manifest(&f, &repo, &manifest(text), &lenses()).unwrap_err();
            assert!(err.contains("lel.manifest.json"), "{err}");
        }
    }

    #[test]
    fn an_unreadable_manifest_fails_the_open() {
        let (f, repo) = (factory("m-err"), scratch("m-err-repo"));
        let src = Fixed(Err("lel.manifest.json: not JSON".to_owned()));
        assert!(Catalog::open_with_manifest(&f, &repo, &src, &lenses()).is_err());
    }

    #[test]
    fn the_manifest_budget_sets_the_limits_and_undigested_files_warn() {
        let f = factory("m-budget");
        let repo = scratch("m-budget-repo");
        let text = r#"{"version":1,"budget":{"prompt_bytes":200,"file_bytes":20},
                       "lenses":[{"id":"architect","domains":["rust","terminal"]}]}"#;
        let c = Catalog::open_with_manifest(&f, &repo, &manifest(text), &lenses()).expect("opens");
        // knowledge/rust.md is 16 bytes, terminal.md 22 (over 20): warned, no digest.
        assert_eq!(c.warnings().len(), 1, "{:?}", c.warnings());
        assert!(c.warnings()[0].contains("knowledge/terminal.md"));
    }

    #[test]
    fn an_enormous_budget_does_not_overflow_the_read_cap() {
        let (f, repo) = (factory("m-huge"), scratch("m-huge-repo"));
        write(&repo, DOMAIN_PACK, "Dedup 20 TB.");
        let max = u64::MAX;
        let text = format!(
            r#"{{"version":1,"budget":{{"prompt_bytes":{max},"file_bytes":{max}}},
                "lenses":[{{"id":"architect","domains":["rust"]}}]}}"#
        );
        let c = Catalog::open_with_manifest(&f, &repo, &manifest(&text), &lenses()).expect("opens");
        let b = c
            .build_for("architect", "p", &doms(&["rust"]))
            .expect("builds");
        assert!(b.composed.prompt.contains("Ownership first."));
        assert!(b.composed.prompt.contains("Dedup 20 TB."));
    }

    /// The same numbers as the CLI test `manifest_check_counts_headings_and_the_domain_pack`:
    /// a 100-byte knowledge file (path 17) composes to 13 + (17 + 4 + 100 + 1) + 1 lead =
    /// 136 bytes beyond the lens prompt, and a 50-byte `DOMAIN.md` adds 11 + 51 = 62.
    /// At the limit nothing is dropped; one byte under, the open is refused.
    #[test]
    fn the_runtime_check_agrees_with_the_composer_at_the_exact_limit() {
        for (pack, limit) in [(false, 136), (true, 198)] {
            let f = scratch(&format!("m-exact-{limit}"));
            write(&f, MAP, r#"{"rust": {"knowledge": ["knowledge/rust.md"]}}"#);
            write(&f, "knowledge/rust.md", &"k".repeat(100));
            let repo = scratch(&format!("m-exact-repo-{limit}"));
            if pack {
                write(&repo, DOMAIN_PACK, &"d".repeat(50));
            }
            let text = |prompt: usize| {
                format!(
                    r#"{{"version":1,"budget":{{"prompt_bytes":{prompt},"file_bytes":100}},
                        "lenses":[{{"id":"architect","domains":["rust"]}}]}}"#
                )
            };
            let c = Catalog::open_with_manifest(&f, &repo, &manifest(&text(limit)), &lenses())
                .expect("fits exactly");
            let b = c
                .build_for("architect", "p", &doms(&["rust"]))
                .expect("builds");
            assert!(b.composed.dropped.is_empty(), "{:?}", b.composed.dropped);
            assert_eq!(
                b.composed.prompt.len() - 1,
                limit,
                "the model matches the renderer"
            );
            let err =
                Catalog::open_with_manifest(&f, &repo, &manifest(&text(limit - 1)), &lenses())
                    .unwrap_err();
            assert!(err.contains("composed bytes"), "{err}");
        }
    }
}
