//! `list --all-hosts` (C58): the entities of every known host, one group
//! per host. Each host is asked on a thread of its own with its own
//! deadline, so a host that is down or slow shows as such and never holds
//! the others up.

use std::io::Write;
use std::time::{Duration, Instant};

use rusty_json::Value;

use crate::hosts::Known;
use crate::stop::Stop;
use crate::{Env, Exit, run_until};

/// How long one host gets, connecting and listing.
const HOST_PATIENCE: Duration = Duration::from_secs(10);

/// What one host said.
struct Answer {
    host: String,
    exit: Exit,
    /// Its output lines when it answered, else its reason.
    lines: Vec<String>,
}

pub(crate) fn run(
    env: &Env,
    json: bool,
    stop: &Stop,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Exit {
    let known = match Known::load(env.hosts.as_deref(), env.config.as_deref()) {
        Ok(known) => known,
        Err(reason) => return crate::report(err, Exit::Failed, &reason),
    };
    let names = known.names();
    if names.is_empty() {
        return crate::report(err, Exit::Usage, "no hosts: add one with `hosts add`");
    }
    let stop = match Instant::now().checked_add(HOST_PATIENCE) {
        Some(deadline) => stop.sooner(deadline),
        None => stop.clone(),
    };
    let answers: Vec<Answer> = std::thread::scope(|scope| {
        let asks: Vec<_> = names
            .iter()
            .map(|name| scope.spawn(|| ask(name, env, json, &stop)))
            .collect();
        asks.into_iter()
            .zip(&names)
            .map(|(ask, name)| {
                ask.join().unwrap_or_else(|_| Answer {
                    host: (*name).to_owned(),
                    exit: Exit::Failed,
                    lines: vec!["its listing panicked".into()],
                })
            })
            .collect()
    });
    let written = answers
        .iter()
        .flat_map(|a| render(a, json))
        .try_for_each(|line| writeln!(out, "{line}"));
    if let Err(e) = written {
        return crate::report(err, Exit::Failed, &e.to_string());
    }
    answers
        .iter()
        .map(|a| a.exit)
        .find(|exit| *exit != Exit::Ok)
        .unwrap_or(Exit::Ok)
}

/// `list` on host `name`, the way `--host NAME list` runs it.
fn ask(name: &str, env: &Env, json: bool, stop: &Stop) -> Answer {
    let mut args = vec!["--host".to_owned(), name.to_owned()];
    args.extend(json.then(|| "--json".to_owned()));
    args.push("list".to_owned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let exit = run_until(&args, env, stop, &mut out, &mut err);
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim_end().to_owned();
    let said = match exit {
        Exit::Ok => text(&out),
        _ => text(&err),
    };
    Answer {
        host: name.to_owned(),
        exit,
        lines: said.lines().map(str::to_owned).collect(),
    }
}

/// The word for a host's state.
fn status(exit: Exit) -> &'static str {
    match exit {
        Exit::Ok => "ok",
        Exit::Unreachable | Exit::TimedOut => "unreachable",
        _ => "failed",
    }
}

/// Text: each line led by its host, or one line with the state and reason.
/// JSON: one object per host.
fn render(answer: &Answer, json: bool) -> Vec<String> {
    let host = &answer.host;
    let ok = answer.exit == Exit::Ok;
    match (json, ok) {
        (false, true) => answer
            .lines
            .iter()
            .map(|l| format!("{host}  {l}"))
            .collect(),
        (false, false) => {
            let why = answer.lines.join("; ");
            vec![format!("{host}  {}: {why}", status(answer.exit))]
        }
        (true, ok) => {
            let key = if ok { "entries" } else { "error" };
            let value = if ok {
                let parsed = answer
                    .lines
                    .iter()
                    .filter_map(|l| Value::from_json_str(l).ok())
                    .collect();
                Value::Array(parsed)
            } else {
                Value::from(answer.lines.join("; "))
            };
            let pairs = [
                ("host", Value::from(host.as_str())),
                ("status", Value::from(status(answer.exit))),
                (key, value),
            ];
            let object = Value::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect());
            vec![object.to_json_string()]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(exit: Exit, lines: &[&str]) -> Answer {
        Answer {
            host: "box".into(),
            exit,
            lines: lines.iter().map(|l| (*l).to_owned()).collect(),
        }
    }

    #[test]
    fn text_leads_each_line_with_its_host() {
        let lines = render(&answer(Exit::Ok, &["session a", "session b"]), false);
        assert_eq!(lines, ["box  session a", "box  session b"]);
    }

    #[test]
    fn a_host_that_is_down_is_one_line_with_its_reason() {
        let lines = render(
            &answer(Exit::Unreachable, &["no address", "  /x: gone"]),
            false,
        );
        assert_eq!(lines, ["box  unreachable: no address;   /x: gone"]);
        assert_eq!(status(Exit::Failed), "failed");
        assert_eq!(status(Exit::TimedOut), "unreachable");
    }

    #[test]
    fn json_is_one_object_per_host() {
        let up = render(&answer(Exit::Ok, &[r#"{"a":1}"#]), true);
        assert_eq!(up, [r#"{"entries":[{"a":1}],"host":"box","status":"ok"}"#]);
        let down = render(&answer(Exit::Unreachable, &["gone"]), true);
        assert_eq!(
            down,
            [r#"{"error":"gone","host":"box","status":"unreachable"}"#]
        );
    }
}
