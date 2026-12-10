use doc_view_app::{decide, NavDecision::*, NavPolicy};
use url::Url;

fn policy() -> NavPolicy {
    NavPolicy::new(["claude.ai", "*.anthropic.com", "Accounts.Example.com"]).expect("valid")
}

fn go(url: &str) -> doc_view_app::NavDecision {
    decide(&Url::parse(url).expect("url"), &policy())
}

#[test]
fn allowed_hosts_load_in_window() {
    assert_eq!(go("https://claude.ai/artifact/x"), Allow);
    assert_eq!(go("https://CLAUDE.ai/"), Allow);
    assert_eq!(go("https://api.anthropic.com/login"), Allow);
    assert_eq!(
        go("https://accounts.example.com/"),
        Allow,
        "config hosts are lowercased"
    );
}

#[test]
fn other_https_goes_to_system_browser() {
    assert_eq!(go("https://example.org/"), OpenExternal);
    assert_eq!(
        go("https://anthropic.com/"),
        OpenExternal,
        "wildcard excludes the bare domain"
    );
    assert_eq!(go("https://claude.ai.evil.com/"), OpenExternal);
    assert_eq!(go("https://evilclaude.ai/"), OpenExternal);
    assert_eq!(go("https://notanthropic.com/"), OpenExternal);
    assert_eq!(
        go("https://claude.ai:8443/"),
        OpenExternal,
        "explicit port is not the allowed origin"
    );
    assert_eq!(go("https://127.0.0.1/"), OpenExternal);
}

#[test]
fn everything_else_is_denied() {
    for u in [
        "http://claude.ai/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,hi",
        "about:blank",
        "blob:https://claude.ai/x",
        "ftp://claude.ai/",
        "https://user:pw@claude.ai/",
        "https://claude.ai@evil.com/",
    ] {
        assert_eq!(go(u), Deny, "{u}");
    }
}

#[test]
fn empty_policy_allows_nothing() {
    let p = NavPolicy::new(Vec::<String>::new()).expect("empty is valid");
    let u = Url::parse("https://claude.ai/").expect("url");
    assert_eq!(decide(&u, &p), OpenExternal);
}

#[test]
fn bad_config_entries_are_rejected() {
    for bad in [
        "",
        " ",
        "https://claude.ai",
        "claude.ai/",
        "claude.ai:443",
        "*claude.ai",
        "*.",
        ".claude.ai",
        "claude.ai.",
        "a b",
        "user@claude.ai",
    ] {
        assert!(NavPolicy::new([bad]).is_err(), "{bad:?}");
    }
}
