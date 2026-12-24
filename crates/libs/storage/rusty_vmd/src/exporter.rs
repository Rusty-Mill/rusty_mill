use crate::{conflicts, DocPath, DocStore, Error, Rev, Ts};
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
/// Everything the port can see is checked before the first write: the manifest,
/// the supplied files, and a clash with any listed document ([`Error::PathConflict`]).
/// The exporter pairs markdown placeholders with embeds by order and caption, so
/// two *different* widgets with one caption may have been swapped without anyone
/// noticing; such an export is refused ([`Error::Export`]), as are an unsafe node
/// ID, a manifest file that was not supplied or is not at the exporter's
/// `widgets/<id>.jsx` (`.svg`), a widget node listed twice, and a widget that
/// `doc.md` does not link as `](widgets/<id>.jsx)`. One widget embedded twice is fine.
///
/// A re-import writes a new revision only for a body that changed; the rest are
/// reported as unchanged.
///
/// **Not atomic.** The port cannot see what only an adapter knows (a file store's
/// empty directory where a widget file belongs, say), and the writes are not one
/// transaction. A store that refuses a write mid-way (such an adapter collision, or
/// an [`Error::Conflict`] from a concurrent writer) returns that error with the
/// earlier documents already written; nothing is rolled back. Fix the cause and
/// re-import: written files are then unchanged, so the rest completes.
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
        if !bundle
            .doc_md
            .contains(&format!("](widgets/{}.jsx)", entry.id))
        {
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
    for existing in store.list("")? {
        if let Some((path, _)) = docs
            .iter()
            .find(|(p, _)| p != &existing && conflicts(p.as_str(), existing.as_str()))
        {
            return Err(Error::PathConflict {
                path: path.to_string(),
                with: existing.to_string(),
            });
        }
    }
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
    if key_count(manifest, 2) != map.len() {
        return Err(bad("manifest.json names a widget node twice".into()));
    }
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
        let want = [format!("widgets/{id}.jsx"), format!("widgets/{id}.svg")];
        if let Some((got, want)) = files.iter().zip(&want).find(|(got, want)| got != want) {
            return Err(bad(format!(
                "node/{id} lists {got:?}, the exporter writes {want:?}"
            )));
        }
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

/// How many object keys sit at nesting `depth` of `json` (the root's members are
/// depth 1). [`Value::parse`] keeps only the last of a repeated key, so a
/// count above the parsed map's length means a widget definition was dropped.
fn key_count(json: &str, depth: usize) -> usize {
    let (mut level, mut keys, mut in_str, mut escaped) = (0, 0, false, false);
    let mut chars = json.chars().peekable();
    while let Some(c) = chars.next() {
        match (in_str, c) {
            (true, _) if escaped => escaped = false,
            (true, '\\') => escaped = true,
            (true, '"') => {
                in_str = false;
                let rest = chars.clone().find(|c| !c.is_whitespace());
                keys += usize::from(rest == Some(':') && level == depth);
            }
            (true, _) => {}
            (false, '"') => in_str = true,
            (false, '{' | '[') => level += 1,
            (false, '}' | ']') => level -= 1,
            _ => {}
        }
    }
    keys
}
