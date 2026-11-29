use std::io::Write as _;

use super::*;

const NOW: u64 = 1_000;

fn claims(jti: &str, sub: &str) -> Value {
    Value::from_json_str(&format!(
        r#"{{"iss":"lel-orch@h","sub":"{sub}","jti":"{jti}","exp":{}}}"#,
        NOW + 60
    ))
    .expect("json")
}

fn file(text: &str) -> tempfile::NamedTempFile {
    let mut f = tempfile::NamedTempFile::new().expect("temp file");
    f.write_all(text.as_bytes()).expect("write");
    f
}

fn list(f: &tempfile::NamedTempFile) -> RevokedList {
    RevokedList::load(f.path().to_str().expect("utf-8 path")).expect("loads")
}

fn append(f: &tempfile::NamedTempFile, line: &str) {
    let mut out = std::fs::OpenOptions::new()
        .append(true)
        .open(f.path())
        .expect("open");
    writeln!(out, "{line}").expect("append");
}

#[test]
fn parse_reads_each_line_s_jti_and_skips_blank_lines() {
    let listed =
        parse("{\"jti\":\"aa\",\"exp\":5}\n\n{\"jti\":\"bb\",\"exp\":6}\n").expect("parses");
    assert_eq!(listed.into_iter().collect::<Vec<_>>(), ["aa", "bb"]);
    assert!(parse("").expect("empty is fine").is_empty());
}

#[test]
fn parse_names_the_first_bad_line() {
    for (text, says) in [
        ("{\"jti\":\"aa\",\"exp\":5}\nnot json\n", "line 2"),
        ("{\"exp\":5}\n", "`jti`"),
        ("{\"jti\":\"\",\"exp\":5}\n", "`jti`"),
        ("{\"jti\":\"aa\"}\n", "`exp`"),
        ("{\"jti\":\"aa\",\"exp\":-1}\n", "`exp`"),
        ("[\"aa\"]\n", "`jti`"),
    ] {
        let err = parse(text).expect_err(text);
        assert!(err.contains(says), "{text:?}: {err}");
    }
}

#[test]
fn a_missing_or_malformed_list_stops_startup() {
    let missing = RevokedList::load("/nonexistent/revoked.jsonl").expect_err("missing");
    assert!(
        missing.to_string().contains("/nonexistent/revoked.jsonl"),
        "{missing}"
    );
    let bad = file("garbage\n");
    assert!(RevokedList::load(bad.path().to_str().expect("utf-8")).is_err());
}

#[test]
fn a_listed_token_is_refused_and_others_pass() {
    let f = file("{\"jti\":\"gone\",\"exp\":2000}\n");
    let list = list(&f);
    let refused = list.check(&claims("gone", "a")).expect_err("revoked");
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert_eq!(refused.error, Some("invalid_token"));
    assert!(
        refused.description.contains("revoked"),
        "{}",
        refused.description
    );
    list.check(&claims("live", "b")).expect("not listed");
}

#[test]
fn a_token_without_a_jti_is_refused() {
    let list = list(&file(""));
    let no_jti = Value::from_json_str(r#"{"iss":"x","sub":"y"}"#).expect("json");
    let empty = Value::from_json_str(r#"{"jti":""}"#).expect("json");
    for claims in [no_jti, empty] {
        let refused = list.check(&claims).expect_err("no jti");
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    }
}

#[test]
fn a_revocation_appended_later_is_seen_on_reload_and_names_who_to_end() {
    let f = file("");
    let list = list(&f);
    list.check(&claims("one", "p/c/lens/1")).expect("live");
    list.check(&claims("two", "p/c/lens/2")).expect("live");
    assert!(list.reload(NOW).is_empty(), "nothing listed yet");

    append(&f, r#"{"jti":"one","exp":2000}"#);
    let ended = list.reload(NOW);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].0, "one");
    assert_eq!(
        ended[0].1.get("sub").and_then(Value::as_str),
        Some("p/c/lens/1")
    );
    assert!(
        list.reload(NOW).is_empty(),
        "each token is handed back once"
    );
    assert!(
        list.check(&claims("one", "p/c/lens/1")).is_err(),
        "now refused"
    );
    list.check(&claims("two", "p/c/lens/2"))
        .expect("still live");
}

#[test]
fn a_token_checked_after_its_listing_is_refused_not_remembered() {
    let f = file(r#"{"jti":"one","exp":2000}"#);
    let list = list(&f);
    assert!(list.check(&claims("one", "s")).is_err());
    assert!(
        list.reload(NOW).is_empty(),
        "never let through, so nothing to end"
    );
}

#[test]
fn a_broken_list_refuses_every_token_until_it_reads_cleanly() {
    let f = file("");
    let list = list(&f);
    list.check(&claims("live", "s")).expect("readable");

    append(&f, "not json");
    assert!(list.reload(NOW).is_empty());
    let refused = list.check(&claims("live", "s")).expect_err("fails closed");
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.challenge(), None, "no login fixes this");

    std::fs::write(f.path(), "").expect("repair");
    list.reload(NOW);
    list.check(&claims("live", "s")).expect("readable again");
}

#[test]
fn a_list_that_disappears_refuses_every_token() {
    let f = file("");
    let path = f.path().to_owned();
    let list = list(&f);
    drop(f);
    assert!(!path.exists());
    list.reload(NOW);
    let refused = list.check(&claims("live", "s")).expect_err("fails closed");
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[test]
fn expired_tokens_are_forgotten() {
    let f = file("");
    let list = list(&f);
    list.check(&claims("old", "s")).expect("live");
    assert!(list.reload(NOW + 61).is_empty(), "expired, so forgotten");
    append(&f, r#"{"jti":"old","exp":2000}"#);
    assert!(list.reload(NOW + 61).is_empty(), "nothing left to end");
}
