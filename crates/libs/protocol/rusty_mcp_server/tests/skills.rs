#![allow(clippy::unwrap_used)]
//! The Skills extension through the stdio loop, against the extension
//! spec's own example skill.

mod support;

use rusty_json::Value;
use rusty_mcp_proto::{ErrorCode, Resource, Skill, SkillFiles, SkillResource, Wire};
use rusty_mcp_server::{BuildError, ServedSkill, Server, SkillError, SkillFile};
use std::sync::Arc;
use support::{code, reply, result, run_with};

const V: &str = r#""io.modelcontextprotocol/protocolVersion":"2026-07-28""#;

fn req(id: i64, method: &str, params: &str) -> String {
    let sep = if params.is_empty() { "" } else { "," };
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{{{params}{sep}"_meta":{{{V}}}}}}}"#
    )
}

/// `pdf-processing` from the extension spec's example flow.
const SKILL_MD: &str = "---\nname: pdf-processing\ndescription: Extract, fill, and assemble PDF documents\n---\n\n# PDF processing\n\nChoose the matching template from `templates/`.\n";

fn frontmatter() -> Value {
    Value::from_json_str(
        r#"{"name":"pdf-processing","description":"Extract, fill, and assemble PDF documents"}"#,
    )
    .unwrap()
}

fn pdf_files() -> Vec<SkillFile> {
    vec![
        SkillFile::new("SKILL.md", SKILL_MD),
        SkillFile::new("templates/invoice.md", "# Invoice\n\nCustomer:\nAmount:\n"),
        SkillFile::new(
            "templates/purchase-order.md",
            "# Purchase order\n\nSupplier:\nItems:\n",
        ),
    ]
}

fn pdf_skill() -> ServedSkill {
    ServedSkill::new("pdf-processing", frontmatter(), pdf_files()).unwrap()
}

fn server() -> Arc<Server> {
    Arc::new(
        Server::builder("skills", "1")
            .skill(pdf_skill())
            .build()
            .unwrap(),
    )
}

#[test]
fn the_entry_matches_the_spec_example_byte_for_byte() {
    let entry = pdf_skill().entry().clone();
    let file = |path: &str, digest: &str, size: u64| SkillResource {
        uri: format!("skill://pdf-processing/{path}"),
        digest: format!("sha256:{digest}"),
        size,
    };
    assert_eq!(
        entry,
        Skill {
            uri: "skill://pdf-processing/SKILL.md".into(),
            frontmatter: frontmatter(),
            resources: SkillFiles::Listed(vec![
                file(
                    "SKILL.md",
                    "99b737495721155ece826d57521e2d66141ebdc1344a400487481ea2642ab19e",
                    151
                ),
                file(
                    "templates/invoice.md",
                    "61f4ea6d2c75fde1b4977219e7e3107d491c3c26aefb6686e84d6281c088d9ee",
                    29
                ),
                file(
                    "templates/purchase-order.md",
                    "f2ff774b1737ff3dec81c47946f9976f18a1a9f69dda0a81f22eabd95173c158",
                    35
                ),
            ]),
            meta: None,
        }
    );
}

#[test]
fn discover_declares_the_extension_and_resources() {
    let out = run_with(server(), &req(1, "server/discover", ""));
    let caps = &result(reply(&out, 1))["capabilities"];
    assert!(caps.get("resources").is_some());
    assert_eq!(
        caps["extensions"]["io.modelcontextprotocol/skills"],
        Value::object()
    );
    let bare = Arc::new(Server::builder("b", "1").build().unwrap());
    let out = run_with(bare, &req(1, "server/discover", ""));
    assert!(result(reply(&out, 1))["capabilities"]
        .get("extensions")
        .is_none());
}

#[test]
fn list_and_get_return_the_entry_and_get_refuses_unknown_uris() {
    let input = [
        req(1, "skills/list", ""),
        req(
            2,
            "skills/get",
            r#""uri":"skill://pdf-processing/SKILL.md""#,
        ),
        req(3, "skills/get", r#""uri":"skill://nope/SKILL.md""#),
        req(4, "skills/get", ""),
    ]
    .join("\n");
    let out = run_with(server(), &input);
    let entry = pdf_skill().entry().to_value();
    let list = result(reply(&out, 1));
    assert_eq!(list["skills"].get_index(0).unwrap(), &entry);
    assert_eq!(list["resultType"].as_str(), Some("complete"));
    assert!(list.get("ttlMs").is_some() && list.get("cacheScope").is_some());
    let got = result(reply(&out, 2));
    assert_eq!(got["skill"], entry);
    assert_eq!(got["resultType"].as_str(), Some("complete"));
    assert!(got.get("ttlMs").is_some() && got.get("cacheScope").is_some());
    assert_eq!(code(reply(&out, 3)), ErrorCode::INVALID_PARAMS.0);
    assert_eq!(code(reply(&out, 4)), ErrorCode::INVALID_PARAMS.0);
}

#[test]
fn a_server_without_skills_has_no_skill_methods() {
    let bare = Arc::new(Server::builder("b", "1").build().unwrap());
    let out = run_with(bare, &req(1, "skills/list", ""));
    assert_eq!(code(reply(&out, 1)), ErrorCode::METHOD_NOT_FOUND.0);
}

#[test]
fn files_read_as_resources_text_or_base64() {
    let mut files = pdf_files();
    files.push(SkillFile::new("assets/logo.bin", vec![0xff, 0x00, 0xfe]));
    let skill = ServedSkill::new("pdf-processing", frontmatter(), files).unwrap();
    let srv = Arc::new(Server::builder("s", "1").skill(skill).build().unwrap());
    let input = [
        req(
            1,
            "resources/read",
            r#""uri":"skill://pdf-processing/SKILL.md""#,
        ),
        req(
            2,
            "resources/read",
            r#""uri":"skill://pdf-processing/assets/logo.bin""#,
        ),
        req(3, "resources/list", ""),
    ]
    .join("\n");
    let out = run_with(srv, &input);
    let md = result(reply(&out, 1))["contents"]
        .get_index(0)
        .unwrap()
        .clone();
    assert_eq!(md["text"].as_str(), Some(SKILL_MD));
    assert_eq!(md["mimeType"].as_str(), Some("text/markdown"));
    let bin = result(reply(&out, 2))["contents"]
        .get_index(0)
        .unwrap()
        .clone();
    assert_eq!(bin["blob"].as_str(), Some("/wD+"));
    let listed = result(reply(&out, 3))["resources"]
        .as_array()
        .unwrap()
        .clone();
    let skill_md = listed
        .iter()
        .find(|r| r["uri"].as_str() == Some("skill://pdf-processing/SKILL.md"))
        .unwrap();
    assert_eq!(skill_md["name"].as_str(), Some("pdf-processing"));
    assert_eq!(
        skill_md["description"].as_str(),
        Some("Extract, fill, and assemble PDF documents")
    );
}

#[test]
fn nested_skill_paths_end_in_the_name() {
    let fm =
        Value::from_json_str(r#"{"name":"refunds","description":"d","license":"MIT"}"#).unwrap();
    let skill = ServedSkill::new(
        "acme/billing/refunds",
        fm.clone(),
        vec![SkillFile::new("SKILL.md", "x")],
    )
    .unwrap();
    assert_eq!(skill.entry().uri, "skill://acme/billing/refunds/SKILL.md");
    assert_eq!(skill.entry().frontmatter, fm, "frontmatter passes through");
}

#[test]
fn invalid_skills_are_refused() {
    let fm = |name: &str| {
        Value::from_json_str(&format!(r#"{{"name":"{name}","description":"d"}}"#)).unwrap()
    };
    let md = || vec![SkillFile::new("SKILL.md", "x")];
    let err = |path: &str, frontmatter: Value, files: Vec<SkillFile>| {
        ServedSkill::new(path, frontmatter, files).err().unwrap()
    };
    assert_eq!(
        err("", fm("a"), md()),
        SkillError::BadSkillPath(String::new())
    );
    assert!(matches!(
        err("x/../a", fm("a"), md()),
        SkillError::BadSkillPath(_)
    ));
    assert_eq!(
        err("a", Value::from_json_str(r#"{"name":"a"}"#).unwrap(), md()),
        SkillError::BadFrontmatter
    );
    assert!(matches!(
        err("Bad", fm("Bad"), md()),
        SkillError::BadName(_)
    ));
    assert!(matches!(
        err("x/b", fm("a"), md()),
        SkillError::NameMismatch { .. }
    ));
    assert_eq!(
        err("a", fm("a"), vec![SkillFile::new("README.md", "x")]),
        SkillError::NoSkillFile
    );
    assert!(matches!(
        err(
            "a",
            fm("a"),
            vec![
                SkillFile::new("SKILL.md", "x"),
                SkillFile::new("../etc", "x")
            ]
        ),
        SkillError::BadFilePath(_)
    ));
    assert!(matches!(
        err(
            "a",
            fm("a"),
            vec![SkillFile::new("SKILL.md", "x"), SkillFile::new("/abs", "x")]
        ),
        SkillError::BadFilePath(_)
    ));
    assert!(matches!(
        err(
            "a",
            fm("a"),
            vec![
                SkillFile::new("SKILL.md", "x"),
                SkillFile::new("SKILL.md", "y")
            ]
        ),
        SkillError::DuplicateFile(_)
    ));
    let many: Vec<SkillFile> = std::iter::once(SkillFile::new("SKILL.md", "x"))
        .chain((0..512).map(|i| SkillFile::new(format!("f{i}"), "x")))
        .collect();
    assert_eq!(err("a", fm("a"), many), SkillError::TooLarge);
}

#[test]
fn a_skill_file_that_clashes_with_a_resource_fails_build() {
    let clash = Resource::new("skill://pdf-processing/SKILL.md", "clash");
    let built = Server::builder("s", "1")
        .resource(clash, |_c, _r| Ok(Default::default()))
        .skill(pdf_skill())
        .build();
    assert!(matches!(built, Err(BuildError::DuplicateResource(_))));
}
