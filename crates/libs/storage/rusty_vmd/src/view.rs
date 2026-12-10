use crate::{Error, ReportPath, Ts};
use rusty_jinja::Template;
use rusty_json::{Map, Value};
use std::collections::BTreeMap;

/// One question put to a [`Source`], e.g. `mill_board` / `roadmap`.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    pub source: String,
    pub op: String,
    pub args: Value,
}

impl Query {
    /// Stable snapshot key. Object keys are sorted, so equal queries share a key.
    /// Components are length-prefixed, so no source or op text can collide with another query.
    pub fn key(&self) -> String {
        let args = self.args.to_json_string();
        let (s, o) = (&self.source, &self.op);
        format!("{}:{s}{}:{o}{}:{args}", s.len(), o.len(), args.len())
    }
}

/// Pushed source state: the rows and when they were observed.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub at: Ts,
    pub rows: Vec<Value>,
}

/// Adapter over an external store (remind-me, Mill Board, Attest). Maps its
/// tool output to flat JSON rows; the caller owns transport and credentials.
pub trait Source {
    /// Name views refer to, e.g. `remind_me`.
    fn name(&self) -> &str;
    /// Runs `op` with `args` and returns flat records.
    fn query(&self, op: &str, args: &Value) -> Result<Vec<Value>, Error>;
}

/// A report definition: a template plus named queries. The template sees each query's rows
/// under its name and `vars` at top level.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewDef {
    pub template: String,
    pub vars: BTreeMap<String, String>,
    pub queries: BTreeMap<String, Query>,
}

/// A read-only report at a path under `reports/`. Rendered, never versioned;
/// its etag is the hash of the rendered bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub path: ReportPath,
    pub def: ViewDef,
}

/// Pure: the same definition and rows give the same bytes (so the output hash is a stable etag).
/// `rows` maps a query name to its snapshot rows.
pub fn render(def: &ViewDef, rows: &BTreeMap<String, Vec<Value>>) -> Result<String, Error> {
    let mut ctx = Map::new();
    for (k, v) in &def.vars {
        ctx.insert(k.clone(), Value::from(v.as_str()));
    }
    for (name, r) in rows {
        ctx.insert(name.clone(), Value::Array(r.clone()));
    }
    let tpl = Template::compile(&def.template).map_err(|e| Error::Template(format!("{e:?}")))?;
    tpl.render(&Value::Object(ctx))
        .map_err(|e| Error::Template(format!("{e:?}")))
}
