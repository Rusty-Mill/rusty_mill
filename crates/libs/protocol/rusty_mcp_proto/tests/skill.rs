#![allow(clippy::unwrap_used)]
//! The Skills extension's wire types.

use rusty_json::Value;
use rusty_mcp_proto::skill::{is_valid_name, skill_path};
use rusty_mcp_proto::{GetSkillResult, ListSkillsResult, Skill, SkillFiles, Wire};

fn json(text: &str) -> Value {
    Value::from_json_str(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// The `skills/list` example of the extension spec.
const LIST: &str = r#"{"resultType":"complete","skills":[
  {"uri":"skill://git-workflow/SKILL.md",
   "frontmatter":{"name":"git-workflow","description":"Follow this team's Git conventions for branching and commits"},
   "resources":[{"uri":"skill://git-workflow/SKILL.md","digest":"sha256:b95a384300adeea2d902f7d19cd7c04b378ef58e09759107b9c7db4dcacbaa25","size":190}]},
  {"uri":"skill://acme/billing/refunds/SKILL.md",
   "frontmatter":{"name":"refunds","description":"Process customer refund requests per company policy","license":"Apache-2.0"},
   "resources":[
     {"uri":"skill://acme/billing/refunds/SKILL.md","digest":"sha256:ae7bc7e45f44a6381977ef1f772cbad6e38d8ec78903ea7b87abb373815a8f89","size":175},
     {"uri":"skill://acme/billing/refunds/examples/email.md","digest":"sha256:a724fa5ed3b9e39c0e731fe1f0e866eb46d23969af25ecf0d5f41982e3e36bea","size":58}]},
  {"uri":"skill://reports/daily/SKILL.md",
   "frontmatter":{"name":"daily","description":"Assemble today's operational report from live data"},
   "resources":"dynamic"}],
 "ttlMs":300000,"cacheScope":"public"}"#;

#[test]
fn the_spec_listing_round_trips() {
    let v = json(LIST);
    let list = ListSkillsResult::from_value(&v).unwrap();
    assert_eq!(list.skills.len(), 3);
    assert_eq!(list.skills[1].name(), Some("refunds"));
    assert_eq!(
        list.skills[1]
            .frontmatter
            .get("license")
            .and_then(Value::as_str),
        Some("Apache-2.0"),
        "unknown frontmatter passes through"
    );
    assert!(
        matches!(&list.skills[1].resources, SkillFiles::Listed(f) if f.len() == 2 && f[1].size == 58)
    );
    assert_eq!(list.skills[2].resources, SkillFiles::Dynamic);
    assert_eq!(list.paging.ttl_ms, Some(300_000));
    assert_eq!(list.to_value(), v);
}

#[test]
fn get_result_round_trips() {
    let v = json(
        r#"{"resultType":"complete","ttlMs":0,"cacheScope":"public","skill":{"uri":"skill://a/SKILL.md","frontmatter":{"name":"a","description":"d"},"resources":"dynamic"}}"#,
    );
    let got = GetSkillResult::from_value(&v).unwrap();
    assert_eq!(got.skill.uri, "skill://a/SKILL.md");
    assert_eq!(got.to_value(), v);
}

#[test]
fn an_entry_without_resources_or_required_frontmatter_is_refused() {
    for bad in [
        r#"{"uri":"skill://a/SKILL.md","frontmatter":{"name":"a","description":"d"}}"#,
        r#"{"uri":"skill://a/SKILL.md","frontmatter":{"name":"a","description":"d"},"resources":"static"}"#,
        r#"{"uri":"skill://a/SKILL.md","frontmatter":{"name":"a"},"resources":"dynamic"}"#,
        r#"{"uri":"skill://a/SKILL.md","frontmatter":"name: a","resources":"dynamic"}"#,
        r#"{"uri":"skill://a/SKILL.md","frontmatter":{"name":"a","description":"d"},"resources":[{"uri":"x","digest":"sha256:0","size":-1}]}"#,
    ] {
        assert!(Skill::from_value(&json(bad)).is_err(), "{bad}");
    }
}

#[test]
fn skill_paths_and_names() {
    assert_eq!(
        skill_path("skill://git-workflow/SKILL.md"),
        Some("git-workflow")
    );
    assert_eq!(
        skill_path("skill://acme/billing/refunds/SKILL.md"),
        Some("acme/billing/refunds")
    );
    assert_eq!(
        skill_path("github://o/r/skills/x/SKILL.md"),
        Some("o/r/skills/x")
    );
    for bad in [
        "skill://SKILL.md",
        "skill:///SKILL.md",
        "skill://a/README.md",
        "a/SKILL.md",
        "skill://aSKILL.md",
    ] {
        assert_eq!(skill_path(bad), None, "{bad}");
    }
    for ok in ["a", "git-workflow", "pdf2text", &"x".repeat(64)] {
        assert!(is_valid_name(ok), "{ok}");
    }
    for bad in [
        "",
        "-a",
        "a-",
        "a--b",
        "Upper",
        "under_score",
        "dot.ted",
        &"x".repeat(65),
    ] {
        assert!(!is_valid_name(bad), "{bad}");
    }
}
