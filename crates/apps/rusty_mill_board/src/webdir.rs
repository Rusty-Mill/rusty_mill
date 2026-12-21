//! The board page's own folder (`--web-dir`, card #1904, Q1015): the files of
//! `rusty_board_web` (the page, its scripts, wasm modules and fonts), served
//! flat under `/board/`.
//!
//! Off unless the flag is given. A request names one file in the folder: no
//! path separators, no leading dot, one of a short list of types. Files are
//! read per request, so rebuilding the folder shows without a restart. The
//! page asks for what it needs with relative names and calls `/api/*`, the
//! board's own API with its own guard, so nothing here carries data.

use std::path::Path;

/// The URL prefix of the folder.
pub const PREFIX: &str = "/board/";

/// Largest file served: the wasm modules are a few megabytes at most.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// `application/wasm` is required for streaming instantiation.
fn content_type(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

/// A plain file name: letters, digits, `.`, `_`, `-`; not starting with a dot.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The file `path` (a request path) names inside `dir`, with its content
/// type. `None` for a path outside [`PREFIX`], a name that is not plain, a
/// type not served, or a file that is missing, too large or not a regular file.
#[must_use]
pub fn lookup(dir: &Path, path: &str) -> Option<(&'static str, Vec<u8>)> {
    let name = path.strip_prefix(PREFIX)?;
    let name = if name.is_empty() { "index.html" } else { name };
    if !plain(name) {
        return None;
    }
    let kind = content_type(name)?;
    let file = dir.join(name);
    let meta = std::fs::symlink_metadata(&file).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    Some((kind, std::fs::read(file).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "webdir-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("index.html"), "<html>").expect("write");
        std::fs::write(dir.join("m.wasm"), [0, 97, 115, 109]).expect("write");
        std::fs::write(dir.join("secret.pem"), "k").expect("write");
        std::fs::write(dir.join(".hidden.js"), "x").expect("write");
        dir
    }

    #[test]
    fn serves_the_index_and_files_with_their_types() {
        let dir = folder();
        assert_eq!(
            lookup(&dir, "/board/").expect("index").0,
            "text/html; charset=utf-8"
        );
        let (kind, bytes) = lookup(&dir, "/board/m.wasm").expect("wasm");
        assert_eq!(kind, "application/wasm");
        assert_eq!(bytes, [0, 97, 115, 109]);
    }

    #[test]
    fn refuses_anything_but_a_plain_listed_file() {
        let dir = folder();
        for bad in [
            "/ui/m.wasm",
            "/board",
            "/board/../index.html",
            "/board/..%2findex.html",
            "/board/sub/m.wasm",
            "/board/.hidden.js",
            "/board/secret.pem",
            "/board/missing.js",
            "/board/m.wasm/",
            "/board//m.wasm",
        ] {
            assert!(lookup(&dir, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_directory_or_a_link_is_not_a_file() {
        let dir = folder();
        std::fs::create_dir_all(dir.join("d.js")).expect("dir");
        assert!(lookup(&dir, "/board/d.js").is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/hostname", dir.join("l.txt")).expect("link");
            assert!(lookup(&dir, "/board/l.txt").is_none());
        }
    }
}
