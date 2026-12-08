//! Hold on exit (C78): a block launched with `hold` stays once its program
//! exits, read-only with its last screen, listed as exited, until it is
//! closed. Unix only: the scripts are `/bin/sh`.

#![cfg(unix)]

mod common;

use common::{Client, PATIENCE, start_server, window_for};
use rusty_mux_core::{BlockId, Size};
use rusty_mux_proto::schema::Value;
use rusty_mux_proto::{Entry, Features, Launch, Message, Program};

const HOLDING: Features = Features::CHECKPOINT_V6
    .union(Features::LAUNCH)
    .union(Features::INSPECT)
    .union(Features::BLOCK_CALL)
    .union(Features::TERMINAL_SHELL)
    .union(Features::HOLD);

fn launch(script: &str, hold: bool) -> Launch {
    Launch {
        program: Some(Program {
            command: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
        }),
        hold,
        ..Launch::default()
    }
}

fn create(client: &mut Client, launch: Launch) -> Vec<Message> {
    let window = window_for(client);
    let size = Size::new(80, 24).expect("size");
    client.answer(|req| Message::CreateBlock {
        req,
        window,
        size,
        launch,
    })
}

fn created(answer: &[Message]) -> BlockId {
    match answer {
        [
            ..,
            Message::Done {
                created: Some(id), ..
            },
        ] => BlockId::from_uuid(*id),
        other => panic!("not created: {other:?}"),
    }
}

/// The block's listing entry's exited mark; `None` once it is gone.
fn exited(client: &mut Client, block: BlockId) -> Option<bool> {
    client
        .answer(|req| Message::List { req })
        .into_iter()
        .find_map(|m| match m {
            Message::Entry {
                entry: Entry::Block {
                    block: b, exited, ..
                },
                ..
            } if b == block => Some(exited),
            _ => None,
        })
}

/// Waits until the listing says the block's program has exited.
fn wait_exited(client: &mut Client, block: BlockId) {
    let deadline = std::time::Instant::now() + PATIENCE;
    while exited(client, block) != Some(true) {
        assert!(std::time::Instant::now() < deadline, "never exited");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn call(client: &mut Client, block: BlockId, method: &str) -> Vec<Message> {
    let args: Vec<(String, Value)> = match method {
        "terminal.format" => vec![("history".into(), Value::Lines(0))],
        _ => Vec::new(),
    };
    let method = method.to_owned();
    client.answer(move |req| Message::BlockCall {
        req,
        block,
        method,
        args,
    })
}

fn text(answer: &[Message]) -> String {
    match answer {
        [Message::Text { text, .. }] => text.clone(),
        other => panic!("expected Text, got {other:?}"),
    }
}

#[test]
fn a_held_block_keeps_its_screen_after_its_program_exits() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    let block = created(&create(&mut client, launch("echo HELD-OUT; exit 3", true)));
    wait_exited(&mut client, block);

    let screen = text(&call(&mut client, block, "terminal.format"));
    assert!(screen.contains("HELD-OUT"), "{screen}");
    let shell = text(&call(&mut client, block, "terminal.shell"));
    assert!(shell.contains("activity\texited"), "{shell}");

    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    assert!(client.text(block).contains("HELD-OUT"), "attach shows it");
    client.request(|req| Message::AcquireLease { req, block });
    client.send(&Message::Input {
        req: 900,
        block,
        data: b"x".to_vec(),
    });
    let refused = loop {
        match client.recv() {
            Message::Failed {
                req: 900, reason, ..
            } => break reason,
            Message::Done { req: 900, .. } => panic!("input to an exited block taken"),
            _ => {}
        }
    };
    assert!(refused.contains("its program has exited"), "{refused}");

    client.request(|req| Message::CloseBlock { req, block });
    assert_eq!(exited(&mut client, block), None, "closed");
}

#[test]
fn an_unheld_block_still_closes_and_a_running_one_is_not_exited() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    let running = created(&create(&mut client, launch("sleep 30", true)));
    assert_eq!(exited(&mut client, running), Some(false));
    let gone = created(&create(&mut client, launch("exit 0", false)));
    let deadline = std::time::Instant::now() + PATIENCE;
    while exited(&mut client, gone).is_some() {
        assert!(std::time::Instant::now() < deadline, "never closed");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_held_launch_needs_the_feature() {
    let socket = start_server();
    let plain = Features::CHECKPOINT_V6.union(Features::LAUNCH);
    let mut client = Client::connect_with(&socket, plain, None);
    let answer = create(&mut client, launch("true", true));
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("requires feature bits")),
        "{answer:?}"
    );
}

fn rerun(client: &mut Client, block: BlockId) -> Vec<Message> {
    client.answer(|req| Message::BlockCall {
        req,
        block,
        method: "terminal.rerun".into(),
        args: Vec::new(),
    })
}

/// A re-run once the last run has finished ending. The listing marks a
/// block exited at its hang-up, before its program is reaped, and a re-run
/// is refused until then.
fn rerun_once_reaped(client: &mut Client, block: BlockId) -> Vec<Message> {
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        let answer = rerun(client, block);
        let unreaped = matches!(answer.as_slice(),
            [Message::Failed { reason, .. }] if reason.contains("not finished ending"));
        if !unreaped || std::time::Instant::now() >= deadline {
            return answer;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
fn wait_screen(client: &mut Client, block: BlockId, want: &str) -> String {
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        let screen = text(&call(client, block, "terminal.format"));
        if screen.contains(want) {
            return screen;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never showed {want}: {screen}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_held_block_is_re_run_under_the_lease_and_keeps_its_screen() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    let block = created(&create(&mut client, launch("echo FIRST-RUN; exit 0", true)));
    wait_exited(&mut client, block);
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);

    // No lease, no re-run.
    let refused = rerun(&mut client, block);
    assert!(
        matches!(refused.as_slice(), [Message::Failed { reason, .. }] if !reason.contains("launched") && !reason.contains("running")),
        "{refused:?}"
    );

    client.request(|req| Message::AcquireLease { req, block });
    let done = rerun_once_reaped(&mut client, block);
    assert!(
        matches!(done.as_slice(), [Message::Done { .. }]),
        "{done:?}"
    );
    // The command ran again; the first run's output and a line stay.
    let screen = wait_screen(&mut client, block, "-- re-run at");
    assert!(screen.contains("FIRST-RUN"), "{screen}");
    wait_exited(&mut client, block);
    let shown = text(&call(&mut client, block, "terminal.format"));
    assert_eq!(shown.matches("FIRST-RUN").count(), 2, "{shown}");
}

/// The block starts again in the directory it was launched in, which its
/// workspace holds, even if that path now names another directory.
#[cfg(target_os = "linux")]
#[test]
fn a_re_run_starts_in_the_launch_directory_the_workspace_holds() {
    let base = std::env::temp_dir().join(format!("rusty-mux-rerun-cwd-{}", std::process::id()));
    let (orig, moved) = (base.join("orig"), base.join("moved"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&orig).unwrap();
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    let mut spec = launch("echo ran >> marker; exit 0", true);
    spec.cwd = Some(orig.to_string_lossy().into_owned());
    let block = created(&create(&mut client, spec));
    wait_exited(&mut client, block);
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    client.request(|req| Message::AcquireLease { req, block });

    // The launch path now names a different directory.
    std::fs::rename(&orig, &moved).unwrap();
    std::fs::create_dir(&orig).unwrap();
    let done = rerun_once_reaped(&mut client, block);
    assert!(
        matches!(done.as_slice(), [Message::Done { .. }]),
        "{done:?}"
    );
    wait_screen(&mut client, block, "-- re-run at");
    wait_exited(&mut client, block);
    let marked = std::fs::read_to_string(moved.join("marker")).unwrap_or_default();
    assert_eq!(marked.lines().count(), 2, "{marked:?}");
    assert!(!orig.join("marker").exists());
    let _ = std::fs::remove_dir_all(&base);
}

/// A rename of the launch directory, with nothing put in its place, does
/// not stop the re-run: it goes on in the held directory.
#[cfg(target_os = "linux")]
#[test]
fn a_re_run_follows_the_held_directory_when_the_launch_path_is_gone() {
    let base = std::env::temp_dir().join(format!("rusty-mux-rerun-gone-{}", std::process::id()));
    let (orig, moved) = (base.join("orig"), base.join("moved"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&orig).unwrap();
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    let mut spec = launch("echo ran >> marker; exit 0", true);
    spec.cwd = Some(orig.to_string_lossy().into_owned());
    let block = created(&create(&mut client, spec));
    wait_exited(&mut client, block);
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    client.request(|req| Message::AcquireLease { req, block });

    std::fs::rename(&orig, &moved).unwrap();
    assert!(!orig.exists());
    let done = rerun_once_reaped(&mut client, block);
    assert!(
        matches!(done.as_slice(), [Message::Done { .. }]),
        "{done:?}"
    );
    wait_screen(&mut client, block, "-- re-run at");
    wait_exited(&mut client, block);
    let marked = std::fs::read_to_string(moved.join("marker")).unwrap_or_default();
    assert_eq!(marked.lines().count(), 2, "{marked:?}");
    assert!(!orig.exists(), "the old path was not recreated");
    let _ = std::fs::remove_dir_all(&base);
}

/// A re-run starts where the shell last reported being (OSC 7, D375), not
/// where it was launched; a report that names no directory falls back to
/// the launch directory.
#[test]
fn a_re_run_starts_where_the_shell_last_reported_being() {
    for (report, in_sub) in [("$PWD/sub", true), ("/no/such/dir", false)] {
        let base = std::env::temp_dir().join(format!(
            "rusty-mux-rerun-osc7-{}-{in_sub}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        let socket = start_server();
        let mut client = Client::connect_with(&socket, HOLDING, None);
        let script =
            format!("printf '\\033]7;file://%s\\033\\\\' \"{report}\"; echo ran >> marker; exit 0");
        let mut spec = launch(&script, true);
        spec.cwd = Some(base.to_string_lossy().into_owned());
        let block = created(&create(&mut client, spec));
        wait_exited(&mut client, block);
        client.request(|req| Message::Attach { req, block });
        client.wait_ready(block);
        client.request(|req| Message::AcquireLease { req, block });
        let done = rerun_once_reaped(&mut client, block);
        assert!(
            matches!(done.as_slice(), [Message::Done { .. }]),
            "{done:?}"
        );
        wait_screen(&mut client, block, "-- re-run at");
        wait_exited(&mut client, block);
        let lines = |d: &std::path::Path| {
            std::fs::read_to_string(d.join("marker")).map_or(0, |m| m.lines().count())
        };
        let (launch_dir, sub) = (lines(&base), lines(&base.join("sub")));
        assert_eq!(
            (launch_dir, sub),
            if in_sub { (1, 1) } else { (2, 0) },
            "{report}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[test]
fn a_running_block_is_not_re_run() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    let block = created(&create(&mut client, launch("sleep 30", true)));
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    client.request(|req| Message::AcquireLease { req, block });
    let answer = rerun(&mut client, block);
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("still running")),
        "{answer:?}"
    );
}

#[test]
fn a_block_whose_output_ended_before_its_program_is_not_re_run_until_reaped() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    // Closing its terminal ends the block's output (the hang-up) while the
    // program lives on: the window between hang-up and reap.
    let block = created(&create(
        &mut client,
        launch("trap '' HUP; exec >&- 2>&- <&-; sleep 2", true),
    ));
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    client.request(|req| Message::AcquireLease { req, block });
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        let answer = rerun(&mut client, block);
        match answer.as_slice() {
            [Message::Failed { reason, .. }] if reason.contains("not finished ending") => break,
            [Message::Failed { reason, .. }] if reason.contains("still running") => {}
            other => panic!("expected a refusal naming the unfinished run: {other:?}"),
        }
        assert!(std::time::Instant::now() < deadline, "never hung up");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Once reaped and announced, the same call goes through.
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        let answer = rerun(&mut client, block);
        match answer.as_slice() {
            [Message::Done { .. }] => break,
            [Message::Failed { reason, .. }] if reason.contains("not finished ending") => {}
            other => panic!("{other:?}"),
        }
        assert!(std::time::Instant::now() < deadline, "never reaped");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_block_launched_with_its_own_environment_is_not_re_run_whatever_it_says_it_is() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING.union(Features::AGENT_LAUNCH), None);
    // No `agent` metadata: the launch's environment is what marks it.
    let mut own = launch("exit 0", true);
    own.env = Some(vec![("PATH".into(), "/usr/bin:/bin".into())]);
    let block = created(&create(&mut client, own));
    wait_exited(&mut client, block);
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    client.request(|req| Message::AcquireLease { req, block });
    let answer = rerun(&mut client, block);
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("from its card")),
        "{answer:?}"
    );
}

#[test]
fn a_client_without_hold_cannot_re_run() {
    let socket = start_server();
    let mut holder = Client::connect_with(&socket, HOLDING, None);
    let block = created(&create(&mut holder, launch("exit 0", true)));
    wait_exited(&mut holder, block);
    let mut plain = Client::connect_with(
        &socket,
        Features::CHECKPOINT_V6
            .union(Features::BLOCK_CALL)
            .union(Features::INSPECT),
        None,
    );
    let answer = rerun(&mut plain, block);
    assert!(
        matches!(answer.as_slice(), [Message::Failed { .. }]),
        "{answer:?}"
    );
}

#[test]
fn a_re_run_takes_no_arguments() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    let block = created(&create(&mut client, launch("exit 0", true)));
    wait_exited(&mut client, block);
    let answer = client.answer(|req| Message::BlockCall {
        req,
        block,
        method: "terminal.rerun".into(),
        args: vec![("x".into(), Value::Flag(true))],
    });
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("no arguments")),
        "{answer:?}"
    );
}

const OWNING: Features = HOLDING
    .union(Features::OWNERSHIP)
    .union(Features::INPUT_GATE);

/// An owned, held block whose program has exited, and its owner.
fn ended_owned_block(owner: &mut Client) -> BlockId {
    let mut own = launch("exit 0", true);
    own.own = true;
    let block = created(&create(owner, own));
    wait_exited(owner, block);
    owner.request(|req| Message::Attach { req, block });
    owner.wait_ready(block);
    owner.request(|req| Message::AcquireLease { req, block });
    block
}

/// `terminal.rerun` with `resume`, retried while the last run finishes
/// ending: its answer, and a request passed on to this client before it.
fn rerun_resume(
    client: &mut Client,
    block: BlockId,
    resume: bool,
) -> (
    Vec<Message>,
    Option<(BlockId, rusty_mux_core::ClientId, bool)>,
) {
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        let req = 700;
        client.send(&Message::BlockCall {
            req,
            block,
            method: "terminal.rerun".into(),
            args: vec![("resume".into(), Value::Flag(resume))],
        });
        let (mut answer, mut asked) = (Vec::new(), None);
        loop {
            match client.recv() {
                Message::RerunRequested {
                    block,
                    client,
                    resume,
                    ..
                } => asked = Some((block, client, resume)),
                m @ (Message::Done { req: 700, .. } | Message::Failed { req: 700, .. }) => {
                    answer.push(m);
                    break;
                }
                _ => {}
            }
        }
        let waiting = answer.iter().any(
            |m| matches!(m, Message::Failed { reason, .. } if reason.contains("not finished ending")),
        );
        assert!(
            std::time::Instant::now() < deadline,
            "never finished ending"
        );
        if !waiting {
            return (answer, asked);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn an_agents_block_re_run_is_passed_to_its_owner() {
    let socket = start_server();
    let mut owner = Client::connect_with(&socket, OWNING.union(Features::RERUN_REQUESTS), None);
    let block = ended_owned_block(&mut owner);
    let (answer, asked) = rerun_resume(&mut owner, block, true);
    assert!(
        matches!(answer.as_slice(), [Message::Done { .. }]),
        "{answer:?}"
    );
    let asked = asked.expect("told");
    assert_eq!(asked, (block, owner.id(), true));
}

#[test]
fn an_agents_block_re_run_without_a_listening_owner_names_the_card() {
    let socket = start_server();
    let mut owner = Client::connect_with(&socket, OWNING, None);
    let block = ended_owned_block(&mut owner);
    let (answer, _) = rerun_resume(&mut owner, block, false);
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("from its card")),
        "{answer:?}"
    );
}

#[test]
fn resume_is_only_for_an_agents_block() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, HOLDING, None);
    let block = created(&create(&mut client, launch("exit 0", true)));
    wait_exited(&mut client, block);
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    client.request(|req| Message::AcquireLease { req, block });
    let (answer, _) = rerun_resume(&mut client, block, true);
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("no arguments")),
        "{answer:?}"
    );
}

/// One `terminal.rerun` try: its answer, and whether the owner was told.
fn rerun_try(client: &mut Client, block: BlockId, req: u64) -> Message {
    client.send(&Message::BlockCall {
        req,
        block,
        method: "terminal.rerun".into(),
        args: Vec::new(),
    });
    loop {
        match client.recv() {
            m @ (Message::Done { req: r, .. } | Message::Failed { req: r, .. }) if r == req => {
                return m;
            }
            _ => {}
        }
    }
}

#[test]
fn a_re_run_is_refused_while_the_owner_is_in_its_takeover_grace() {
    let socket = start_server();
    let mut owner = Client::connect_with(
        &socket,
        OWNING
            .union(Features::RERUN_REQUESTS)
            .union(Features::TAKEOVER),
        None,
    );
    let block = ended_owned_block(&mut owner);
    owner.request(|req| Message::ReleaseLease { req, block });
    let mut peer = Client::connect_with(&socket, HOLDING, None);
    peer.request(|req| Message::Attach { req, block });
    peer.wait_ready(block);
    peer.request(|req| Message::AcquireLease { req, block });
    let takeover = rusty_mux_proto::Takeover {
        client: owner.id(),
        token: owner.token.expect("a token"),
    };
    drop(owner);
    // The server notices the hang-up on its own time: until then the owner
    // still has an outbox, and a request may be told to it in vain.
    let deadline = std::time::Instant::now() + PATIENCE;
    let mut req = 800;
    let reason = loop {
        req += 1;
        match rerun_try(&mut peer, block, req) {
            Message::Failed { reason, .. } if reason.contains("can't be asked now") => {
                break reason;
            }
            Message::Failed { reason, .. } if reason.contains("not finished ending") => {}
            Message::Done { .. } => {}
            other => panic!("{other:?}"),
        }
        assert!(std::time::Instant::now() < deadline, "never refused");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(reason.contains("owner_unreachable"), "{reason}");

    // Back inside the grace, the owner is told again.
    let mut back = Client::taking_over(
        &socket,
        OWNING
            .union(Features::RERUN_REQUESTS)
            .union(Features::TAKEOVER),
        None,
        Some(takeover),
    );
    req += 1;
    assert!(matches!(
        rerun_try(&mut peer, block, req),
        Message::Done { .. }
    ));
    loop {
        if let Message::RerunRequested { block: asked, .. } = back.recv() {
            assert_eq!(asked, block);
            break;
        }
    }
}

const SUPERVISING: Features = Features::RERUN_REQUESTS.union(Features::RERUN_SUPERVISOR);

/// An owned agent's block that has ended, for card `card`.
fn ended_agent_block(owner: &mut Client, card: &str) -> BlockId {
    let mut own = launch("exit 0", true);
    own.own = true;
    own.agent = Some(rusty_mux_proto::AgentMeta {
        agent: "claude-builder".into(),
        role: "builder".into(),
        card: card.into(),
    });
    let block = created(&create(owner, own));
    wait_exited(owner, block);
    owner.request(|req| Message::Attach { req, block });
    owner.wait_ready(block);
    owner.request(|req| Message::AcquireLease { req, block });
    block
}

#[test]
fn a_re_run_with_no_owner_to_ask_goes_to_the_supervisor_with_the_card() {
    let socket = start_server();
    // The owner never negotiated re-run requests, so it can't be asked.
    let mut owner = Client::connect_with(&socket, OWNING.union(Features::AGENT_META), None);
    let mut supervisor = Client::connect_with(&socket, SUPERVISING, None);
    let block = ended_agent_block(&mut owner, "1635");
    let (answer, _) = rerun_resume(&mut owner, block, true);
    assert!(
        matches!(answer.as_slice(), [Message::Done { .. }]),
        "{answer:?}"
    );
    loop {
        if let Message::RerunRequested {
            block: asked,
            client,
            resume,
            card,
            ..
        } = supervisor.recv()
        {
            assert_eq!((asked, client, resume), (block, owner.id(), true));
            assert_eq!(card, "1635");
            break;
        }
    }
}

#[test]
fn a_listening_owner_is_asked_before_the_supervisor() {
    let socket = start_server();
    let mut owner = Client::connect_with(
        &socket,
        OWNING
            .union(Features::RERUN_REQUESTS)
            .union(Features::AGENT_META),
        None,
    );
    let _supervisor = Client::connect_with(&socket, SUPERVISING, None);
    let block = ended_agent_block(&mut owner, "1635");
    let (answer, asked) = rerun_resume(&mut owner, block, false);
    assert!(
        matches!(answer.as_slice(), [Message::Done { .. }]),
        "{answer:?}"
    );
    assert_eq!(asked.map(|a| a.0), Some(block), "the owner was told");
}

/// Only an agent's block has a card to run again: an owned command's
/// re-run is refused, not passed to the supervisor (D399).
#[test]
fn a_command_s_re_run_is_not_passed_to_the_supervisor() {
    let socket = start_server();
    let mut owner = Client::connect_with(&socket, OWNING, None);
    let _supervisor = Client::connect_with(&socket, SUPERVISING, None);
    let block = ended_owned_block(&mut owner);
    let (answer, _) = rerun_resume(&mut owner, block, false);
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("from its card")),
        "{answer:?}"
    );
}

#[test]
fn a_supervisor_that_did_not_negotiate_both_features_is_not_asked() {
    let socket = start_server();
    let mut owner = Client::connect_with(&socket, OWNING.union(Features::AGENT_META), None);
    let _only_supervisor = Client::connect_with(&socket, Features::RERUN_SUPERVISOR, None);
    let block = ended_agent_block(&mut owner, "1635");
    let (answer, _) = rerun_resume(&mut owner, block, false);
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("from its card")),
        "{answer:?}"
    );
}
