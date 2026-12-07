//! The manifest adapter (#723): reads `lel.manifest.json` from the target
//! repo root through the same confined read as the catalog (no symlink below
//! the root, a regular file, a byte cap). A missing file is no manifest; any
//! other failure is an error, so the run stops before any call (fail closed).

use super::catalog::{read, Need};
use ai_env_manifest::{Manifest, FILE, MAX_BYTES};
use orch_lens::compose::Text;
use orch_lens::manifest::ManifestSource;
use std::path::PathBuf;

/// `repo/lel.manifest.json`.
pub struct FileManifest {
    repo: PathBuf,
}

impl FileManifest {
    pub fn new(repo: impl Into<PathBuf>) -> Self {
        Self { repo: repo.into() }
    }
}

impl ManifestSource for FileManifest {
    fn load(&self) -> Result<Option<Manifest>, String> {
        let shown = self.repo.join(FILE);
        let text = match read(&self.repo, FILE, MAX_BYTES, Need::Optional)? {
            None => return Ok(None),
            Some(Text::OverCap) => {
                return Err(format!(
                    "{}: over the {MAX_BYTES}-byte cap",
                    shown.display()
                ))
            }
            Some(Text::Loaded(text)) => text,
        };
        Manifest::parse(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", shown.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo(name: &str, manifest: Option<&str>) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orch-manifest-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        if let Some(m) = manifest {
            fs::write(dir.join(FILE), m).expect("write");
        }
        dir
    }

    const GOOD: &str = r#"{"version":1,"lenses":[{"id":"architect","domains":["rust"]}]}"#;

    #[test]
    fn a_missing_file_is_no_manifest() {
        assert_eq!(FileManifest::new(repo("none", None)).load(), Ok(None));
        assert_eq!(FileManifest::new("/nonexistent/repo").load(), Ok(None));
    }

    #[test]
    fn a_good_file_loads() {
        let m = FileManifest::new(repo("good", Some(GOOD)))
            .load()
            .expect("loads");
        assert_eq!(m.expect("some").lenses.len(), 1);
    }

    #[test]
    fn a_bad_file_names_itself_and_the_rule() {
        let err = FileManifest::new(repo("bad", Some(r#"{"version":2}"#)))
            .load()
            .unwrap_err();
        assert!(err.contains(FILE) && err.contains("version 2"), "{err}");
    }

    #[test]
    fn an_oversized_file_is_an_error() {
        let big = format!(r#"{{"version":1,"pad":"{}"}}"#, "x".repeat(MAX_BYTES));
        assert!(FileManifest::new(repo("big", Some(&big))).load().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_file_is_refused() {
        let dir = repo("link", None);
        let real = dir.join("real.json");
        fs::write(&real, GOOD).expect("write");
        std::os::unix::fs::symlink(&real, dir.join(FILE)).expect("link");
        assert!(FileManifest::new(&dir).load().is_err());
    }
}
