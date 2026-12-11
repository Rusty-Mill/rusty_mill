use doc_view_app::{parse_link, ArtifactId, DocRef, LinkError};

const SHORT: &str = "Ef5tMy6SsCxptofHMXDPwA";
const UUID: &str = "6e9813a0-2c37-4403-9d87-feffb0b2b29d";

fn short() -> DocRef {
    DocRef::Live(ArtifactId::Short(SHORT.into()))
}
fn uuid() -> DocRef {
    DocRef::Live(ArtifactId::Uuid(UUID.into()))
}

#[test]
fn artifact_short_id() {
    assert_eq!(
        parse_link(&format!("https://claude.ai/artifact/{SHORT}")),
        Ok(short())
    );
}

#[test]
fn artifact_titled() {
    let link = format!("https://claude.ai/artifact/Desktop-viewer-for-Claude-Docs-{SHORT}");
    assert_eq!(parse_link(&link), Ok(short()));
}

#[test]
fn short_id_that_contains_hyphens_is_not_split() {
    let id = "ab-cd_efghijklmnopqr-s";
    assert_eq!(id.len(), 22);
    let got = parse_link(&format!("https://claude.ai/artifact/{id}"));
    assert_eq!(got, Ok(DocRef::Live(ArtifactId::Short(id.into()))));
    let titled = parse_link(&format!("https://claude.ai/artifact/my-doc-{id}"));
    assert_eq!(titled, got);
}

#[test]
fn artifact_uuid_plain_and_titled() {
    assert_eq!(
        parse_link(&format!("https://claude.ai/artifact/{UUID}")),
        Ok(uuid())
    );
    assert_eq!(
        parse_link(&format!("https://claude.ai/artifact/some-title-{UUID}")),
        Ok(uuid())
    );
}

#[test]
fn chat_link_with_artifact_query() {
    let chat = "11111111-2222-3333-4444-555555555555";
    let link = format!("https://claude.ai/chat/{chat}?artifact={UUID}");
    assert_eq!(parse_link(&link), Ok(uuid()));
    let upper = format!(
        "https://claude.ai/chat/{chat}?artifact={}",
        UUID.to_uppercase()
    );
    assert_eq!(
        parse_link(&upper),
        Ok(uuid()),
        "uuid is normalized to lowercase"
    );
    let short_q = format!("https://claude.ai/chat/{chat}?x=1&artifact={SHORT}#frag");
    assert_eq!(parse_link(&short_q), Ok(short()));
}

#[test]
fn tolerates_whitespace_trailing_slash_and_query() {
    let link = format!("  https://claude.ai/artifact/{SHORT}/?utm=1 \n");
    assert_eq!(parse_link(&link), Ok(short()));
}

#[test]
fn chat_without_or_with_two_artifacts() {
    let chat = "https://claude.ai/chat/abc";
    assert_eq!(parse_link(chat), Err(LinkError::NoArtifact));
    let two = format!("{chat}?artifact={UUID}&artifact={SHORT}");
    assert_eq!(parse_link(&two), Err(LinkError::AmbiguousArtifact));
    assert_eq!(
        parse_link(&format!("{chat}?artifact=nope")),
        Err(LinkError::BadId)
    );
}

#[test]
fn hostile_hosts_are_rejected() {
    for host in [
        "evil.com",
        "claude.ai.evil.com",
        "evilclaude.ai",
        "www.claude.ai",
        "claude.ai.",
        "cl\u{430}ude.ai",
        "claude.com",
    ] {
        let got = parse_link(&format!("https://{host}/artifact/{SHORT}"));
        assert!(
            matches!(got, Err(LinkError::ForeignHost(_))),
            "{host}: {got:?}"
        );
    }
}

#[test]
fn authority_tricks_are_rejected() {
    let at = format!("https://claude.ai@evil.com/artifact/{SHORT}");
    assert_eq!(parse_link(&at), Err(LinkError::Authority));
    let user = format!("https://user:pw@claude.ai/artifact/{SHORT}");
    assert_eq!(parse_link(&user), Err(LinkError::Authority));
    let port = format!("https://claude.ai:8443/artifact/{SHORT}");
    assert_eq!(parse_link(&port), Err(LinkError::Authority));
}

#[test]
fn only_https() {
    for scheme in ["http", "ftp", "file", "javascript", "data"] {
        let got = parse_link(&format!("{scheme}://claude.ai/artifact/{SHORT}"));
        assert!(got.is_err(), "{scheme}");
    }
    assert_eq!(
        parse_link(&format!("http://claude.ai/artifact/{SHORT}")),
        Err(LinkError::NotHttps)
    );
}

#[test]
fn not_urls_and_wrong_paths() {
    for junk in [
        "",
        "   ",
        "claude.ai/artifact/x",
        "not a url",
        "mailto:a@b.c",
    ] {
        assert!(parse_link(junk).is_err(), "{junk:?}");
    }
    for path in [
        "",
        "/",
        "/new",
        "/artifact",
        "/artifact/",
        "/chat",
        "/artifacts/x",
        "/artifact/a/b",
    ] {
        let got = parse_link(&format!("https://claude.ai{path}"));
        assert!(got.is_err(), "{path}: {got:?}");
    }
}

#[test]
fn malformed_ids() {
    for id in [
        "short",
        "Ef5tMy6SsCxptofHMXDPw",
        "Ef5tMy6SsCxptofHMXDPwAA",
        "Ef5tMy6SsCxptofHMXDP!A",
        "titleEf5tMy6SsCxptofHMXDPwA",
    ] {
        let got = parse_link(&format!("https://claude.ai/artifact/{id}"));
        assert!(got.is_err(), "{id}: {got:?}");
    }
}

#[test]
fn doc_url_round_trips_through_the_parser() {
    for doc in [short(), uuid()] {
        let url = doc.url().expect("valid url");
        assert_eq!(parse_link(url.as_str()), Ok(doc));
    }
}
