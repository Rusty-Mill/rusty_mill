use url::Url;

use crate::doc_ref::{is_short, is_uuid, ArtifactId, DocRef, SHORT_LEN, UUID_LEN};

/// The only host a Claude link may carry.
const CLAUDE_HOST: &str = "claude.ai";

/// Why a pasted string is not a Claude doc link.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("not a URL")]
    NotAUrl,
    #[error("link must use https")]
    NotHttps,
    #[error("link carries credentials or a port")]
    Authority,
    #[error("not a claude.ai link: {0}")]
    ForeignHost(String),
    #[error("not a doc link: expected /artifact/<id> or /chat/<id>?artifact=<id>")]
    UnsupportedPath,
    #[error("no artifact id in the link")]
    NoArtifact,
    #[error("more than one artifact id in the link")]
    AmbiguousArtifact,
    #[error("invalid artifact id")]
    BadId,
}

/// Parses any Claude link form into a [`DocRef`]; rejects every other host.
///
/// Forms: `/chat/<uuid>?artifact=<id>`, `/artifact/<id>` and
/// `/artifact/<title>-<id>`, where `<id>` is a 22-character short id or a UUID.
pub fn parse_link(input: &str) -> Result<DocRef, LinkError> {
    let url = Url::parse(input.trim()).map_err(|_| LinkError::NotAUrl)?;
    check_origin(&url)?;
    let mut segments = url.path_segments().ok_or(LinkError::UnsupportedPath)?;
    let (kind, seg) = (segments.next(), segments.next());
    let rest_empty = segments.all(str::is_empty);
    match (kind, seg) {
        (Some("artifact"), Some(seg)) if rest_empty => id_from_segment(seg).map(DocRef::Live),
        (Some("chat"), Some(seg)) if rest_empty && !seg.is_empty() => {
            id_from_query(&url).map(DocRef::Live)
        }
        _ => Err(LinkError::UnsupportedPath),
    }
}

fn check_origin(url: &Url) -> Result<(), LinkError> {
    if url.scheme() != "https" {
        return Err(LinkError::NotHttps);
    }
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err(LinkError::Authority);
    }
    match url.host_str() {
        Some(CLAUDE_HOST) => Ok(()),
        other => Err(LinkError::ForeignHost(other.unwrap_or_default().to_owned())),
    }
}

fn id_from_query(url: &Url) -> Result<ArtifactId, LinkError> {
    let mut values = url
        .query_pairs()
        .filter(|(k, _)| k == "artifact")
        .map(|(_, v)| v);
    let value = values.next().ok_or(LinkError::NoArtifact)?;
    if values.next().is_some() {
        return Err(LinkError::AmbiguousArtifact);
    }
    ArtifactId::try_from(value.into_owned()).map_err(|_| LinkError::BadId)
}

/// Takes the id from an `/artifact/` segment: the whole segment, or the
/// trailing id of `<title>-<id>`. UUID is tried first because the short-id
/// alphabet also contains `-`.
fn id_from_segment(seg: &str) -> Result<ArtifactId, LinkError> {
    for (len, ok) in [
        (UUID_LEN, is_uuid as fn(&str) -> bool),
        (SHORT_LEN, is_short),
    ] {
        if let Some(id) = suffix_id(seg, len, ok) {
            return ArtifactId::try_from(id.to_owned()).map_err(|_| LinkError::BadId);
        }
    }
    Err(if seg.is_empty() {
        LinkError::NoArtifact
    } else {
        LinkError::BadId
    })
}

/// The last `len` bytes of `seg` when they pass `ok` and are either the whole
/// segment or preceded by a `-` title separator.
fn suffix_id(seg: &str, len: usize, ok: fn(&str) -> bool) -> Option<&str> {
    let start = seg.len().checked_sub(len)?;
    let id = seg.get(start..)?;
    let boundary = start == 0 || seg.as_bytes().get(start - 1) == Some(&b'-');
    (boundary && ok(id)).then_some(id)
}
