use crate::{DocStore, Error, Source};
use rusty_json::Value;

/// A [`Source`] over a [`DocStore`], so a report can be rendered from the
/// documents actually stored. Named `docs`; read-only.
///
/// One op, `list`: a row `{path, rev, hash, at}` per document head, sorted by
/// path, without bodies. `args` is an object with an optional string `prefix`
/// (a plain string prefix, as [`DocStore::list`]); anything else is refused.
/// Heads are read one at a time, so the rows are not one atomic view.
#[derive(Debug)]
pub struct DocSource<'a, D: DocStore>(pub &'a D);

impl<D: DocStore> Source for DocSource<'_, D> {
    fn name(&self) -> &str {
        "docs"
    }

    fn query(&self, op: &str, args: &Value) -> Result<Vec<Value>, Error> {
        if op != "list" {
            return Err(Error::Source(format!("docs has no op {op:?}")));
        }
        let paths = self.0.list(prefix(args)?)?;
        paths
            .iter()
            .map(|p| {
                let doc = self.0.read(p, None)?;
                let mut row = Value::object();
                row.insert("path", doc.path.as_str());
                row.insert("rev", doc.rev.id.0);
                row.insert("hash", doc.rev.hash);
                row.insert("at", doc.rev.at);
                Ok(row)
            })
            .collect()
    }
}

/// The `prefix` argument, `""` when absent.
fn prefix(args: &Value) -> Result<&str, Error> {
    let bad = || Error::Source("docs list takes an object with an optional string prefix".into());
    let map = args.as_object().ok_or_else(bad)?;
    if map.keys().any(|k| k != "prefix") {
        return Err(bad());
    }
    args.get("prefix")
        .map_or(Ok(""), |v| v.as_str().ok_or_else(bad))
}
