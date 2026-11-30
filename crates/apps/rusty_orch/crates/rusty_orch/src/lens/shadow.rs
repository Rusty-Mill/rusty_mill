//! `rusty_orch lens shadow` (#596 Phase A, lel:596:lens-shadow-report): a read-only report on a
//! task's shadow rows, which `lens run --shadow` saves.
//!
//! It measures divergence only: how often the shadow policy would have
//! picked other jobs than the run policy, and the spread of claim values.
//! The p80 is #708's `min_value` (D75 Q1). Nothing is posted or saved.

use std::path::PathBuf;

use orch_lens::shadow::{summarize, Summary};
use orch_store::Store;
use rusty_serde::Serialize;

use crate::args::ArgsError;

pub const USAGE: &str = "usage: rusty_orch lens shadow --dir <bbp dir> --task <task> --state <orch state dir>\n\nPrint one JSON line on the task's #596 shadow rows (`lens run --shadow`): rounds\nrecorded, rounds whose picks hold other jobs (differ) or the same jobs in another\norder (reordered), jobs only the run policy ran or only the shadow would have, and\nnearest-rank p50/p80/max over every nonzero claim value. Read-only; a running\n`lens run` holds the store's lock, so this fails until that run ends.";

/// What to report on.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub dir: PathBuf,
    pub task: String,
    pub state: PathBuf,
}

/// Parse `shadow --dir … --task … --state …`.
pub fn options(argv: impl IntoIterator<Item = String>) -> Result<Options, ArgsError> {
    let mut args = argv.into_iter();
    if args.next().as_deref() != Some("shadow") {
        return Err(ArgsError::Help);
    }
    let (mut dir, mut task, mut state) = (None, None, None);
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "-h" | "--help" => return Err(ArgsError::Help),
            "--dir" => &mut dir,
            "--task" => &mut task,
            "--state" => &mut state,
            _ => return Err(ArgsError::Usage(format!("unexpected argument {arg:?}"))),
        };
        if slot.is_some() {
            return Err(ArgsError::Usage(format!("duplicate {arg}")));
        }
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or_else(|| ArgsError::Usage(format!("{arg} needs a value")))?;
        *slot = Some(value);
    }
    let required =
        |v: Option<String>, f: &str| v.ok_or_else(|| ArgsError::Usage(format!("{f} is required")));
    Ok(Options {
        dir: required(dir, "--dir")?.into(),
        task: required(task, "--task")?,
        state: required(state, "--state")?.into(),
    })
}

/// Read the task's rows, keyed by its board identity as `lens run` keys
/// them, and [`render`] their summary.
pub fn run(o: &Options) -> Result<String, String> {
    let board = super::run::board(&o.dir, &o.task)?;
    let rows = Store::read_shadows(&o.state, &board).map_err(|e| e.to_string())?;
    render(&Report::of(&o.task, &summarize(&rows)))
}

/// The report's one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub task: String,
    pub rounds: u32,
    pub differ: u32,
    pub reordered: u32,
    pub only_run: u32,
    pub only_shadow: u32,
    pub p50: Option<u64>,
    pub p80: Option<u64>,
    pub max: Option<u64>,
}

impl Report {
    /// The report for `task`. Pure.
    pub fn of(task: &str, s: &Summary) -> Self {
        Self {
            task: task.to_owned(),
            rounds: s.rounds,
            differ: s.differ,
            reordered: s.reordered,
            only_run: s.only_run,
            only_shadow: s.only_shadow,
            p50: s.p50,
            p80: s.p80,
            max: s.max,
        }
    }
}

/// The report as one JSON line.
pub fn render(r: &Report) -> Result<String, String> {
    let json = rusty_serde::json::to_string(r).map_err(|e| e.to_string())?;
    Ok(format!("{json}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn options_need_all_three_once() {
        let o = options(argv("shadow --dir /d --task t --state /s")).expect("options");
        assert_eq!(
            o,
            Options {
                dir: "/d".into(),
                task: "t".to_owned(),
                state: "/s".into(),
            }
        );
        let missing = options(argv("shadow --dir /d --state /s"));
        assert!(matches!(missing, Err(ArgsError::Usage(m)) if m.contains("--task")));
        let dup = options(argv("shadow --task a --task b"));
        assert!(matches!(dup, Err(ArgsError::Usage(m)) if m.contains("duplicate")));
        let extra = options(argv("shadow c.json"));
        assert!(matches!(extra, Err(ArgsError::Usage(m)) if m.contains("unexpected")));
        assert!(matches!(
            options(argv("shadow --help")),
            Err(ArgsError::Help)
        ));
    }

    #[test]
    fn the_report_is_one_json_line_with_nulls_for_no_values() {
        let empty = render(&Report::of("t", &Summary::default())).expect("render");
        assert_eq!(
            empty,
            "{\"task\":\"t\",\"rounds\":0,\"differ\":0,\"reordered\":0,\"only_run\":0,\
             \"only_shadow\":0,\"p50\":null,\"p80\":null,\"max\":null}\n"
        );
        let s = Summary {
            rounds: 4,
            differ: 2,
            reordered: 1,
            only_run: 3,
            only_shadow: 1,
            p50: Some(50),
            p80: Some(80),
            max: Some(100),
        };
        let line = render(&Report::of("t", &s)).expect("render");
        assert!(line.contains("\"p80\":80"), "{line}");
        assert!(line.ends_with("}\n"));
    }

    #[test]
    fn a_missing_store_is_an_error() {
        let d = std::env::temp_dir();
        let o = Options {
            dir: d.clone(),
            task: "t".to_owned(),
            state: d.join("rusty_orch_no_such_store_596"),
        };
        assert!(run(&o).is_err());
    }
}
