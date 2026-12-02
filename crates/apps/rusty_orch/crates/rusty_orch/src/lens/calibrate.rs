//! `rusty_orch calibrate` (#1397, D37): how often claims accepted at
//! each line held up past the 14-day horizon, by band, carrying evidence
//! kind and lens, and with `--propose` at most one bounded change to the
//! confidence rule. Each claim's history is read through `bbp why --claim`
//! (D54); the pure rule is [`orch_lens::calibrate`]. It writes only
//! orch-store's `settlement_seen` stamps, the clock the BBP log lacks.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use orch_cli::{CommandRunner, StdCommand};
use orch_lens::calibrate::{
    any_golden, nominal, outcome, propose, tally, units, Cell, Change, Count, Judged, Kind, Leave,
    Line as AcceptLine, Proposal, Rule, Seen, Step, Unit, MIN_KNOWN,
};
use orch_lens::record::{ArtId, MsgId, Review};
use orch_store::Store;
use rusty_bbp::Direction;
use rusty_serde::{Serialize, Value};

use crate::args::ArgsError;

pub const USAGE: &str = "usage: rusty_orch calibrate --bbp <bbp binary> --dir <bbp dir> --state <orch state dir>\n           --task <task> [--task <task>]... [--propose]\n\nPrint, as one JSON line per cell, how often accept-line settlements on these BBP\nclaims tasks held up past D37's 14-day horizon: per accept line, per line and\ncarrying evidence kind, and per line and lens. With --propose, a last line holds\nat most one bounded change to the confidence rule (1397-calibration-design.md);\nit changes nothing. Writes only orch-store's settlement_seen stamps.";

/// What to report.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub bbp: PathBuf,
    pub dir: PathBuf,
    pub state: PathBuf,
    pub tasks: Vec<String>,
    pub propose: bool,
}

/// Parse `calibrate --bbp … --dir … --state … --task …… [--propose]`.
pub fn options(argv: impl IntoIterator<Item = String>) -> Result<Options, ArgsError> {
    let mut args = argv.into_iter();
    if args.next().as_deref() != Some("calibrate") {
        return Err(ArgsError::Help);
    }
    let (mut bbp, mut dir, mut state) = (None, None, None);
    let (mut tasks, mut propose) = (Vec::new(), false);
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "-h" | "--help" => return Err(ArgsError::Help),
            "--propose" if !propose => {
                propose = true;
                continue;
            }
            "--bbp" => &mut bbp,
            "--dir" => &mut dir,
            "--state" => &mut state,
            "--task" => {
                let task = value(&mut args, &arg)?;
                if tasks.contains(&task) {
                    // Each settlement must count once.
                    return Err(ArgsError::Usage(format!("duplicate --task {task}")));
                }
                tasks.push(task);
                continue;
            }
            "--propose" => return Err(ArgsError::Usage("duplicate --propose".to_owned())),
            _ => return Err(ArgsError::Usage(format!("unexpected argument {arg:?}"))),
        };
        if slot.is_some() {
            return Err(ArgsError::Usage(format!("duplicate {arg}")));
        }
        *slot = Some(value(&mut args, &arg)?);
    }
    let required =
        |v: Option<String>, f: &str| v.ok_or_else(|| ArgsError::Usage(format!("{f} is required")));
    if tasks.is_empty() {
        return Err(ArgsError::Usage("--task is required".to_owned()));
    }
    Ok(Options {
        bbp: required(bbp, "--bbp")?.into(),
        dir: required(dir, "--dir")?.into(),
        state: required(state, "--state")?.into(),
        tasks,
        propose,
    })
}

fn value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, ArgsError> {
    args.next()
        .filter(|v| !v.is_empty() && !v.starts_with('-'))
        .ok_or_else(|| ArgsError::Usage(format!("{flag} needs a value")))
}

/// Read, stamp and report, at the wall clock's now.
pub fn run(o: &Options) -> Result<String, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("clock: {e}"))?;
    let now_ms = u64::try_from(now.as_millis()).map_err(|e| format!("clock: {e}"))?;
    run_with(&StdCommand, o, now_ms)
}

/// [`run`] through `cmd`, at `now_ms`.
pub fn run_with(cmd: &dyn CommandRunner, o: &Options, now_ms: u64) -> Result<String, String> {
    if !o.state.is_dir() {
        return Err(format!("{} is not a directory", o.state.display()));
    }
    let mut store = Store::open(&o.state).map_err(|e| e.to_string())?;
    let mut judged = Vec::new();
    for task in &o.tasks {
        judged.extend(judge_task(cmd, &mut store, o, task, now_ms)?);
    }
    let cells = tally(&judged);
    let proposal = o.propose.then(|| propose(&cells, &Rule::default()));
    render(&cells, proposal.as_ref())
}

/// Every settlement of `task`, stamped and judged.
fn judge_task(
    cmd: &dyn CommandRunner,
    store: &mut Store,
    o: &Options,
    task: &str,
    now_ms: u64,
) -> Result<Vec<Judged>, String> {
    let board = super::run::board(&o.dir, task)?;
    let reviews = store.lens_reviews(&board).map_err(|e| e.to_string())?;
    let mut judged = Vec::new();
    for id in super::lessons::claim_ids(cmd, &o.bbp, &o.dir, task)? {
        let claim = MsgId(id);
        let json = super::record::why_with(cmd, &o.bbp, &o.dir, task, claim, None)?;
        let steps = steps(&json).map_err(|e| format!("{task} {claim}: {e}"))?;
        let last_rev = steps.iter().map(|s| s.rev).max().unwrap_or(0);
        for unit in units(claim, &steps) {
            let seen = stamp(store, &board, &unit, now_ms, last_rev)?;
            judged.push(Judged {
                outcome: outcome(&unit, &steps, seen.horizon()),
                lenses: lenses(&reviews, &unit),
                unit,
            });
        }
    }
    Ok(judged)
}

/// `unit`'s stamp at `now_ms`: made at the first sighting, given its
/// horizon rev at the first look past the horizon, and saved when changed.
fn stamp(
    store: &mut Store,
    board: &str,
    unit: &Unit,
    now_ms: u64,
    last_rev: u64,
) -> Result<Seen, String> {
    let first = Seen::first(unit, now_ms);
    let saved = store
        .settlement_seen(board, &first)
        .map_err(|e| e.to_string())?;
    let seen = saved.unwrap_or(first).at(now_ms, last_rev);
    if saved != Some(seen) {
        store
            .save_settlement_seen(board, &seen)
            .map_err(|e| e.to_string())?;
    }
    Ok(seen)
}

/// The lenses whose saved reviews of the claim posted one of its support
/// items at settlement.
fn lenses(reviews: &[Review], unit: &Unit) -> BTreeSet<String> {
    reviews
        .iter()
        .filter(|r| r.claim == unit.claim && r.items.iter().any(|m| unit.support.contains(m)))
        .map(|r| r.lens.clone())
        .collect()
}

/// One report line.
#[derive(Serialize)]
struct Line<'a> {
    line: i64,
    min_authors: u32,
    #[rusty_serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'a str>,
    #[rusty_serde(skip_serializing_if = "Option::is_none")]
    lens: Option<&'a str>,
    known: u32,
    held: u32,
    reversed: u32,
    unknown: u32,
    rate: Option<f64>,
    low: Option<f64>,
    high: Option<f64>,
    nominal: f64,
}

/// A proposal line.
#[derive(Serialize)]
struct ProposalLine<'a> {
    proposal: Option<Proposed<'a>>,
    #[rusty_serde(skip_serializing_if = "Option::is_none")]
    why: Option<&'a str>,
}

/// The proposed change: the cell that called for it and the rule before
/// and after.
#[derive(Serialize)]
struct Proposed<'a> {
    cell: Line<'a>,
    from: RuleJson,
    to: RuleJson,
}

#[derive(Serialize)]
struct RuleJson {
    min_authors: u32,
    accept_at: i64,
    accept_at_strict: i64,
    executed_pass: i64,
    executed_fail: i64,
    cited: i64,
    opinion: i64,
}

impl From<Rule> for RuleJson {
    fn from(r: Rule) -> Self {
        RuleJson {
            min_authors: r.min_authors,
            accept_at: r.accept_at,
            accept_at_strict: r.accept_at_strict,
            executed_pass: r.executed_pass,
            executed_fail: r.executed_fail,
            cited: r.cited,
            opinion: r.opinion,
        }
    }
}

/// Four decimals: enough to read, and stable across platforms.
fn round(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

fn line<'a>(cell: &'a Cell, c: &Count) -> Line<'a> {
    let (kind, lens) = match cell {
        Cell::Band(_) => (None, None),
        Cell::Kind(_, k) => (Some(k.as_str()), None),
        Cell::Lens(_, l) => (None, Some(l.as_str())),
    };
    let interval = c.wilson();
    Line {
        line: cell.line().at,
        min_authors: cell.line().min_authors,
        kind,
        lens,
        known: c.known(),
        held: c.held,
        reversed: c.reversed,
        unknown: c.unknown,
        rate: c.rate().map(round),
        low: interval.map(|i| round(i.0)),
        high: interval.map(|i| round(i.1)),
        nominal: round(nominal(cell.line().at)),
    }
}

/// One JSON line per cell, then the proposal line when asked for.
fn render(
    cells: &BTreeMap<Cell, Count>,
    proposal: Option<&Option<Proposal>>,
) -> Result<String, String> {
    let mut out = String::new();
    for (cell, c) in cells {
        push(&mut out, &line(cell, c))?;
    }
    let Some(proposal) = proposal else {
        return Ok(out);
    };
    let enough = cells.values().any(|c| c.known() >= MIN_KNOWN);
    let p = ProposalLine {
        proposal: proposal.as_ref().map(|p| Proposed {
            cell: line(&p.cell, &p.count),
            from: p.from.into(),
            to: p.to.into(),
        }),
        why: match (proposal, enough) {
            (Some(_), _) => None,
            (None, false) => Some("not enough data"),
            (None, true) => Some("no change called for"),
        },
    };
    push(&mut out, &p)?;
    Ok(out)
}

fn push(out: &mut String, v: &impl Serialize) -> Result<(), String> {
    let json = rusty_serde::json::to_string(v).map_err(|e| e.to_string())?;
    let _ = writeln!(out, "{json}");
    Ok(())
}

/// A claim's calibration steps from `bbp why --claim` JSON. A reopen out
/// of `Accepted` gives two steps: the leave, then the reopen.
///
/// # Errors
///
/// A message naming the first field that isn't what the history writes.
pub fn steps(json: &str) -> Result<Vec<Step>, String> {
    let v: Value = rusty_serde::json::from_str(json).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for s in v["steps"].as_seq().ok_or("no steps")? {
        let rev = s["rev"].as_u64().ok_or("no rev")?;
        let epoch = s["epoch"]
            .as_u64()
            .and_then(|e| u32::try_from(e).ok())
            .ok_or("no epoch")?;
        let status = s["status"].as_str().ok_or("no status")?;
        for change in changes(&s["change"], status)? {
            out.push(Step { rev, epoch, change });
        }
    }
    Ok(out)
}

fn changes(v: &Value, status: &str) -> Result<Vec<Change>, String> {
    if let Some(e) = v.get("Evidence") {
        return evidence(e).map(|c| vec![c]);
    }
    if let Some(r) = v.get("Report") {
        let failed = r["failed"].as_seq().ok_or("report has no failed")?;
        let failed: Vec<&str> = failed.iter().filter_map(Value::as_str).collect();
        return Ok(vec![Change::Report {
            report: ArtId(r["report"].as_u64().ok_or("no report id")?),
            golden_failed: any_golden(&failed),
        }]);
    }
    let Some(s) = v.get("Status") else {
        return Ok(vec![Change::Other]);
    };
    status_changes(s, status)
}

fn evidence(e: &Value) -> Result<Change, String> {
    Ok(Change::Evidence {
        msg: MsgId(id(&e["msg"]).ok_or("evidence has no msg")?),
        kind: match e["kind"].as_str() {
            Some("Executed") => Kind::Executed,
            Some("Cited") => Kind::Cited,
            Some("Opinion") => Kind::Opinion,
            other => return Err(format!("unknown kind {other:?}")),
        },
        direction: match e["direction"].as_str() {
            Some("Support") => Direction::Support,
            Some("Counter") => Direction::Counter,
            other => return Err(format!("unknown direction {other:?}")),
        },
        delta: e["delta"].as_i64().ok_or("evidence has no delta")?,
        scoring: e["scoring"].as_bool().ok_or("evidence has no scoring")?,
    })
}

/// A status step as calibration reads it: an accept line into `Accepted`,
/// a leave out of it, and a reopen's woken items.
fn status_changes(s: &Value, status: &str) -> Result<Vec<Change>, String> {
    let rule = &s["rule"];
    let from = s["from"].as_str().ok_or("status has no from")?;
    let mut out = Vec::new();
    if let Some(l) = rule.get("AcceptLine").filter(|_| status == "Accepted") {
        let holdout = match s.get("holdout") {
            None => None,
            Some(h) => Some(ArtId(h.as_u64().ok_or("no holdout report id")?)),
        };
        let line = AcceptLine {
            at: l["accept_at"].as_i64().ok_or("line has no accept_at")?,
            min_authors: l["min_authors"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("line has no min_authors")?,
        };
        out.push(Change::Accept { line, holdout });
    }
    if from == "Accepted" && status != "Accepted" {
        out.push(Change::Leave(leave(rule)));
    }
    if rule.get("Reopen").is_some() {
        let woke = s["woke"].as_seq().unwrap_or(&[]);
        let woke = woke.iter().map(|m| id(m).map(MsgId));
        let woke = woke
            .collect::<Option<_>>()
            .ok_or("reopen woke an unreadable id")?;
        out.push(Change::Reopen { woke });
    }
    if out.is_empty() {
        out.push(Change::Other);
    }
    Ok(out)
}

/// Whether leaving `Accepted` under `rule` shows the acceptance was wrong
/// (1397-calibration-design.md §1): contrary evidence or a human, or
/// contrary evidence after action (D28).
fn leave(rule: &Value) -> Leave {
    let reversal = match rule.get("Reopen") {
        Some(cause) => cause.get("Evidence").is_some() || cause.as_str() == Some("Human"),
        None => {
            rule.get("Human").is_some()
                || rule.get("Choose").is_some()
                || rule.get("Escalation").and_then(Value::as_str) == Some("ReopenedAfterAction")
        }
    };
    if reversal {
        Leave::Reversal
    } else {
        Leave::Neutral
    }
}

/// A message id, as a number or `msg:N`.
fn id(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.strip_prefix("msg:")?.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orch_lens::calibrate::{Horizon, Outcome};
    #[cfg(unix)]
    use orch_lens::calibrate::{GRACE_MS, HORIZON_MS};
    #[cfg(unix)]
    use std::path::Path;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn calibrate_options_parse() {
        let full = [
            "calibrate",
            "--bbp",
            "b",
            "--dir",
            "/d",
            "--state",
            "/s",
            "--task",
            "t1",
            "--task",
            "t2",
            "--propose",
        ];
        assert_eq!(
            options(args(&full)),
            Ok(Options {
                bbp: PathBuf::from("b"),
                dir: PathBuf::from("/d"),
                state: PathBuf::from("/s"),
                tasks: vec!["t1".to_owned(), "t2".to_owned()],
                propose: true,
            })
        );
        assert_eq!(options(args(&["calibrate", "-h"])), Err(ArgsError::Help));
        for bad in [
            &["calibrate"][..],
            &["calibrate", "--bbp", "b", "--dir", "/d", "--state", "/s"],
            &["calibrate", "--bbp", "b", "--bbp", "c"],
            &["calibrate", "--task"],
            &["calibrate", "--propose", "--propose"],
            &["calibrate", "--task", "t", "--task", "t"],
            &["calibrate", "x"],
        ] {
            assert!(
                matches!(options(args(bad)), Err(ArgsError::Usage(_))),
                "{bad:?}"
            );
        }
    }

    const HISTORY: &str = r#"{"steps":[
        {"rev":3,"change":{"Evidence":{"msg":"msg:5","author":"a","kind":"Executed","direction":"Support","delta":4,"scoring":true,"refs":[]}},"status":"Open","score":4,"epoch":0},
        {"rev":4,"change":{"Evidence":{"msg":6,"author":"b","kind":"Cited","direction":"Support","delta":4,"scoring":true,"refs":[]}},"status":"Open","score":8,"epoch":0},
        {"rev":5,"change":{"Report":{"report":30,"candidate":20,"passed":["golden:a"],"failed":[]}},"status":"Open","score":8,"epoch":0},
        {"rev":6,"change":{"Status":{"from":"Open","rule":{"AcceptLine":{"accept_at":8,"support_authors":2,"min_authors":2}},"holdout":30}},"status":"Accepted","score":8,"epoch":0},
        {"rev":9,"change":{"Status":{"from":"Accepted","rule":{"Reopen":{"Evidence":"msg:7"}},"woke":["msg:7"]}},"status":"Open","score":0,"epoch":1}
    ]}"#;

    #[test]
    fn steps_read_the_history() {
        let steps = steps(HISTORY).expect("steps");
        assert_eq!(steps.len(), 6);
        assert_eq!(
            steps[3].change,
            Change::Accept {
                line: AcceptLine {
                    at: 8,
                    min_authors: 2
                },
                holdout: Some(ArtId(30))
            }
        );
        assert_eq!(
            steps[2].change,
            Change::Report {
                report: ArtId(30),
                golden_failed: false
            }
        );
        assert_eq!(steps[4].change, Change::Leave(Leave::Reversal));
        assert_eq!(
            steps[5].change,
            Change::Reopen {
                woke: vec![MsgId(7)]
            }
        );
        let u = units(MsgId(1), &steps).remove(0);
        assert_eq!(u.carrying, Some(Kind::Executed));
        assert_eq!(outcome(&u, &steps, Horizon::Pending), Outcome::Reversed);
        assert!(super::steps(r#"{"steps":[{"rev":1}]}"#).is_err());
    }

    #[test]
    fn leaves_are_reversal_or_neutral_as_designed() {
        let rule = |j: &str| -> Value { rusty_serde::json::from_str(j).expect("json") };
        for r in [
            r#"{"Reopen":{"Evidence":4}}"#,
            r#"{"Reopen":"Human"}"#,
            r#"{"Human":{"accept":false}}"#,
            r#"{"Choose":{"question":3}}"#,
            r#"{"Escalation":"ReopenedAfterAction"}"#,
        ] {
            assert_eq!(leave(&rule(r)), Leave::Reversal, "{r}");
        }
        for r in [
            r#"{"Reopen":{"Dep":4}}"#,
            r#"{"Reopen":"Intent"}"#,
            r#"{"Escalation":"IntentChanged"}"#,
            r#"{"Escalation":"DepCollapsed"}"#,
            r#"{"Void":{"by":3}}"#,
            r#"{"Superseded":{"by":3}}"#,
        ] {
            assert_eq!(leave(&rule(r)), Leave::Neutral, "{r}");
        }
    }

    #[test]
    fn render_prints_cells_then_the_proposal_line() {
        let cells = BTreeMap::from([(
            Cell::Band(AcceptLine {
                at: 8,
                min_authors: 2,
            }),
            Count {
                held: 1,
                reversed: 1,
                unknown: 2,
            },
        )]);
        let out = render(&cells, Some(&None)).expect("render");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].starts_with(
                r#"{"line":8,"min_authors":2,"known":2,"held":1,"reversed":1,"unknown":2,"rate":0.5,"#
            ),
            "{}",
            lines[0]
        );
        assert!(lines[0].ends_with(r#""nominal":0.9}"#), "{}", lines[0]);
        assert_eq!(lines[1], r#"{"proposal":null,"why":"not enough data"}"#);
        assert_eq!(render(&cells, None).expect("render").lines().count(), 1);
    }

    /// A fake `bbp` answering `claims` and `why` from fixed text.
    #[cfg(unix)]
    fn fake_bbp(d: &Path, why: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let bbp = d.join("bbp.sh");
        std::fs::write(d.join("why.json"), why).expect("why");
        let script = format!(
            "#!/bin/sh\ncase \"$1\" in\n claims) echo '[{{\"id\":\"msg:1\"}}]' ;;\n why) cat {} ;;\n *) exit 2 ;;\nesac\n",
            d.join("why.json").display()
        );
        std::fs::write(&bbp, script).expect("script");
        std::fs::set_permissions(&bbp, std::fs::Permissions::from_mode(0o755)).expect("mode");
        bbp
    }

    /// The first run stamps the settlement and reports it unknown; a run
    /// past the horizon fixes the horizon and reports it held, and a later
    /// reversal never changes that.
    #[cfg(unix)]
    #[test]
    fn run_stamps_then_judges_at_the_horizon() {
        let d = std::env::temp_dir().join(format!("orch-lens-calibrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (dir, state) = (d.join("bbp"), d.join("state"));
        std::fs::create_dir_all(&dir).expect("dir");
        let accepted: String = HISTORY.lines().take(5).collect::<Vec<_>>().join("\n") + "]}";
        let accepted = accepted.replace("epoch\":0},]}", "epoch\":0}]}");
        let bbp = fake_bbp(&d, &accepted);
        let o = Options {
            bbp,
            dir,
            state: state.clone(),
            tasks: vec!["t".to_owned()],
            propose: false,
        };
        assert!(
            run_with(&StdCommand, &o, 1_000).is_err(),
            "missing state dir"
        );
        std::fs::create_dir_all(&state).expect("state");
        let first = run_with(&StdCommand, &o, 1_000).expect("first run");
        assert!(
            first.contains(
                r#""line":8,"min_authors":2,"known":0,"held":0,"reversed":0,"unknown":1"#
            ),
            "{first}"
        );
        let held = run_with(&StdCommand, &o, 1_000 + HORIZON_MS).expect("past horizon");
        assert!(
            held.contains(r#""line":8,"min_authors":2,"known":1,"held":1"#),
            "{held}"
        );
        fake_bbp(&d, HISTORY);
        let later = run_with(&StdCommand, &o, 1_000 + 2 * HORIZON_MS).expect("later");
        assert!(
            later.contains(r#""line":8,"min_authors":2,"known":1,"held":1"#),
            "{later}"
        );
        // A fresh store whose first look past the horizon is two days late
        // missed it: the reversal can't be dated, so the outcome is unknown.
        std::fs::remove_dir_all(&state).expect("reset");
        std::fs::create_dir_all(&state).expect("state");
        run_with(&StdCommand, &o, 1_000).expect("stamp");
        let late = run_with(&StdCommand, &o, 1_000 + HORIZON_MS + 2 * GRACE_MS).expect("late");
        assert!(
            late.contains(
                r#""line":8,"min_authors":2,"known":0,"held":0,"reversed":0,"unknown":1"#
            ),
            "{late}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
