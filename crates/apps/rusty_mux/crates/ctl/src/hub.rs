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
    let names: Vec<String> = names.into_iter().map(str::to_owned).collect();
    // Each host gets its own deadline, inside the caller's.
    let hosts_stop = match Instant::now().checked_add(HOST_PATIENCE) {
        Some(deadline) => stop.sooner(deadline),
        None => stop.clone(),
    };
    let env = env.clone();
    let answers = collect(&names, stop, HOST_PATIENCE + GRACE, move |name| {
        ask(name, &env, json, &hosts_stop)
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

/// How often the collector looks at the caller's stop.
const POLL: Duration = Duration::from_millis(50);

/// `ask` for each of `names` on a thread of its own, in `names` order. The
/// collector gives up on a host that has not answered within `patience`
/// (counted from before the first thread starts), or once the caller's
/// `stop` says so (its deadline passed, or cancelled), whichever is first,
/// starting no more threads then: a worker stuck in a connect that ignores
/// its deadline is left to the process's end, and the host shows as
/// unreachable with the reason. Answers already in are kept.
fn collect(
    names: &[String],
    stop: &Stop,
    patience: Duration,
    ask: impl Fn(&str) -> Answer + Send + Sync + 'static,
) -> Vec<Answer> {
    let give_up = Instant::now().checked_add(patience);
    let late = || give_up.is_some_and(|d| Instant::now() >= d);
    let ask = std::sync::Arc::new(ask);
    let (sent, received) = std::sync::mpsc::channel();
    let mut slots: Vec<Option<Answer>> = names.iter().map(|_| None).collect();
    let mut why = format!("no answer within {} s", patience.as_secs());
    for (index, name) in names.iter().enumerate() {
        if let Err(e) = stop.check() {
            why = e.to_string();
            break;
        }
        if late() {
            break;
        }
        let (name, ask, sent) = (name.clone(), ask.clone(), sent.clone());
        let spawned = std::thread::Builder::new()
            .name("hub-host".into())
            .spawn(move || {
                let _gone = sent.send((index, ask(&name)));
            });
        if let Err(e) = spawned {
            why = format!("cannot ask hosts: {e}");
            break;
        }
    }
    drop(sent);
    let mut keep = |message: Option<(usize, Answer)>| {
        if let Some((index, answer)) = message {
            slots[index] = Some(answer);
        }
    };
    while !stop.check().is_err() && !late() {
        match received.recv_timeout(POLL) {
            Ok(message) => keep(Some(message)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            // Every worker has sent, or none started.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Err(e) = stop.check() {
        why = e.to_string();
    }
    // What is already in the channel still counts.
    while let Ok(message) = received.try_recv() {
        keep(Some(message));
    }
    slots
        .into_iter()
        .zip(names)
        .map(|(slot, name)| {
            slot.unwrap_or_else(|| Answer {
                host: name.clone(),
                exit: Exit::Unreachable,
                lines: vec![why.clone()],
            })
        })
        .collect()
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

    fn names() -> Vec<String> {
        vec!["fast".into(), "stuck".into()]
    }

    /// A synthetic worker: `stuck` sleeps far past any deadline.
    fn worker(name: &str) -> Answer {
        if name == "stuck" {
            std::thread::sleep(Duration::from_secs(30));
        }
        answer(Exit::Ok, &["session a"])
    }

    #[test]
    fn a_shorter_caller_deadline_ends_the_wait_for_a_stuck_host() {
        let started = Instant::now();
        let stop = Stop::after(Duration::from_millis(200));
        let got = collect(&names(), &stop, Duration::from_secs(10), worker);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(got[0].exit, Exit::Ok);
        assert_eq!(got[1].exit, Exit::Unreachable);
        assert!(got[1].lines[0].contains("deadline"), "{:?}", got[1].lines);
    }

    #[test]
    fn cancelling_ends_the_wait_for_a_stuck_host() {
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = cancelled.clone();
        let stop = Stop::default().or_when(move || flag.load(std::sync::atomic::Ordering::SeqCst));
        let flip = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let started = Instant::now();
        let got = collect(&names(), &stop, Duration::from_secs(10), worker);
        flip.join().expect("flip");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(got[1].exit, Exit::Unreachable);
        assert!(got[1].lines[0].contains("cancelled"), "{:?}", got[1].lines);
    }

    #[test]
    fn an_answer_already_in_is_kept_when_the_caller_stops() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        // The stop trips only once the fast worker has finished, so the
        // answer is queued (or about to be) whatever the scheduler does.
        let done = Arc::new(AtomicBool::new(false));
        let (seen, mark) = (done.clone(), done.clone());
        let stop = Stop::default().or_when(move || {
            let tripped = seen.load(Ordering::SeqCst);
            if tripped {
                std::thread::sleep(Duration::from_millis(150));
            }
            tripped
        });
        let got = collect(&names(), &stop, Duration::from_secs(10), move |name| {
            let a = worker(name);
            mark.store(true, Ordering::SeqCst);
            a
        });
        assert_eq!(got[0].exit, Exit::Ok, "{:?}", got[0].lines);
        assert_eq!(got[1].exit, Exit::Unreachable);
    }

    #[test]
    fn no_worker_starts_once_the_caller_has_stopped() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let started = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = started.clone();
        let stop = Stop::default().or_when(|| true);
        let got = collect(&names(), &stop, Duration::from_secs(10), move |name| {
            counted.fetch_add(1, Ordering::SeqCst);
            worker(name)
        });
        assert_eq!(started.load(Ordering::SeqCst), 0);
        assert!(got.iter().all(|a| a.exit == Exit::Unreachable));
        assert!(got[0].lines[0].contains("cancelled"), "{:?}", got[0].lines);
    }

    #[test]
    fn a_host_past_its_own_patience_is_down_and_the_rest_answer() {
        let started = Instant::now();
        let got = collect(
            &names(),
            &Stop::default(),
            Duration::from_millis(200),
            worker,
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(got[0].exit, Exit::Ok);
        assert_eq!(got[1].lines, ["no answer within 0 s"]);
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
