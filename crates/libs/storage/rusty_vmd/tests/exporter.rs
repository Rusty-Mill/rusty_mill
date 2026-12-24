use rusty_vmd::{ingest_export, DocPath, DocStore, Error, ExportBundle, MemStore};

const MD: &str = "# T\n\n[![A](widgets/aa-1.svg)](widgets/aa-1.jsx)\n\n[B](widgets/bb_2.jsx)\n";

fn manifest(widgets: &str) -> String {
    format!(r#"{{"doc_id":"d","title":"T","widgets":{{{widgets}}}}}"#)
}

const TWO: &str = r#""aa-1":{"file":"widgets/aa-1.jsx","svg":"widgets/aa-1.svg","version":1,"captions":["A"]},
"bb_2":{"file":"widgets/bb_2.jsx","version":1,"captions":["B"]}"#;

const FILES: [(&str, &str); 3] = [
    ("widgets/aa-1.jsx", "export default () => 1"),
    ("widgets/aa-1.svg", "<svg/>"),
    ("widgets/bb_2.jsx", "export default () => 2"),
];

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

fn bundle<'a>(md: &'a str, man: &'a str, files: &'a [(&'a str, &'a str)]) -> ExportBundle<'a> {
    ExportBundle {
        doc_md: md,
        manifest: man,
        files,
    }
}

#[test]
fn round_trips_every_file_as_a_first_revision() {
    let mut s = MemStore::new();
    let man = manifest(TWO);

    let done = ingest_export(&mut s, "docs/d", bundle(MD, &man, &FILES), 5).unwrap();

    assert_eq!(done.written.len(), 5);
    assert!(done.unchanged.is_empty());
    assert_eq!(s.read(&p("docs/d/doc.md"), None).unwrap().body, MD);
    assert_eq!(s.read(&p("docs/d/manifest.json"), None).unwrap().body, man);
    assert_eq!(
        s.read(&p("docs/d/widgets/aa-1.svg"), None).unwrap().body,
        "<svg/>"
    );
    assert_eq!(s.history(&p("docs/d/widgets/bb_2.jsx")).unwrap().len(), 1);
}

#[test]
fn reimport_revises_only_what_changed() {
    let mut s = MemStore::new();
    let man = manifest(TWO);
    ingest_export(&mut s, "d", bundle(MD, &man, &FILES), 1).unwrap();
    let md2 = format!("{MD}\nmore\n");

    let done = ingest_export(&mut s, "d", bundle(&md2, &man, &FILES), 2).unwrap();

    assert_eq!(done.written.len(), 1);
    assert_eq!(done.written[0].0, p("d/doc.md"));
    assert_eq!(done.unchanged.len(), 4);
    assert_eq!(s.history(&p("d/doc.md")).unwrap().len(), 2);
    assert_eq!(s.history(&p("d/manifest.json")).unwrap().len(), 1);
}

#[test]
fn one_widget_embedded_twice_is_fine() {
    let mut s = MemStore::new();
    let man = manifest(r#""aa-1":{"file":"widgets/aa-1.jsx","captions":["A","A"]}"#);
    let files = [FILES[0]];
    ingest_export(&mut s, "d", bundle(MD, &man, &files), 1).unwrap();
}

#[test]
fn duplicate_captions_on_different_widgets_are_refused_before_any_write() {
    let mut s = MemStore::new();
    let man = manifest(
        r#""aa-1":{"file":"widgets/aa-1.jsx","captions":["Same  name"]},
           "bb_2":{"file":"widgets/bb_2.jsx","captions":["Same name"]}"#,
    );

    let err = ingest_export(&mut s, "d", bundle(MD, &man, &FILES), 1).unwrap_err();

    assert!(
        matches!(&err, Error::Export(m) if m.contains("Same name") && m.contains("aa-1") && m.contains("bb_2"))
    );
    assert!(s.list("").unwrap().is_empty());
}

#[test]
fn refuses_unsafe_ids_missing_files_and_unlinked_widgets() {
    let mut s = MemStore::new();
    let evil = manifest(r#""../x":{"file":"widgets/x.jsx","captions":["A"]}"#);
    let missing = manifest(TWO);
    let unlinked = manifest(r#""cc":{"file":"widgets/cc.jsx","captions":["C"]}"#);
    let cc = [("widgets/cc.jsx", "x")];

    for (man, files) in [
        (&evil, &FILES[..]),
        (&missing, &FILES[..2]),
        (&unlinked, &cc[..]),
    ] {
        let err = ingest_export(&mut s, "d", bundle(MD, man, files), 1).unwrap_err();
        assert!(matches!(err, Error::Export(_)), "{err}");
    }
    assert!(s.list("").unwrap().is_empty());
}

#[test]
fn refuses_a_malformed_manifest_and_a_bad_dir() {
    let mut s = MemStore::new();
    let err = ingest_export(&mut s, "d", bundle(MD, "nope", &[]), 1).unwrap_err();
    assert!(matches!(err, Error::Export(_)));
    let man = manifest(TWO);
    let err = ingest_export(&mut s, "../d", bundle(MD, &man, &FILES), 1).unwrap_err();
    assert!(matches!(err, Error::BadPath(_)));
    assert!(s.list("").unwrap().is_empty());
}

#[test]
fn refuses_manifest_paths_other_than_the_exporters() {
    let mut s = MemStore::new();
    let man = manifest(r#""aa-1":{"file":"doc.md","captions":["A"]}"#);
    let files = [("doc.md", "x")];

    let err = ingest_export(&mut s, "d", bundle(MD, &man, &files), 1).unwrap_err();

    assert!(matches!(err, Error::Export(_)), "{err}");
    assert!(s.list("").unwrap().is_empty());
}

#[test]
fn a_link_must_be_a_real_destination() {
    let mut s = MemStore::new();
    let man = manifest(r#""aa-1":{"file":"widgets/aa-1.jsx","captions":["A"]}"#);
    let files = [FILES[0]];
    for md in ["see `widgets/aa-1.jsx`\n", "[x](widgets/aa-1.jsx.bak)\n"] {
        let err = ingest_export(&mut s, "d", bundle(md, &man, &files), 1).unwrap_err();
        assert!(matches!(err, Error::Export(_)), "{md}: {err}");
    }
}

#[test]
fn a_node_listed_twice_is_refused() {
    let mut s = MemStore::new();
    let man = manifest(
        r#""aa-1":{"file":"widgets/aa-1.jsx","captions":["A"]},
           "aa-1":{"file":"widgets/aa-1.jsx","captions":["B"]}"#,
    );
    let files = [FILES[0]];

    let err = ingest_export(&mut s, "d", bundle(MD, &man, &files), 1).unwrap_err();

    assert!(
        matches!(&err, Error::Export(m) if m.contains("twice")),
        "{err}"
    );
}

#[test]
fn a_file_directory_clash_is_refused_before_any_write() {
    let mut s = MemStore::new();
    s.write(&p("d/widgets"), "a file", None, 1).unwrap();
    let man = manifest(TWO);

    let err = ingest_export(&mut s, "d", bundle(MD, &man, &FILES), 2).unwrap_err();

    assert!(matches!(err, Error::PathConflict { .. }), "{err}");
    assert_eq!(s.list("").unwrap(), [p("d/widgets")]);
}
