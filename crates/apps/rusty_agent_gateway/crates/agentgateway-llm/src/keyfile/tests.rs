use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use agentgateway_config::KeyFile;

use super::{Failure, FileKey, MAX_LEN, extract};

/// A token that must never show up in an error or `Debug` output.
const TOKEN: &str = "sk-ant-oat01-FIXTURE-never-print-me";
const POINTER: &str = "/claudeAiOauth/accessToken";

/// A file of its own in the system temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(text: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "agentgateway-keyfile-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, text).expect("write the fixture");
        Scratch(path)
    }

    /// Replaces the file the way an atomic writer does: a new inode.
    fn replace(&self, text: &str) {
        let next = self.0.with_extension("next");
        std::fs::write(&next, text).expect("write the replacement");
        std::fs::rename(&next, &self.0).expect("move it into place");
    }

    fn config(&self, pointer: Option<&str>) -> KeyFile {
        KeyFile {
            path: self.0.clone(),
            json_pointer: pointer.map(str::to_string),
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn credentials(token: &str) -> String {
    format!(r#"{{"claudeAiOauth":{{"accessToken":"{token}","expiresAt":1}}}}"#)
}

fn load_error(config: &KeyFile) -> String {
    FileKey::load(config, "routes[0]")
        .expect_err("the load must fail")
        .to_string()
}

#[test]
fn the_key_at_the_pointer_is_read() {
    let file = Scratch::new(&credentials(TOKEN));
    let key = FileKey::load(&file.config(Some(POINTER)), "routes[0]").expect("loads");
    assert_eq!(key.current(), TOKEN);
}

#[test]
fn without_a_pointer_the_whole_file_trimmed_is_the_key() {
    let file = Scratch::new(&format!("  {TOKEN}\n"));
    let key = FileKey::load(&file.config(None), "routes[0]").expect("loads");
    assert_eq!(key.current(), TOKEN);
}

#[test]
fn a_rewritten_file_gives_the_new_key() {
    let file = Scratch::new(&credentials("old-token"));
    let key = FileKey::load(&file.config(Some(POINTER)), "routes[0]").expect("loads");
    file.replace(&credentials("new-token-that-is-longer"));
    assert_eq!(key.current(), "new-token-that-is-longer");
}

#[test]
fn a_broken_rewrite_keeps_the_last_good_key_until_it_is_fixed() {
    let file = Scratch::new(&credentials("good-token"));
    let key = FileKey::load(&file.config(Some(POINTER)), "routes[0]").expect("loads");
    file.replace("{ half a write");
    assert_eq!(key.current(), "good-token", "the last good key stays");
    assert_eq!(key.current(), "good-token", "and stays on the next request");
    file.replace(&credentials("fixed-token"));
    assert_eq!(key.current(), "fixed-token", "a fixed file is read again");
}

#[test]
fn a_removed_file_keeps_the_last_good_key() {
    let file = Scratch::new(&credentials("good-token"));
    let key = FileKey::load(&file.config(Some(POINTER)), "routes[0]").expect("loads");
    std::fs::remove_file(&file.0).expect("remove");
    assert_eq!(key.current(), "good-token");
}

#[test]
fn a_relative_path_is_refused() {
    let config = KeyFile {
        path: PathBuf::from("relative/credentials.json"),
        json_pointer: None,
    };
    assert!(load_error(&config).contains("must be absolute"));
}

#[test]
fn a_missing_file_is_refused_at_load() {
    let file = Scratch::new("");
    let config = file.config(None);
    drop(file);
    let error = load_error(&config);
    assert!(error.contains("cannot be read"), "{error}");
    assert!(error.contains("routes[0].backendAuth.keyFile"), "{error}");
}

#[test]
fn each_bad_file_is_refused_at_load_without_quoting_it() {
    let cases = [
        (
            format!("{{\"claudeAiOauth\": {TOKEN}"),
            Some(POINTER),
            "not valid JSON",
        ),
        (credentials(TOKEN), Some("/nothing/here"), "names nothing"),
        (
            r#"{"claudeAiOauth":{"accessToken":7}}"#.to_string(),
            Some(POINTER),
            "other than a string",
        ),
        (credentials("   "), Some(POINTER), "empty"),
        ("\n  \n".to_string(), None, "empty"),
    ];
    for (text, pointer, expected) in cases {
        let file = Scratch::new(&text);
        let error = load_error(&file.config(pointer));
        assert!(error.contains(expected), "{error}");
        assert!(!error.contains(TOKEN), "the key leaked into: {error}");
        assert!(
            !error.contains("FIXTURE"),
            "file content leaked into: {error}"
        );
    }
}

#[test]
fn debug_output_never_shows_the_key() {
    let file = Scratch::new(&credentials(TOKEN));
    let key = FileKey::load(&file.config(Some(POINTER)), "routes[0]").expect("loads");
    let shown = format!("{key:?}");
    assert!(!shown.contains(TOKEN), "{shown}");
    assert!(shown.contains("[redacted]"), "{shown}");
}

#[test]
fn a_json_error_carries_only_its_position() {
    assert_eq!(
        extract("{\"a\": ", Some("/a")),
        Err(Failure::Json { line: 1, column: 6 })
    );
}

#[test]
fn a_directory_is_refused_at_load() {
    let config = KeyFile {
        path: std::env::temp_dir(),
        json_pointer: None,
    };
    let error = load_error(&config);
    assert!(error.contains("not a regular file"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_fifo_is_refused_at_load_without_waiting_for_a_writer() {
    let file = Scratch::new("");
    std::fs::remove_file(&file.0).expect("make room for the fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(&file.0)
        .status()
        .expect("run mkfifo");
    assert!(made.success(), "mkfifo failed");
    let error = load_error(&file.config(None));
    assert!(error.contains("not a regular file"), "{error}");
}

#[test]
fn a_file_over_the_cap_is_refused_at_load() {
    let len = usize::try_from(MAX_LEN).expect("fits") + 1;
    let file = Scratch::new(&"k".repeat(len));
    let error = load_error(&file.config(None));
    assert!(error.contains("larger than"), "{error}");
}

#[test]
fn a_file_at_the_cap_is_read() {
    let len = usize::try_from(MAX_LEN).expect("fits");
    let file = Scratch::new(&"k".repeat(len));
    let key = FileKey::load(&file.config(None), "routes[0]").expect("loads");
    assert_eq!(key.current().len(), len);
}

#[test]
fn an_oversized_rewrite_keeps_the_last_good_key() {
    let file = Scratch::new(&credentials("good-token"));
    let key = FileKey::load(&file.config(Some(POINTER)), "routes[0]").expect("loads");
    let len = usize::try_from(MAX_LEN).expect("fits") + 1;
    file.replace(&"k".repeat(len));
    assert_eq!(key.current(), "good-token");
}
