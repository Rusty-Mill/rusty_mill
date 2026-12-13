//! `LibraryStore` on one JSON file: titles and ids only, never doc content.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use doc_view_app::{Library, LibraryStore, StoreError};

pub struct JsonStore {
    path: PathBuf,
}

impl JsonStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl LibraryStore for JsonStore {
    /// A missing file is an empty library; an unreadable or invalid one is an error.
    fn load(&self) -> Result<Library, StoreError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Library::default()),
            Err(e) => return Err(StoreError::Io(e.to_string())),
        };
        serde_json::from_str(&text).map_err(|e| StoreError::Corrupt(e.to_string()))
    }

    /// Writes a sibling temp file, then renames it over the target, so a crash
    /// never leaves half a library.
    fn save(&self, library: &Library) -> Result<(), StoreError> {
        let io = |e: std::io::Error| StoreError::Io(e.to_string());
        let json =
            serde_json::to_string_pretty(library).map_err(|e| StoreError::Io(e.to_string()))?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(io)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(io)?;
        fs::rename(&tmp, &self.path).map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doc_view_app::{ArtifactId, DocRef};

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("doc-view-gui-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("nested").join("library.json")
    }

    fn doc() -> DocRef {
        DocRef::Live(ArtifactId::Short("Ef5tMy6SsCxptofHMXDPwA".into()))
    }

    #[test]
    fn missing_file_is_an_empty_library() {
        let store = JsonStore::new(temp_path("missing"));
        assert_eq!(store.load(), Ok(Library::default()));
    }

    #[test]
    fn save_then_load_round_trips_and_creates_directories() {
        let path = temp_path("roundtrip");
        let store = JsonStore::new(path.clone());
        let lib = Library::default().opened(&doc(), "Design", 7);
        store.save(&lib).expect("save");
        assert_eq!(store.load(), Ok(lib));
        assert!(
            !path.with_extension("json.tmp").exists(),
            "temp file is renamed away"
        );
    }

    #[test]
    fn corrupt_file_is_reported_not_swallowed() {
        let path = temp_path("corrupt");
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(&path, "{not json").expect("write");
        assert!(matches!(
            JsonStore::new(path).load(),
            Err(StoreError::Corrupt(_))
        ));
    }

    #[test]
    fn invalid_ids_in_the_file_are_refused() {
        let path = temp_path("badid");
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(
            &path,
            r#"[{"doc":{"Live":"nope"},"title":"x","pinned":false,"last_opened":1}]"#,
        )
        .expect("write");
        assert!(matches!(
            JsonStore::new(path).load(),
            Err(StoreError::Corrupt(_))
        ));
    }
}
