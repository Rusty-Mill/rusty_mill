#![allow(clippy::unwrap_used)]
//! `x-mcp-header`: reading annotations and matching header values.

use rusty_json::Value;
use rusty_mcp_proto::header::{base64_payload, is_plain_header_value};
use rusty_mcp_proto::{header_params, HeaderParam};

fn json(text: &str) -> Value {
    Value::from_json_str(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

fn params(schema: &str) -> Vec<HeaderParam> {
    header_params(&json(schema)).unwrap_or_else(|e| panic!("{schema}: {e}"))
}

fn rejected(schema: &str) -> bool {
    header_params(&json(schema)).is_err()
}

#[test]
fn finds_top_level_and_nested_annotations() {
    let found = params(
        r#"{"type":"object","properties":{
            "region":{"type":"string","x-mcp-header":"Region"},
            "query":{"type":"string"},
            "opts":{"type":"object","properties":{
                "shard":{"type":"integer","x-mcp-header":"Shard"}}}}}"#,
    );
    assert_eq!(found.len(), 2);
    let region = found.iter().find(|p| p.name == "Region").unwrap();
    assert_eq!(region.path, ["region"]);
    assert_eq!(region.header_name(), "Mcp-Param-Region");
    let shard = found.iter().find(|p| p.name == "Shard").unwrap();
    assert_eq!(shard.path, ["opts", "shard"]);
}

#[test]
fn a_schema_without_annotations_has_none() {
    assert!(params(r#"{"type":"object","properties":{"a":{"type":"string"}}}"#).is_empty());
    assert!(params(r#"{"type":"object"}"#).is_empty());
}

#[test]
fn rejects_each_broken_constraint() {
    let prop = |p: &str| format!(r#"{{"type":"object","properties":{{"a":{p}}}}}"#);
    for bad in [
        r#"{"type":"string","x-mcp-header":""}"#,
        r#"{"type":"string","x-mcp-header":"Has Space"}"#,
        r#"{"type":"string","x-mcp-header":"Bad\r\nName"}"#,
        r#"{"type":"string","x-mcp-header":7}"#,
        r#"{"type":"number","x-mcp-header":"N"}"#,
        r#"{"type":"object","x-mcp-header":"O"}"#,
        r#"{"x-mcp-header":"Untyped"}"#,
    ] {
        assert!(rejected(&prop(bad)), "{bad}");
    }
    // Case-insensitively unique.
    assert!(rejected(
        r#"{"type":"object","properties":{
            "a":{"type":"string","x-mcp-header":"Region"},
            "b":{"type":"string","x-mcp-header":"REGION"}}}"#
    ));
    // On the root itself.
    assert!(rejected(r#"{"type":"string","x-mcp-header":"Root"}"#));
}

#[test]
fn rejects_annotations_not_reached_through_properties_alone() {
    for bad in [
        r#"{"type":"object","properties":{"xs":{"type":"array","items":{"type":"string","x-mcp-header":"X"}}}}"#,
        r#"{"type":"object","oneOf":[{"properties":{"a":{"type":"string","x-mcp-header":"A"}}}]}"#,
        r#"{"type":"object","properties":{"a":{"allOf":[{"type":"string","x-mcp-header":"A"}]}}}"#,
        r#"{"type":"object","if":{"properties":{"a":{"type":"string","x-mcp-header":"A"}}}}"#,
        r#"{"type":"object","$defs":{"d":{"properties":{"a":{"type":"string","x-mcp-header":"A"}}}}}"#,
    ] {
        assert!(rejected(bad), "{bad}");
    }
}

#[test]
fn schema_map_keys_are_names_not_annotations() {
    for schema in [
        r#"{"type":"object","patternProperties":{"x-mcp-header":{"type":"string"}}}"#,
        r#"{"type":"object","$defs":{"x-mcp-header":{"type":"string"}}}"#,
        r#"{"type":"object","definitions":{"x-mcp-header":{"type":"string"}}}"#,
        r#"{"type":"object","dependentSchemas":{"x-mcp-header":{"required":["a"]}}}"#,
        r#"{"type":"object","properties":{"x-mcp-header":{"type":"string"}}}"#,
        r#"{"type":"object","dependentRequired":{"x-mcp-header":["other"]}}"#,
        r#"{"type":"object","dependencies":{"x-mcp-header":["other"]}}"#,
        r#"{"type":"object","x-vendor":{"x-mcp-header":"NotASchema"}}"#,
    ] {
        assert!(params(schema).is_empty(), "{schema}");
    }
    // An annotation inside a map other than `properties` is still unreachable.
    assert!(rejected(
        r#"{"type":"object","patternProperties":{"^a":{"type":"string","x-mcp-header":"A"}}}"#
    ));
}

#[test]
fn data_keywords_are_not_searched() {
    assert!(params(
        r#"{"type":"object","default":{"x-mcp-header":"NotASchema"},"properties":{"a":{"type":"string","const":{"x-mcp-header":"Nope"}}}}"#
    )
    .is_empty());
}

#[test]
fn value_in_converts_and_omits() {
    let p = |path: &[&str]| HeaderParam {
        name: "P".into(),
        path: path.iter().map(|s| (*s).to_owned()).collect(),
    };
    let args = json(r#"{"s":"us-west1","i":42,"f":42.0,"b":false,"n":null,"o":{"deep":"x"}}"#);
    assert_eq!(p(&["s"]).value_in(Some(&args)).as_deref(), Some("us-west1"));
    assert_eq!(p(&["i"]).value_in(Some(&args)).as_deref(), Some("42"));
    assert_eq!(p(&["f"]).value_in(Some(&args)).as_deref(), Some("42"));
    assert_eq!(p(&["b"]).value_in(Some(&args)).as_deref(), Some("false"));
    assert_eq!(
        p(&["o", "deep"]).value_in(Some(&args)).as_deref(),
        Some("x")
    );
    assert_eq!(
        p(&["n"]).value_in(Some(&args)),
        None,
        "null omits the header"
    );
    assert_eq!(p(&["missing"]).value_in(Some(&args)), None);
    assert_eq!(p(&["s"]).value_in(None), None);
}

#[test]
fn matches_compares_numbers_numerically() {
    let p = HeaderParam {
        name: "P".into(),
        path: vec!["v".into()],
    };
    assert!(p.matches("42", &json("42")));
    assert!(p.matches("42.0", &json("42")));
    assert!(!p.matches("43", &json("42")));
    assert!(!p.matches("abc", &json("42")));
    assert!(p.matches("true", &json("true")));
    assert!(!p.matches("TRUE", &json("true")));
    assert!(p.matches("us-west1", &json(r#""us-west1""#)));
    assert!(!p.matches("us-east1", &json(r#""us-west1""#)));
}

#[test]
fn plain_values_and_the_base64_wrapper() {
    for plain in ["us-west1", "a b", "42"] {
        assert!(is_plain_header_value(plain), "{plain:?}");
    }
    for wrapped in [
        "",
        " padded ",
        "line1\nline2",
        "Hello, 世界",
        "=?base64?literal?=",
    ] {
        assert!(!is_plain_header_value(wrapped), "{wrapped:?}");
    }
    assert_eq!(base64_payload("=?base64?SGk=?="), Some("SGk="));
    assert_eq!(base64_payload("plain"), None);
}
