//! `supervise COMMAND [ARG]...`: tells the server it supervises re-runs
//! (card #1635, D641) and runs COMMAND once for each `RerunRequested` it is
//! sent, for a block whose owner can no longer be asked.
//!
//! It holds no keys and starts no agent itself: COMMAND is what the user
//! points at the orchestrator (a script that runs `rusty_orch builder
//! rerun` with its flags). Each run gets `RUSTY_MUX_BLOCK`,
//! `RUSTY_MUX_CARD` (the agent's card, empty when the block names none) and
//! `RUSTY_MUX_RESUME` (`1` or `0`), and who asked, `RUSTY_MUX_PRINCIPAL`
//! (the account's stable id, such as `uid:1000`) and `RUSTY_MUX_CLIENT`, in
//! its environment. It checks none of them: the orchestrator decides (D33
//! treats an agent's request and a person's differently; D400). A re-run may take
//! as long as the agent does, so it is not waited for: a thread reaps it.
//! One JSON line per `rerun-started`, `rerun-failed` (COMMAND could not
//! start) and `rerun-finished` (with the exit `status`, null when a signal
//! ended it) goes to stdout. COMMAND's own stdout goes to this process's
//! stderr and its stdin is empty, so stdout holds those lines alone. While a
//! run for a block has not ended, another request for that block is not
//! started: a `rerun-skipped` line says so. Needs the server's own account;
//! others are never sent a request. Exits [`Exit::Unreachable`] when the
//! connection ends, once the commands still running have ended and been
//! reported: run it under a supervisor that restarts it.

use std::collections::HashSet;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use rusty_json::{Map, Value};
use rusty_mux_proto::older::Older;
use rusty_mux_proto::{Features, Message};

use crate::conn::{Conn, connect};
use crate::{Exit, Failure, Stop};

/// What the server must grant for a request to ever arrive.
const NEEDED: Features = Features::RERUN_REQUESTS.union(Features::RERUN_SUPERVISOR);

/// One request: the block, its agent's card, whether to resume, and who
/// asked (the account's stable id and its connection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) block: String,
    pub(crate) card: String,
    pub(crate) resume: bool,
    pub(crate) principal: String,
    pub(crate) client: String,
}

pub(crate) fn run(socket: &Path, program: &[String]) -> Result<Exit, Failure> {
    if program.is_empty() {
        return Err(Failure::Failed("supervise needs a command".into()));
    }
    let stream = connect(socket, &Stop::default())?;
    let mut conn = Conn::new(stream, Stop::default());
    conn.send(&Message::Hello {
        lazy_images: false,
        version: Some(rusty_mux_proto::VERSION.into()),
        features: NEEDED,
        resume: None,
        takeover: None,
    })?;
    let Message::Welcome {
        version, features, ..
    } = conn.recv()?
    else {
        return Err(Failure::Failed("expected Welcome".into()));
    };
    if let Some(older) = Older::check(NEEDED, features, version.as_deref()) {
        eprintln!("rusty-mux-ctl: {}", older.line("the server"));
    }
    if !features.contains(NEEDED) {
        return Err(Failure::Failed(format!(
            "the server cannot send re-run requests to a supervisor: needs feature bits {:#x}",
            NEEDED.bits()
        )));
    }
    let running = Running::default();
    loop {
        match conn.recv() {
            Ok(Message::RerunRequested {
                block,
                client,
                principal,
                resume,
                card,
            }) => start(
                program,
                &running,
                &Ask {
                    block: block.to_string(),
                    card,
                    resume,
                    principal: principal.id().to_owned(),
                    client: client.to_string(),
                },
            ),
            Ok(_) => {}
            Err(_) => {
                // A command may outlive the connection: stay to reap it and
                // say how it ended, so a restart never starts a second one
                // beside it unseen.
                running.wait_idle();
                return Ok(Exit::Unreachable);
            }
        }
    }
}

/// The blocks whose run has started and not yet ended: a request for one
/// of them is skipped, so repeated requests never stack up runs.
#[derive(Debug, Default, Clone)]
struct Running(Arc<Mutex<HashSet<String>>>);

impl Running {
    /// Marks `block` running; false when it already was.
    fn claim(&self, block: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(block.to_owned())
    }

    /// Returns once no run is left.
    fn wait_idle(&self) {
        while !self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
        {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    fn release(&self, block: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(block);
    }
}

/// Starts COMMAND for `ask` and a thread that reports how it ended.
fn start(program: &[String], running: &Running, ask: &Ask) {
    if !running.claim(&ask.block) {
        say(&line(
            "rerun-skipped",
            ask,
            [("reason", Value::from("a run for this block has not ended"))],
        ));
        return;
    }
    let mut command = command(program, ask);
    match command.spawn() {
        Ok(mut child) => {
            say(&line(
                "rerun-started",
                ask,
                [("pid", Value::from(u64::from(child.id())))],
            ));
            let ask = ask.clone();
            let running = running.clone();
            std::thread::spawn(move || {
                let status = child.wait().ok().and_then(|s| s.code());
                say(&line(
                    "rerun-finished",
                    &ask,
                    [(
                        "status",
                        status.map_or(Value::Null, |c| Value::from(i64::from(c))),
                    )],
                ));
                // After the line, so `wait_idle` returns only once it is out.
                running.release(&ask.block);
            });
        }
        Err(e) => {
            running.release(&ask.block);
            say(&line(
                "rerun-failed",
                ask,
                [(
                    "error",
                    Value::from(format!("{}: {e}", program[0]).as_str()),
                )],
            ));
        }
    }
}

/// COMMAND with the request in its environment, its stdin empty and its
/// stdout on this process's stderr, so it cannot break the JSON lines.
fn command(program: &[String], ask: &Ask) -> Command {
    let mut command = Command::new(&program[0]);
    command
        .args(&program[1..])
        .stdin(Stdio::null())
        .stdout(io::stderr())
        .env("RUSTY_MUX_BLOCK", &ask.block)
        .env("RUSTY_MUX_CARD", &ask.card)
        .env("RUSTY_MUX_RESUME", if ask.resume { "1" } else { "0" })
        .env("RUSTY_MUX_PRINCIPAL", &ask.principal)
        .env("RUSTY_MUX_CLIENT", &ask.client);
    command
}

fn line<const N: usize>(kind: &str, ask: &Ask, extra: [(&str, Value); N]) -> String {
    let mut map = Map::new();
    map.insert("event".into(), Value::from(kind));
    map.insert("block".into(), Value::from(ask.block.as_str()));
    map.insert("card".into(), Value::from(ask.card.as_str()));
    map.insert("resume".into(), Value::from(ask.resume));
    for (key, value) in extra {
        map.insert(key.into(), value);
    }
    Value::Object(map).to_json_string()
}

fn say(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(resume: bool) -> Ask {
        Ask {
            block: "b".into(),
            card: "1635".into(),
            resume,
            principal: "uid:1000".into(),
            client: "c".into(),
        }
    }

    #[test]
    fn the_request_is_in_the_commands_environment() {
        let program = ["/bin/true".to_owned(), "x".to_owned()];
        let c = command(&program, &ask(true));
        let env: Vec<_> = c
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(env.contains(&("RUSTY_MUX_CARD".into(), Some("1635".into()))));
        assert!(env.contains(&("RUSTY_MUX_RESUME".into(), Some("1".into()))));
        assert!(env.contains(&("RUSTY_MUX_BLOCK".into(), Some("b".into()))));
        assert!(env.contains(&("RUSTY_MUX_PRINCIPAL".into(), Some("uid:1000".into()))));
        assert!(env.contains(&("RUSTY_MUX_CLIENT".into(), Some("c".into()))));
        assert_eq!(c.get_args().collect::<Vec<_>>(), ["x"]);
    }

    #[test]
    fn a_block_runs_once_at_a_time() {
        let running = Running::default();
        assert!(running.claim("b"));
        assert!(!running.claim("b"), "a second run of the block");
        assert!(running.claim("c"), "another block is not held up");
        running.release("b");
        assert!(running.claim("b"), "free again once it ended");
    }

    #[test]
    fn wait_idle_returns_once_the_last_run_is_released() {
        let running = Running::default();
        assert!(running.claim("b"));
        assert!(!running.claim("b"), "one run per block");
        let other = running.clone();
        let t = std::thread::spawn(move || other.wait_idle());
        std::thread::sleep(std::time::Duration::from_millis(250));
        assert!(!t.is_finished(), "still running");
        running.release("b");
        t.join().expect("returns");
    }

    #[test]
    fn a_line_names_the_event_and_the_request() {
        let l = line(
            "rerun-finished",
            &ask(false),
            [("status", Value::from(0_i64))],
        );
        let v = Value::from_json_str(&l).expect("json");
        assert_eq!(v["event"].as_str(), Some("rerun-finished"));
        assert_eq!(v["card"].as_str(), Some("1635"));
        assert_eq!(v["resume"], Value::Bool(false));
    }
}
