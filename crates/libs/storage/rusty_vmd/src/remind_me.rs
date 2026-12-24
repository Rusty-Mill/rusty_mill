use crate::{conflicts, Error, Query, Report, ReportPath, ReportStore, Source, Ts, ViewDef, Vmd};
use crate::{DocStore, QueryState};
use rusty_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Where ADR reports live: `reports/adr/<project>/<file>`.
pub const ADR_PREFIX: &str = "reports/adr/";

/// The files of one project's remind-me `adr` export: the JSON list of
/// `{name, text}` that `export --template adr` returns. Each `text` is a whole
/// sealed file, so a report built from it is the export byte for byte.
/// No I/O: the caller fetches the JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdrBundle {
    project: String,
    files: Vec<(String, String)>,
}

impl AdrBundle {
    /// # Errors
    /// [`Error::Source`] when `json` is not a list of `{name, text}` strings.
    pub fn parse(project: &str, json: &str) -> Result<Self, Error> {
        let bad = || Error::Source("adr export is not a list of {name, text}".into());
        let list = Value::parse(json).map_err(|_| bad())?;
        let files = list
            .as_array()
            .ok_or_else(bad)?
            .iter()
            .map(|f| {
                Some((
                    f.get("name")?.as_str()?.to_owned(),
                    f.get("text")?.as_str()?.to_owned(),
                ))
            })
            .collect::<Option<_>>()
            .ok_or_else(bad)?;
        Ok(Self {
            project: project.to_owned(),
            files,
        })
    }

    /// File names in export order (the index `README.md` last).
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|(n, _)| n.as_str())
    }

    fn query(&self, name: &str) -> Query {
        let mut args = Value::object();
        args.insert("project", self.project.as_str());
        args.insert("name", name);
        Query {
            source: "remind_me".into(),
            op: "adr_file".into(),
            args,
        }
    }
}

/// Op `adr_file`, args `{project, name}`: one row `{text}`.
impl Source for AdrBundle {
    fn name(&self) -> &str {
        "remind_me"
    }

    fn query(&self, op: &str, args: &Value) -> Result<Vec<Value>, Error> {
        if op != "adr_file" {
            return Err(Error::Source(format!("remind_me has no op {op:?}")));
        }
        let arg = |k: &str| args.get(k).and_then(Value::as_str);
        if arg("project") != Some(&self.project) {
            return Err(Error::Source("remind_me adr_file: wrong project".into()));
        }
        let name =
            arg("name").ok_or_else(|| Error::Source("remind_me adr_file needs a name".into()))?;
        let (_, text) = (self.files.iter().find(|(n, _)| n == name))
            .ok_or_else(|| Error::NotFound(name.to_owned()))?;
        let mut row = Value::object();
        row.insert("text", text.as_str());
        Ok(vec![row])
    }
}

/// What a sync left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sync {
    /// Every file of the export was snapshotted at the sync time, and `removed`
    /// reports of files no longer in the export were removed.
    Fresh { files: usize, removed: usize },
    /// remind-me could not be read; the reports still serve the last snapshot.
    Stale { observed_at: Ts, why: String },
}

/// Pulls the project's ADR export through `fetch` and refreshes `reports/adr/<project>/*`.
/// When `fetch` or the parse fails and a snapshot exists, nothing changes and
/// the result is [`Sync::Stale`]; with no snapshot the failure is returned. The
/// whole export is validated (paths, duplicate names) before any report or snapshot is written.
/// Reports under `reports/adr/<project>/` that the export no longer names are removed,
/// after the new ones are written, in one step ([`ReportStore::remove_reports`]); a failed
/// or stale sync removes nothing. A project name is one path segment, so one project's
/// reports are never another's.
pub fn sync_adr<D: DocStore, R: ReportStore>(
    vmd: &mut Vmd<D, R>,
    project: &str,
    fetch: impl FnOnce(&str) -> Result<String, Error>,
    now: Ts,
) -> Result<Sync, Error> {
    if project.is_empty() || project.contains('/') {
        return Err(Error::Source(format!("bad project name {project:?}")));
    }
    let ready = fetch(project)
        .and_then(|json| AdrBundle::parse(project, &json))
        .and_then(|bundle| Ok((reports(&bundle, project)?, bundle)));
    let (reports, bundle) = match ready {
        Ok(ok) => ok,
        Err(e) => {
            let why = e.to_string();
            let observed_at = cached(vmd, project).ok_or(e)?;
            return Ok(Sync::Stale { observed_at, why });
        }
    };
    let keep: BTreeSet<_> = reports.iter().map(|r| r.path.clone()).collect();
    for report in reports {
        let query = report.def.queries["file"].clone();
        vmd.put_report(report)?;
        vmd.refresh(&bundle, &query, now)?;
    }
    let prefix = format!("{ADR_PREFIX}{project}/");
    let gone = (vmd.list()?.iter())
        .filter(|e| e.path.starts_with(&prefix))
        .map(|e| ReportPath::parse(&e.path))
        .filter(|p| p.as_ref().map_or(true, |p| !keep.contains(p)))
        .collect::<Result<Vec<_>, _>>()?;
    let removed = match gone.is_empty() {
        true => 0,
        false => vmd.remove_reports(&gone)?,
    };
    Ok(Sync::Fresh {
        files: bundle.files.len(),
        removed,
    })
}

/// Every report of the bundle, checked as a whole before anything is written:
/// each path must be valid, no name may appear twice, and no name may be a
/// directory of another (the file/directory rule).
fn reports(bundle: &AdrBundle, project: &str) -> Result<Vec<Report>, Error> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for name in bundle.names() {
        if !seen.insert(name) {
            return Err(Error::Source(format!("adr export names {name:?} twice")));
        }
        let path = ReportPath::parse(&format!("{ADR_PREFIX}{project}/{name}"))?;
        if let Some(other) = out
            .iter()
            .find(|r: &&Report| conflicts(r.path.as_str(), path.as_str()))
        {
            let with = other.path.to_string();
            return Err(Error::PathConflict {
                path: path.to_string(),
                with,
            });
        }
        let queries = BTreeMap::from([("file".to_owned(), bundle.query(name))]);
        let def = ViewDef {
            template: "{{ file[0].text }}".into(),
            vars: BTreeMap::new(),
            queries,
        };
        out.push(Report { path, def });
    }
    Ok(out)
}

/// When the project's ADR reports were last observed, if ever.
fn cached<D: DocStore, R: ReportStore>(vmd: &Vmd<D, R>, project: &str) -> Option<Ts> {
    let prefix = format!("{ADR_PREFIX}{project}/");
    let entries = vmd.list().ok()?;
    entries
        .iter()
        .filter(|e| e.path.starts_with(&prefix))
        .find_map(|e| match vmd.describe(&e.path).ok()? {
            crate::Described::Report { queries } => queries.values().find_map(|s| match s {
                QueryState::Ready { observed_at } | QueryState::Empty { observed_at } => {
                    Some(*observed_at)
                }
                QueryState::Missing => None,
            }),
            crate::Described::Document { .. } => None,
        })
}
