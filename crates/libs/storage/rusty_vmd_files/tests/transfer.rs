//! Export to plain markdown files and import back, through `copy_documents`.

use rusty_vmd::{copy_documents, DocPath, DocStore, Error, MemStore};
use rusty_vmd_files::FileStore;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A unique temp directory removed on drop.
struct Dir(PathBuf);
impl Dir {
    /// Creates the directory itself, so drop only removes what this run made.
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        loop {
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("vmd_transfer_{}_{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => panic!("{}: {e}", dir.display()),
            }
        }
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

/// Bodies a text-mangling exporter would change.
const DOCS: [(&str, &str); 5] = [
    ("bom.md", "\u{feff}# title\n"),
    ("crlf.md", "a\r\nb\r\n"),
    ("empty.md", ""),
    ("notes/deep/front.md", "---\nkey: value\n---\nno newline"),
    ("unicode.md", "naïve ☃ 𝄞\0\n"),
];

#[test]
fn export_then_import_keeps_every_byte() {
    let dir = Dir::new();
    let mut original = MemStore::new();
    for (path, body) in DOCS {
        original.write(&p(path), body, None, 1).unwrap();
    }

    let mut files = FileStore::new(&dir.0).unwrap();
    copy_documents(&original, &mut files, 2).unwrap();
    for (path, body) in DOCS {
        assert_eq!(
            fs::read(dir.0.join(path)).unwrap(),
            body.as_bytes(),
            "{path}"
        );
    }

    let mut back = MemStore::new();
    let done = copy_documents(&files, &mut back, 3).unwrap();
    assert_eq!(done.copied.len(), DOCS.len());
    for (path, body) in DOCS {
        assert_eq!(back.read(&p(path), None).unwrap().body, body, "{path}");
    }
}

#[test]
fn a_file_that_is_not_utf8_fails_the_import_with_nothing_written() {
    let dir = Dir::new();
    fs::write(dir.0.join("a.md"), "fine").unwrap();
    fs::write(dir.0.join("b.md"), [0xff, 0xfe, 0x00]).unwrap();
    let files = FileStore::new(&dir.0).unwrap();
    let mut to = MemStore::new();

    let err = copy_documents(&files, &mut to, 1).unwrap_err();

    assert!(
        matches!(err, Error::Io(ref m) if m.starts_with("b.md:")),
        "{err}"
    );
    assert!(to.list("").unwrap().is_empty());
}

#[test]
fn export_does_not_overwrite_an_edited_file() {
    let dir = Dir::new();
    fs::write(dir.0.join("b.md"), "edited by hand").unwrap();
    let mut from = MemStore::new();
    from.write(&p("a.md"), "a", None, 1).unwrap();
    from.write(&p("b.md"), "stored", None, 1).unwrap();
    let mut files = FileStore::new(&dir.0).unwrap();

    let err = copy_documents(&from, &mut files, 2).unwrap_err();

    assert!(matches!(err, Error::Conflict { .. }), "{err}");
    assert!(!dir.0.join("a.md").exists());
    assert_eq!(
        fs::read_to_string(dir.0.join("b.md")).unwrap(),
        "edited by hand"
    );
}

#[test]
fn names_differing_in_case_follow_the_platform() {
    let dir = Dir::new();
    let mut from = MemStore::new();
    from.write(&p("Memo.md"), "same", None, 1).unwrap();
    from.write(&p("memo.md"), "same", None, 1).unwrap();
    let mut files = FileStore::new(&dir.0).unwrap();

    let result = copy_documents(&from, &mut files, 2);

    if cfg!(any(windows, target_os = "macos")) {
        assert!(matches!(result, Err(Error::PathAlias { .. })), "{result:?}");
        assert!(files.list("").unwrap().is_empty());
    } else {
        assert_eq!(result.unwrap().copied.len(), 2);
    }
}

/// `ingest_export` is not atomic: an empty directory where a widget file belongs
/// is invisible to the port, so the earlier files are written before the error.
/// Clearing it and re-importing completes the export, with no new revision for
/// what was already written.
#[test]
fn an_empty_directory_at_a_widget_path_leaves_a_resumable_partial_import() {
    use rusty_vmd::{ingest_export, ExportBundle};
    let dir = Dir::new();
    fs::create_dir_all(dir.0.join("d/widgets/aa.jsx")).unwrap();
    let mut files = FileStore::new(&dir.0).unwrap();
    let man = r#"{"widgets":{"aa":{"file":"widgets/aa.jsx","captions":["A"]}}}"#;
    let md = "[A](widgets/aa.jsx)\n";
    let bundle = ExportBundle {
        doc_md: md,
        manifest: man,
        files: &[("widgets/aa.jsx", "export default () => 1")],
    };

    assert!(ingest_export(&mut files, "d", bundle, 1).is_err());
    assert_eq!(fs::read_to_string(dir.0.join("d/doc.md")).unwrap(), md);

    fs::remove_dir(dir.0.join("d/widgets/aa.jsx")).unwrap();
    let done = ingest_export(&mut files, "d", bundle, 2).unwrap();

    assert_eq!(done.written.len(), 1);
    assert_eq!(done.unchanged.len(), 2);
    assert!(dir.0.join("d/widgets/aa.jsx").is_file());
}
