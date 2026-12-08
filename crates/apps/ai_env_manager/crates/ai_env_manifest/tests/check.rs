use ai_env_manifest::{check, Facts, Manifest};

const LENS: &str = r#"{"lenses":[{"id":"architect"},{"id":"adversary"}],"alien":{"id":"alien"}}"#;
const MAP: &str = r#"{
  "rust": {"knowledge": ["knowledge/rust.md", "knowledge/digests/rust.md"], "standards": ["standards/rust.md"]},
  "terminal": {"knowledge": ["knowledge/term.md"]}
}"#;

fn size(p: &str) -> Option<usize> {
    match p {
        "knowledge/rust.md" => Some(20_000),
        "knowledge/digests/rust.md" => Some(4_000),
        "standards/rust.md" => Some(2_000),
        "knowledge/term.md" => Some(9_000),
        _ => None,
    }
}

fn facts() -> Facts {
    Facts::parse(LENS, MAP, size).expect("facts")
}

fn manifest(text: &str) -> Manifest {
    Manifest::parse(text).expect("manifest")
}

const GOOD: &str = r#"{"version":1,"lenses":[{"id":"architect","domains":["rust"]},{"id":"alien","domains":["rust","terminal"]}]}"#;

#[test]
fn a_good_manifest_passes_with_a_warning_for_the_undigested_file() {
    let r = check(&manifest(GOOD), Some(&facts()));
    assert!(r.ok(), "{:?}", r.errors);
    assert_eq!(r.warnings.len(), 1);
    assert!(r.warnings[0].contains("knowledge/term.md"));
}

#[test]
fn unknown_names_are_errors() {
    let m = manifest(r#"{"version":1,"lenses":[{"id":"nope","domains":["rust","gpu"]}]}"#);
    let r = check(&m, Some(&facts()));
    assert_eq!(r.errors.len(), 2, "{:?}", r.errors);
}

#[test]
fn budget_rules() {
    for b in [
        r#"{"file_bytes":0}"#,
        r#"{"prompt_bytes":100,"file_bytes":200}"#,
    ] {
        let m = manifest(&format!(
            r#"{{"version":1,"budget":{b},"lenses":[{{"id":"architect","domains":["rust"]}}]}}"#
        ));
        assert!(!check(&m, None).ok(), "{b}");
    }
}

#[test]
fn worst_case_over_prompt_bytes_is_an_error() {
    // Digest 4000 and standards 2000 fit file_bytes; the 20000-byte full file does not count.
    let m = manifest(
        r#"{"version":1,"budget":{"prompt_bytes":5000,"file_bytes":4000},"lenses":[{"id":"architect","domains":["rust"]}]}"#,
    );
    let r = check(&m, Some(&facts()));
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert!(r.errors[0].contains("6079"), "{:?}", r.errors);
}

#[test]
fn without_facts_only_the_budget_is_checked() {
    let m = manifest(r#"{"version":1,"lenses":[{"id":"nope","domains":["gpu"]}]}"#);
    assert!(check(&m, None).ok());
}

#[test]
fn parse_rejects_bad_shapes() {
    for bad in [
        "[]",
        r#"{"lenses":[{"id":"a","domains":["x"]}]}"#,
        r#"{"version":2,"lenses":[{"id":"a","domains":["x"]}]}"#,
        r#"{"version":1,"extra":1,"lenses":[{"id":"a","domains":["x"]}]}"#,
        r#"{"version":1,"lenses":[]}"#,
        r#"{"version":1,"lenses":[{"id":"a","domains":[]}]}"#,
        r#"{"version":1,"lenses":[{"id":"a","domains":["1","2","3","4","5","6","7","8","9"]}]}"#,
        r#"{"version":1,"lenses":[{"id":"a","domains":["x","x"]}]}"#,
        r#"{"version":1,"lenses":[{"id":"a","domains":["x"],"tools":["t"]}]}"#,
        r#"{"version":1,"lenses":[{"id":"a","domains":["x"]},{"id":"a","domains":["y"]}]}"#,
        r#"{"version":1,"budget":{"prompt_bytes":"big"},"lenses":[{"id":"a","domains":["x"]}]}"#,
    ] {
        assert!(Manifest::parse(bad).is_err(), "{bad}");
    }
    let huge = format!(r#"{{"version":1,"pad":"{}"}}"#, "x".repeat(70_000));
    assert!(Manifest::parse(&huge).is_err());
}

#[test]
fn an_unlisted_lens_may_load_no_domain() {
    let m = manifest(GOOD);
    assert_eq!(m.domains_for("architect").len(), 1);
    assert!(m.domains_for("research").is_empty());
}

#[test]
fn facts_reject_missing_files_and_escaping_paths() {
    assert!(Facts::parse(LENS, r#"{"x":{"knowledge":["knowledge/gone.md"]}}"#, size).is_err());
    assert!(Facts::parse(LENS, r#"{"x":{"knowledge":["../etc/passwd"]}}"#, size).is_err());
    assert!(Facts::parse(LENS, r#"{"x":{"other":[]}}"#, size).is_err());
}

#[test]
fn a_path_in_both_sections_counts_twice() {
    let f = Facts::parse(
        LENS,
        r#"{"x":{"knowledge":["standards/rust.md"],"standards":["standards/rust.md"]}}"#,
        size,
    )
    .expect("facts");
    // 2000 bytes once per section, with headings: 4071 composed bytes.
    let m = manifest(
        r#"{"version":1,"budget":{"prompt_bytes":3000,"file_bytes":2000},"lenses":[{"id":"architect","domains":["x"]}]}"#,
    );
    let r = check(&m, Some(&f));
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert!(r.errors[0].contains("4071"), "{:?}", r.errors);
}

/// `architect` over `rust`: digest 4000 bytes (path 25), standards 2000 (path 17).
/// Knowledge: 13 + (25 + 4 + 4000 + 1) = 4043. Standards: 13 + (17 + 4 + 2000 + 1) = 2035.
/// One leading byte: 6079. With a 500-byte `DOMAIN.md`: 11 + 501 more = 6591.
fn arch(prompt: usize, pack: Option<usize>) -> ai_env_manifest::Report {
    let m = manifest(&format!(
        r#"{{"version":1,"budget":{{"prompt_bytes":{prompt},"file_bytes":4000}},"lenses":[{{"id":"architect","domains":["rust"]}}]}}"#
    ));
    let mut f = facts();
    f.pack_bytes = pack;
    check(&m, Some(&f))
}

#[test]
fn the_composed_total_is_exact_at_the_limit_and_one_byte_over() {
    // Raw payloads are 6000 bytes; headings, paths and the lead byte add 79.
    assert!(arch(6079, None).ok());
    assert!(!arch(6078, None).ok());
    assert!(arch(6591, Some(500)).ok());
    assert!(!arch(6590, Some(500)).ok());
}

#[test]
fn a_domain_pack_over_file_bytes_is_not_counted_and_warns() {
    let r = arch(6079, Some(5000));
    assert!(r.ok(), "{:?}", r.errors);
    assert!(r.warnings.iter().any(|w| w.contains("DOMAIN.md")));
}
