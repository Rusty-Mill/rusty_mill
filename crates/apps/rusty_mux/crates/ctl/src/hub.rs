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

/// How long past its deadline a host that ignores it is waited for.
const GRACE: Duration = Duration::from_secs(1);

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
    let deadline = Instant::now().checked_add(HOST_PATIENCE);
    let stop = deadline.map_or_else(|| stop.clone(), |d| stop.sooner(d));
    let (sent, received) = std::sync::mpsc::channel();
    for (index, name) in names.iter().enumerate() {
        let (name, env, stop, sent) = ((*name).to_owned(), env.clone(), stop.clone(), sent.clone());
        // Detached: a connect that ignores the deadline (DNS, a TLS probe)
        // must not hold the listing; the process ends it.
        let spawned = std::thread::Builder::new()
            .name("hub-host".into())
            .spawn(move || {
                let _gone = sent.send((index, ask(&name, &env, json, &stop)));
            });
        if let Err(e) = spawned {
            return crate::report(err, Exit::Failed, &format!("cannot ask hosts: {e}"));
        }
    }
    drop(sent);
    // A host that has not answered a second past its deadline is down.
    let give_up = deadline.map(|d| d + GRACE);
    let mut slots: Vec<Option<Answer>> = names.iter().map(|_| None).collect();
    while slots.iter().any(Option::is_none) {
        let wait = give_up.map_or(Duration::from_secs(3600), |d| {
            d.saturating_duration_since(Instant::now())
        });
        match received.recv_timeout(wait) {
            Ok((index, answer)) => slots[index] = Some(answer),
            Err(_) => break,
        }
    }
    let answers: Vec<Answer> = slots
        .into_iter()
        .zip(&names)
        .map(|(slot, name)| {
            slot.unwrap_or_else(|| Answer {
                host: (*name).to_owned(),
                exit: Exit::Unreachable,
                lines: vec![format!("no answer within {} s", HOST_PATIENCE.as_secs())],
            })
        })
        .collect();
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
                    // Not the `{"method":"list","ok":true}` closing record.
                    .filter(|v| v.get("kind").is_some())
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
        let up = render(
            &answer(
                Exit::Ok,
                &[r#"{"kind":"session"}"#, r#"{"method":"list","ok":true}"#],
            ),
            true,
        );
        assert_eq!(
            up,
            [r#"{"entries":[{"kind":"session"}],"host":"box","status":"ok"}"#]
        );
        let down = render(&answer(Exit::Unreachable, &["gone"]), true);
        assert_eq!(
            down,
            [r#"{"error":"gone","host":"box","status":"unreachable"}"#]
        );
    }
}
