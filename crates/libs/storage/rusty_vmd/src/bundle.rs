use crate::mem::hash_hex;
use crate::{DocPath, DocStore, Error, Ts};

const MAGIC: &str = "vmd-bundle 1";

/// One document in a [`Bundle`]: its head body and the hashes of every revision
/// up to it, oldest first. The last hash is the body's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleDoc {
    pub path: DocPath,
    pub lineage: Vec<String>,
    pub body: String,
}

/// A portable snapshot of a store's documents: plain text, hash-addressed, with
/// a revision [`stamp`](Bundle::stamp). Reading one needs no mount and no store;
/// [`Bundle::parse`] and the text itself are enough.
///
/// Text form: a `vmd-bundle 1` line, a `stamp <hex>` line, then per document a
/// `doc <len> <hash,hash,..> <path>` line followed by `len` bytes of body and a
/// newline. Reports are not documents and are not bundled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub stamp: String,
    pub docs: Vec<BundleDoc>,
}

/// What [`Bundle::import`] did, each list sorted by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Imported {
    /// Documents the destination did not have.
    pub created: Vec<DocPath>,
    /// Documents the destination held at an earlier revision, now advanced.
    pub advanced: Vec<DocPath>,
    /// Documents already at the bundle's head.
    pub unchanged: Vec<DocPath>,
}

fn bad(why: impl std::fmt::Display) -> Error {
    Error::Bundle(why.to_string())
}

/// The revision stamp of `docs` (path and head hash, in path order): equal
/// stamps mean equal heads.
fn stamp_of<'a>(docs: impl Iterator<Item = (&'a DocPath, &'a str)>) -> String {
    let mut rows: Vec<String> = docs.map(|(p, h)| format!("{p}\t{h}\n")).collect();
    rows.sort();
    hash_hex(&rows.concat())
}

/// The revision stamp of the heads currently in `store`.
pub fn stamp<S: DocStore + ?Sized>(store: &S) -> Result<String, Error> {
    let heads = store
        .list("")?
        .into_iter()
        .map(|p| store.read(&p, None).map(|d| (p, d.rev.hash)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(stamp_of(heads.iter().map(|(p, h)| (p, h.as_str()))))
}

fn lineage<S: DocStore + ?Sized>(store: &S, path: &DocPath) -> Result<Vec<String>, Error> {
    Ok(store.history(path)?.into_iter().map(|r| r.hash).collect())
}

impl Bundle {
    /// Snapshots every document in `store`: head body plus revision hashes.
    pub fn export<S: DocStore + ?Sized>(store: &S) -> Result<Self, Error> {
        let mut docs = Vec::new();
        for path in store.list("")? {
            let body = store.read(&path, None)?.body;
            let lineage = lineage(store, &path)?;
            docs.push(BundleDoc {
                path,
                lineage,
                body,
            });
        }
        docs.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Self::seal(docs))
    }

    fn seal(docs: Vec<BundleDoc>) -> Self {
        let stamp = stamp_of(docs.iter().map(|d| (&d.path, d.head())));
        Self { stamp, docs }
    }

    /// The bundle as text.
    pub fn to_text(&self) -> String {
        let mut out = format!("{MAGIC}\nstamp {}\n", self.stamp);
        for d in &self.docs {
            let line = format!("doc {} {} {}\n", d.body.len(), d.lineage.join(","), d.path);
            out.push_str(&line);
            out.push_str(&d.body);
            out.push('\n');
        }
        out
    }

    /// Reads the text form, checking every body against its hash and the stamp
    /// against the heads, so a damaged or hand-edited bundle is refused.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let (magic, rest) = text.split_once('\n').ok_or_else(|| bad("empty"))?;
        if magic != MAGIC {
            return Err(bad(format!("unknown header {magic:?}")));
        }
        let (line, mut rest) = rest.split_once('\n').ok_or_else(|| bad("no stamp"))?;
        let stamp = line.strip_prefix("stamp ").ok_or_else(|| bad("no stamp"))?;
        let mut docs = Vec::new();
        while !rest.is_empty() {
            let (head, tail) = rest.split_once('\n').ok_or_else(|| bad("cut off"))?;
            let mut f = head.splitn(4, ' ');
            let (Some("doc"), Some(len), Some(lineage), Some(path)) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                return Err(bad(format!("bad entry line {head:?}")));
            };
            let len: usize = len
                .parse()
                .map_err(|_| bad(format!("bad length in {head:?}")))?;
            let body = tail
                .get(..len)
                .ok_or_else(|| bad(format!("{path}: cut off")))?;
            rest = tail[len..]
                .strip_prefix('\n')
                .ok_or_else(|| bad(format!("{path}: cut off")))?;
            let doc = BundleDoc {
                path: DocPath::parse(path)?,
                lineage: lineage.split(',').map(str::to_owned).collect(),
                body: body.to_owned(),
            };
            if hash_hex(&doc.body) != doc.head() {
                return Err(bad(format!("{path}: body does not match its hash")));
            }
            docs.push(doc);
        }
        let bundle = Self::seal(docs);
        if bundle.stamp != stamp {
            return Err(bad("stamp does not match the documents"));
        }
        Ok(bundle)
    }

    /// True while `store`'s heads are exactly the bundle's: a different stamp
    /// means the bundle is stale (or the store has moved on).
    pub fn is_current<S: DocStore + ?Sized>(&self, store: &S) -> Result<bool, Error> {
        Ok(stamp(store)? == self.stamp)
    }

    /// Fast-forwards `to` to the bundle, or refuses. A document `to` lacks is
    /// created; one whose head is an earlier revision in the bundle's lineage is advanced;
    /// one already at the head is left. Any other (the destination's head is not in the
    /// bundle's lineage: it has edits the bundle lacks, or is newer) is [`Error::Diverged`], and then
    /// nothing is written. Documents only `to` holds are left alone.
    ///
    /// Like [`copy_documents`](crate::copy_documents) the caller needs exclusive
    /// access to `to`; the writes are not one transaction. Only the head of each
    /// document is written, so `to` keeps its own revision ids and dates `now`.
    /// Revisions are matched by body hash, so a destination reverted to an old
    /// body counts as at that revision.
    pub fn import<D: DocStore + ?Sized>(&self, to: &mut D, now: Ts) -> Result<Imported, Error> {
        let mut done = Imported::default();
        let mut pending = Vec::new();
        for d in &self.docs {
            let have = match to.read(&d.path, None) {
                Ok(h) => h,
                Err(Error::NotFound(_)) => {
                    pending.push((d, None));
                    continue;
                }
                Err(e) => return Err(e),
            };
            if have.rev.hash == d.head() {
                done.unchanged.push(d.path.clone());
            } else if d.lineage.contains(&have.rev.hash) {
                pending.push((d, Some(have.rev.id)));
            } else {
                return Err(Error::Diverged(d.path.to_string()));
            }
        }
        for (d, base) in pending {
            to.write(&d.path, &d.body, base, now)?;
            match base {
                None => done.created.push(d.path.clone()),
                Some(_) => done.advanced.push(d.path.clone()),
            }
        }
        Ok(done)
    }
}

impl BundleDoc {
    fn head(&self) -> &str {
        self.lineage.last().map_or("", String::as_str)
    }
}
