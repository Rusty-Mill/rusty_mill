//! Repository path globs (#597 protected test paths, addendum § Protected
//! test paths): the one grammar the host and orch both match and check
//! with, and the full commit id a pinned baseline must be.

/// Whether `path` (relative, `/`-separated) matches `glob`. `**` as a whole
/// segment matches any number of segments, `*` any run of characters within
/// one segment, `?` one character; everything else is literal.
pub fn path_matches(glob: &str, path: &str) -> bool {
    let pat: Vec<&str> = glob.split('/').collect();
    let segs: Vec<&str> = path.split('/').collect();
    segments_match(&pat, &segs)
}

fn segments_match(pat: &[&str], segs: &[&str]) -> bool {
    match pat.split_first() {
        None => segs.is_empty(),
        Some((&"**", rest)) => (0..=segs.len()).any(|i| segments_match(rest, &segs[i..])),
        Some((p, rest)) => segs.split_first().is_some_and(|(s, more)| {
            let p: Vec<char> = p.chars().collect();
            let s: Vec<char> = s.chars().collect();
            segment_matches(&p, &s) && segments_match(rest, more)
        }),
    }
}

/// One segment, by character: `?` is one character, never one byte.
fn segment_matches(p: &[char], s: &[char]) -> bool {
    match p.split_first() {
        None => s.is_empty(),
        Some(('*', rest)) => (0..=s.len()).any(|i| segment_matches(rest, &s[i..])),
        Some(('?', rest)) => !s.is_empty() && segment_matches(rest, &s[1..]),
        Some((c, rest)) => s.first() == Some(c) && segment_matches(rest, &s[1..]),
    }
}

/// `glob` is in the grammar of [`path_matches`]: relative `/`-separated
/// segments, none empty, `.` or `..`, with `**` only as a whole segment and
/// no syntax it does not implement (`[`, `]`, `{`, `}`, `\`, `!`). A
/// control character or a Windows drive prefix (`C:`) is refused too: such
/// a pattern looks absolute or unprintable and never matches a repository
/// path, so it would protect nothing. `!` is refused, not read literally.
pub fn check_glob(glob: &str) -> Result<(), String> {
    if glob.is_empty() {
        return Err("empty".into());
    }
    if glob.chars().any(char::is_control) {
        return Err("a control character".into());
    }
    if let [d, b':', ..] = glob.as_bytes() {
        if d.is_ascii_alphabetic() {
            return Err("a drive prefix makes it absolute".into());
        }
    }
    if let Some(c) = glob.chars().find(|c| "[]{}\\!".contains(*c)) {
        return Err(format!("{c:?} is not supported; only *, ** and ? are"));
    }
    for seg in glob.split('/') {
        match seg {
            "" => return Err("absolute, or an empty segment".into()),
            "." | ".." => return Err(format!("{seg:?} segment")),
            "**" => {}
            s if s.contains("**") => return Err("** must be a whole segment".into()),
            _ => {}
        }
    }
    Ok(())
}

/// A full commit id: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits.
pub fn is_commit_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_whole_paths_by_segment() {
        assert!(path_matches("tests/**", "tests/core.rs"));
        assert!(path_matches("tests/**", "tests/a/b/conftest.py"));
        assert!(!path_matches("tests/**", "src/tests.rs"));
        assert!(path_matches("**/conftest.py", "conftest.py"));
        assert!(path_matches("**/conftest.py", "pkg/conftest.py"));
        assert!(path_matches("src/*_test.go", "src/a_test.go"));
        assert!(!path_matches("src/*_test.go", "src/x/a_test.go"));
        assert!(path_matches("pytest.ini", "pytest.ini"));
        assert!(!path_matches("pytest.ini", "a/pytest.ini"));
        assert!(path_matches("t?st/*", "test/x"));
    }

    #[test]
    fn only_the_matched_grammar_and_full_ids_pass() {
        assert!(check_glob("tests/**/*.rs").is_ok());
        for bad in ["", "/abs", "a//b", "../x", "t/[ab]/**", "a**", "C:x", "!t"] {
            assert!(check_glob(bad).is_err(), "{bad:?}");
        }
        assert!(is_commit_id(&"a".repeat(40)));
        assert!(is_commit_id(&"0".repeat(64)));
        assert!(!is_commit_id("abc"));
        assert!(!is_commit_id(&"A".repeat(40)));
    }
}
