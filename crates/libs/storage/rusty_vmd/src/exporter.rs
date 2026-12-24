use crate::{DocPath, DocStore, Error, Rev, Ts};
use rusty_json::Value;
use std::collections::BTreeMap;

/// One exporter output folder, read into memory (`claude_doc_export`: `doc.md`,
/// `manifest.json` and the files the manifest lists). No I/O here.
#[derive(Debug, Clone, Copy)]
pub struct ExportBundle<'a> {
    /// `doc.md`.
    pub doc_md: &'a str,
    /// `manifest.json`: `{doc_id, title, widgets: {<node id>: {file, version, svg?, captions}}}`.
    pub manifest: &'a str,
    /// Widget files by manifest path (`widgets/<id>.jsx`), as UTF-8 text.
    pub files: &'a [(&'a str, &'a str)],
}

/// What [`ingest_export`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ingested {
    /// Documents that got a new revision (the first one, or a changed body).
    pub written: Vec<(DocPath, Rev)>,
    /// Documents whose stored head already had this body.
    pub unchanged: Vec<DocPath>,
}

/// Stores an export as documents under `dir/`: `doc.md`, `manifest.json` and each
/// widget file (and its `svg`, if listed) at its manifest path. The node ID is
/// in every widget file name, so it is the stable embed ID.
///
/// Everything is checked before the first write, so a refused export leaves the
/// store untouched. The exporter pairs markdown placeholders with embeds by order
/// and caption, so two *different* widgets with one caption may have been
/// swapped without anyone noticing; such an export is refused ([`Error::Export`]),
/// as are an unsafe node ID, a manifest file that was not supplied, and a widget
/// that `doc.md` does not link. One widget embedded twice is fine.
///
/// A re-import writes a new revision only for a body that changed; the rest are
/// reported as unchanged. The writes are not one transaction: a store that
/// refuses one (say, a [`Error::Conflict`] from a concurrent writer) can leave
/// earlier documents written, and the caller may simply re-import.
///
/// # Errors
/// [`Error::Export`] as above, [`Error::BadPath`] / [`Error::PathConflict`] for
/// `dir` or a manifest path, and anything the store returns.
pub fn ingest_export<D: DocStore + ?Sized>(
    store: &mut D,
    dir: &str,
    bundle: ExportBundle<'_>,
    now: Ts,
) -> Result<Ingested, Error> {
    let files: BTreeMap<_, _> = bundle.files.iter().copied().collect();
    let mut docs = vec![
        ("doc.md".to_owned(), bundle.doc_md),
        ("manifest.json".to_owned(), bundle.manifest),
    ];
    for entry in widgets(bundle.manifest)? {
        if !bundle.doc_md.contains(&format!("widgets/{}.jsx", entry.id)) {
            return Err(bad(format!(
                "doc.md does not link widget node/{}",
                entry.id
            )));
        }
        for file in entry.files {
            let body = files
                .get(file.as_str())
                .ok_or_else(|| bad(format!("{file} is listed in the manifest but not supplied")))?;
            docs.push((file, *body));
        }
    }
    let docs = docs
        .into_iter()
        .map(|(name, body)| Ok((DocPath::parse(&format!("{dir}/{name}"))?, body)))
        .collect::<Result<Vec<_>, Error>>()?;
    let mut done = Ingested::default();
    for (path, body) in docs {
        let base = match store.read(&path, None) {
            Ok(doc) if doc.body == body => {
                done.unchanged.push(path);
                continue;
            }
            Ok(doc) => Some(doc.rev.id),
            Err(Error::NotFound(_)) => None,
            Err(e) => return Err(e),
        };
        let rev = store.write(&path, body, base, now)?;
        done.written.push((path, rev));
    }
    Ok(done)
}

fn bad(msg: String) -> Error {
    Error::Export(msg)
}

/// One manifest entry: the node ID and the files it lists.
struct Entry {
    id: String,
    files: Vec<String>,
}

/// The manifest's widgets, with every refusal that needs only the manifest.
fn widgets(manifest: &str) -> Result<Vec<Entry>, Error> {
    let malformed = || bad("manifest.json is not {widgets: {<id>: {file, captions}}}".into());
    let root = Value::parse(manifest).map_err(|_| malformed())?;
    let map = root
        .get("widgets")
        .and_then(Value::as_object)
        .ok_or_else(malformed)?;
    let mut captions: BTreeMap<String, String> = BTreeMap::new();
    let mut out = Vec::new();
    for (id, w) in map.iter() {
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(bad(format!("node ID {id:?} is not a safe file name")));
        }
        let mut files = vec![w
            .get("file")
            .and_then(Value::as_str)
            .ok_or_else(malformed)?];
        files.extend(w.get("svg").and_then(Value::as_str));
        for caption in w
            .get("captions")
            .and_then(Value::as_array)
            .ok_or_else(malformed)?
        {
            let caption = caption.as_str().ok_or_else(malformed)?;
            let key = caption.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(other) = captions.insert(key.clone(), id.clone()).filter(|o| o != id) {
                return Err(bad(format!(
                    "caption {key:?} is on both node/{other} and node/{id}: \
                     the export cannot tell them apart"
                )));
            }
        }
        out.push(Entry {
            id: id.clone(),
            files: files.into_iter().map(str::to_owned).collect(),
        });
    }
    Ok(out)
}
