//! Log-safe form of a URL for the spike's evidence log.

/// Scheme, host and, only for a claude.ai artifact route, the route category.
/// Query, fragment and every other path (ids, titles, sign-in or chat paths)
/// are dropped, so the log is safe to paste into a card.
pub fn redact(scheme: &str, host: &str, path: &str) -> String {
    let route = match (host, path.strip_prefix("/artifact/")) {
        ("claude.ai", Some(_)) => "/artifact/...",
        _ => "/...",
    };
    format!("{scheme}://{host}{route}")
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn artifact_routes_keep_only_the_category() {
        assert_eq!(
            redact("https", "claude.ai", "/artifact/My-Title-0123456789abcdef"),
            "https://claude.ai/artifact/..."
        );
    }

    #[test]
    fn other_claude_paths_are_redacted() {
        for p in ["/login/verify/abc123", "/chat/9f1c", "/artifact", "/", "/new"] {
            assert_eq!(redact("https", "claude.ai", p), "https://claude.ai/...", "{p}");
        }
    }

    #[test]
    fn other_hosts_are_redacted_even_with_an_artifact_path() {
        assert_eq!(
            redact("https", "evil.example", "/artifact/x"),
            "https://evil.example/..."
        );
    }
}
