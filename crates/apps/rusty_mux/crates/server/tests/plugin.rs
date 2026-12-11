//! Blocks of a plugin's type (C66): a program the owner configured draws the
//! block, takes its typing, and ends with it. The plugins here are `/bin/sh`
//! scripts that speak the control channel's frames with `printf`, so the
//! test needs no second binary. Unix only.

#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use common::{Client, PATIENCE, shell, start_server_with, window_for};
use rusty_mux_core::{BlockId, Size};
use rusty_mux_proto::schema::Value;
use rusty_mux_proto::{Features, Launch, Message, Program};
use rusty_mux_server::{Config, PluginDef, Plugins, serve_until};
use rusty_tokio::io::UnixListener;
use rusty_tokio::sync::oneshot;
use rusty_tokio::{Builder, LocalOptions};

const PLUGINS: Features = Features::CHECKPOINT_V6
    .union(Features::LAUNCH)
    .union(Features::BLOCK_PLUGINS);

/// Hello (SDK 1, name `x`), then a Describe of type `x` with no methods.
const ANNOUNCE: &str = "\\000\\000\\000\\013\\001\\001\\000\\000\\000\\001x\\000\\000\\000\\000\
    \\000\\000\\000\\016\\002\\000\\000\\000\\001x\\000\\000\\000\\000\\000\\000\\000\\000";

/// A plugin that announces itself, draws `hi` once its Welcome arrives, and
/// draws `typed` once one byte of input has.
fn script(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("rusty-mux-plugin-{}-{name}", std::process::id()));
    let body = format!(
        "#!/bin/sh\n\
         printf '{ANNOUNCE}'\n\
         head -c 10 >/dev/null\n\
         printf '\\000\\000\\000\\003\\003hi'\n\
         head -c 6 >/dev/null\n\
         printf '\\000\\000\\000\\006\\003typed'\n\
         cat >/dev/null\n"
    );
    std::fs::write(&path, body).expect("write the plugin");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

/// A plugin of type `x` that describes one method, `ping`, and answers a call
/// of it with `pong`.
fn callable(name: &str) -> PathBuf {
    callable_drawing(name, "")
}

/// [`callable`], drawing `drawn` once its Welcome arrives.
fn callable_drawing(name: &str, drawn: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("rusty-mux-plugin-{}-{name}", std::process::id()));
    let draw = match drawn.len() {
        0 => String::new(),
        n => format!("printf '\\000\\000\\000\\{:03o}\\003{drawn}'\n", n + 1),
    };
    let body = format!(
        "#!/bin/sh\n\
         printf '\\000\\000\\000\\013\\001\\001\\000\\000\\000\\001x\\000\\000\\000\\000'\n\
         printf '\\000\\000\\000\\034\\002\\000\\000\\000\\001x\\000\\000\\000\\000\\000\\001\\000\\000\\000\\004ping\\000\\000\\000\\000\\000\\000\\000\\000'\n\
         head -c 10 >/dev/null\n\
         {draw}\
         head -c 19 >/dev/null\n\
         printf '\\000\\000\\000\\016\\004\\000\\000\\000\\000\\001\\000\\000\\000\\004pong'\n\
         cat >/dev/null\n"
    );
    std::fs::write(&path, body).expect("write the plugin");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

/// A plugin of type `x` that describes the event `changed` and raises it with
/// the value `v` once its Welcome arrives, then raises `other`, which it did
/// not describe.
fn eventful(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("rusty-mux-plugin-{}-{name}", std::process::id()));
    let body = "#!/bin/sh\n\
         printf '\\000\\000\\000\\013\\001\\001\\000\\000\\000\\001x\\000\\000\\000\\000'\n\
         printf '\\000\\000\\000\\031\\002\\000\\000\\000\\001x\\000\\000\\000\\000\\000\\000\\000\\001\\000\\000\\000\\007changed'\n\
         head -c 10 >/dev/null\n\
         head -c 6 >/dev/null\n\
         printf '\\000\\000\\000\\021\\005\\000\\000\\000\\007changed\\000\\000\\000\\001v'\n\
         printf '\\000\\000\\000\\017\\005\\000\\000\\000\\005other\\000\\000\\000\\001v'\n\
         cat >/dev/null\n";
    std::fs::write(&path, body).expect("write the plugin");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn serving(exec: PathBuf) -> PathBuf {
    start_server_with(Config {
        plugins: Plugins::new(vec![PluginDef {
            name: "x".into(),
            exec,
        }])
        .expect("plugins"),
        ..shell()
    })
}

fn create(client: &mut Client, window: rusty_mux_core::WindowId, launch: Launch) -> Vec<Message> {
    let size = Size::new(80, 24).expect("size");
    client.answer(|req| Message::CreateBlock {
        req,
        window,
        size,
        launch,
    })
}

fn plugin_block(client: &mut Client) -> BlockId {
    plugin_block_with(client, Launch::default())
}

/// A block of type `x`, launched as `launch` says otherwise.
fn plugin_block_with(client: &mut Client, launch: Launch) -> BlockId {
    let window = window_for(client);
    let launch = Launch {
        block_type: Some("x".into()),
        ..launch
    };
    match create(client, window, launch).as_slice() {
        [
            ..,
            Message::Done {
                created: Some(id), ..
            },
        ] => BlockId::from_uuid(*id),
        other => panic!("not created: {other:?}"),
    }
}

fn reason(answer: &[Message]) -> String {
    match answer {
        [Message::Failed { reason, .. }] => reason.clone(),
        other => panic!("expected Failed, got {other:?}"),
    }
}

#[test]
fn a_plugin_draws_its_block_and_takes_typing() {
    let socket = serving(script("draws"));
    let mut client = Client::connect_with(&socket, PLUGINS, None);
    let block = plugin_block(&mut client);
    client.request(|req| Message::Attach { req, block });
    client.request(|req| Message::AcquireLease { req, block });
    client.wait_for(block, "hi");
    client.input(block, b"q");
    client.wait_for(block, "typed");
}

#[test]
fn a_plugin_that_draws_past_the_rate_limit_is_ended() {
    // A 4-byte budget: `hi` fits, the 5 bytes of `typed` do not.
    let socket = start_server_with(Config {
        plugins: Plugins::new(vec![PluginDef {
            name: "x".into(),
            exec: script("rate"),
        }])
        .expect("plugins"),
        controls: rusty_mux_server::Controls {
            input_rate: 1,
            ..Default::default()
        },
        ..shell()
    });
    let mut client = Client::connect_with(&socket, PLUGINS, None);
    let block = plugin_block(&mut client);
    client.request(|req| Message::Attach { req, block });
    client.request(|req| Message::AcquireLease { req, block });
    client.wait_for(block, "hi");
    client.input(block, b"q");
    client.wait_for(block, "faster than the rate limit");
}

#[test]
fn a_described_method_is_called_by_the_lease_holder() {
    let socket = serving(callable("calls"));
    let mut client = Client::connect_with(&socket, PLUGINS.union(Features::BLOCK_CALL), None);
    let block = plugin_block(&mut client);
    client.request(|req| Message::Attach { req, block });
    let call = |client: &mut Client, method: &str| {
        let method = method.to_owned();
        client.answer(|req| Message::BlockCall {
            req,
            block,
            method: method.clone(),
            args: Vec::new(),
        })
    };

    // Without the lease the call is refused, and the plugin never sees it.
    let refused = reason(&call(&mut client, "x.ping"));
    assert!(
        refused.contains("lease") || refused.contains("input"),
        "{refused}"
    );

    client.request(|req| Message::AcquireLease { req, block });
    match call(&mut client, "x.ping").as_slice() {
        [Message::Text { text, .. }] => assert_eq!(text, "pong"),
        other => panic!("expected pong, got {other:?}"),
    }
}

#[test]
fn a_running_plugin_is_not_archived() {
    let dir = std::env::temp_dir().join(format!("rusty-mux-plugin-archive-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("state dir");
    let socket = start_server_with(Config {
        plugins: Plugins::new(vec![PluginDef {
            name: "x".into(),
            exec: script("archive"),
        }])
        .expect("plugins"),
        state_dir: Some(dir),
        ..shell()
    });
    let features = PLUGINS
        .union(Features::INSPECT)
        .union(Features::HOLD)
        .union(Features::ARCHIVE);
    let mut client = Client::connect_with(&socket, features, None);
    let block = plugin_block(&mut client);
    let answer = client.answer(|req| Message::ArchiveBlock {
        req,
        block,
        card: Some("c".into()),
        label: Some("good".into()),
        why: Some("done".into()),
    });
    assert!(reason(&answer).contains("still running"), "{answer:?}");
}

#[test]
fn block_types_lists_what_the_plugins_describe() {
    let socket = serving(callable("types"));
    let mut client = Client::connect_with(&socket, PLUGINS, None);
    match client.answer(|req| Message::BlockTypes { req }).as_slice() {
        [Message::Text { text, .. }] => assert!(text.contains("x.ping()"), "{text}"),
        other => panic!("expected Text, got {other:?}"),
    }
    // A plugin that cannot start is listed with its reason, not hidden.
    let socket = serving(PathBuf::from("/nonexistent/plugin"));
    let mut client = Client::connect_with(&socket, PLUGINS, None);
    match client.answer(|req| Message::BlockTypes { req }).as_slice() {
        [Message::Text { text, .. }] => assert!(text.contains("x: unavailable"), "{text}"),
        other => panic!("expected Text, got {other:?}"),
    }
}

#[test]
fn a_plugins_start_calls_and_end_are_audited_without_arguments() {
    let dir = std::env::temp_dir().join(format!("rusty-mux-plugin-audit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let socket = start_server_with(Config {
        plugins: Plugins::new(vec![PluginDef {
            name: "x".into(),
            exec: callable_drawing("audited", "ready"),
        }])
        .expect("plugins"),
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, PLUGINS.union(Features::BLOCK_CALL), None);
    let block = plugin_block(&mut client);
    client.request(|req| Message::Attach { req, block });
    client.request(|req| Message::AcquireLease { req, block });
    // The server learns the plugin's methods from its first note, and a call
    // ahead of it is logged without a name. The drawing follows that note.
    client.wait_for(block, "ready");
    let answer = client.answer(|req| Message::BlockCall {
        req,
        block,
        method: "x.ping".into(),
        args: vec![(
            "secret".into(),
            rusty_mux_proto::schema::Value::Text("hunter2".into()),
        )],
    });
    assert!(
        matches!(answer.as_slice(), [Message::Text { .. }]),
        "{answer:?}"
    );
    client.request(|req| Message::CloseBlock { req, block });
    let text = audited(&dir, &["plugin-start", "plugin-call", "plugin-end"]);
    assert!(text.contains("\"method\":\"x.ping\""), "{text}");
    assert!(text.contains("\"how\":\"closed\""), "{text}");
    assert!(
        !text.contains("hunter2"),
        "an argument reached the log: {text}"
    );
}

#[test]
fn a_described_event_reaches_the_clients_that_asked_and_no_others() {
    let socket = serving(eventful("events"));
    let mut client = Client::connect_with(
        &socket,
        PLUGINS
            .union(Features::PLUGIN_EVENTS)
            .union(Features::EVENT_SEQ),
        None,
    );
    // A released client that knows plugins but not their events.
    let mut old = Client::connect_with(&socket, PLUGINS.union(Features::EVENT_SEQ), None);
    let block = plugin_block(&mut client);
    // The plugin raises its events once it is typed to, so the client is
    // attached to hear them.
    client.request(|req| Message::Attach { req, block });
    old.request(|req| Message::Attach { req, block });
    client.request(|req| Message::AcquireLease { req, block });
    client.input(block, b"q");
    let said = |client: &Client| {
        client
            .events
            .iter()
            .filter_map(|(_, e)| match e {
                rusty_mux_core::Event::PluginEvent { name, value, .. } => {
                    Some((name.clone(), value.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    while said(&client).is_empty() {
        client.recv();
    }
    // `other` was not described, so it never left the server.
    client.request(|req| Message::Sync { req });
    assert_eq!(said(&client), vec![("changed".to_owned(), "v".to_owned())]);
    old.request(|req| Message::Sync { req });
    assert!(
        said(&old).is_empty(),
        "a client that never asked for plugin events saw one"
    );
}

#[test]
fn a_method_the_plugin_did_not_describe_is_audited_without_its_name() {
    let dir = std::env::temp_dir().join(format!("rusty-mux-plugin-unnamed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let socket = start_server_with(Config {
        plugins: Plugins::new(vec![PluginDef {
            name: "x".into(),
            exec: callable_drawing("unnamed", "ready"),
        }])
        .expect("plugins"),
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, PLUGINS.union(Features::BLOCK_CALL), None);
    let block = plugin_block(&mut client);
    client.request(|req| Message::Attach { req, block });
    client.request(|req| Message::AcquireLease { req, block });
    client.wait_for(block, "ready");
    // A name the plugin never described is whatever the client typed.
    client.answer(|req| Message::BlockCall {
        req,
        block,
        method: "x.hunter2".into(),
        args: Vec::new(),
    });
    let text = audited(&dir, &["plugin-call"]);
    assert!(text.contains("\"method\":\"-\""), "{text}");
    assert!(
        !text.contains("hunter2"),
        "client input reached the log: {text}"
    );
}

/// The audit log under `dir` once it holds every one of `events`.
fn audited(dir: &std::path::Path, events: &[&str]) -> String {
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        let text = std::fs::read_to_string(dir.join("audit").join("audit.log")).unwrap_or_default();
        if events
            .iter()
            .all(|e| text.contains(&format!("\"event\":\"{e}\"")))
        {
            return text;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never audited: {text}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn a_method_the_plugin_did_not_describe_is_refused() {
    let socket = serving(callable("unknown"));
    let mut client = Client::connect_with(&socket, PLUGINS.union(Features::BLOCK_CALL), None);
    let block = plugin_block(&mut client);
    client.request(|req| Message::Attach { req, block });
    client.request(|req| Message::AcquireLease { req, block });
    let answer = client.answer(|req| Message::BlockCall {
        req,
        block,
        method: "x.nope".into(),
        args: Vec::new(),
    });
    assert!(reason(&answer).contains("no method `nope`"), "{answer:?}");
}

#[test]
fn only_a_call_of_the_blocks_own_type_reaches_its_plugin() {
    let socket = serving(callable("prefix"));
    let mut client = Client::connect_with(&socket, PLUGINS.union(Features::BLOCK_CALL), None);
    let block = plugin_block(&mut client);
    client.request(|req| Message::Attach { req, block });
    client.request(|req| Message::AcquireLease { req, block });
    let call = |client: &mut Client, method: &str, args: Vec<(String, Value)>| {
        let method = method.to_owned();
        client.answer(|req| Message::BlockCall {
            req,
            block,
            method: method.clone(),
            args: args.clone(),
        })
    };

    // A type that only starts with `x` is not `x`: the catalog refuses it.
    let other = reason(&call(&mut client, "xy.ping", Vec::new()));
    assert!(other.contains("no method `xy.ping`"), "{other}");
    // Values travel as text: a byte argument is refused before it is sent.
    let bytes = vec![("data".to_owned(), Value::Bytes(b"b".to_vec()))];
    let refused = reason(&call(&mut client, "x.ping", bytes));
    assert!(refused.contains("byte arguments"), "{refused}");
    // Neither reached the plugin: its first call is still the one it answers.
    match call(&mut client, "x.ping", Vec::new()).as_slice() {
        [Message::Text { text, .. }] => assert_eq!(text, "pong"),
        other => panic!("expected pong, got {other:?}"),
    }
}

#[test]
fn a_plugin_that_cannot_start_ends_its_block_with_the_reason() {
    let socket = serving(PathBuf::from("/nonexistent/plugin"));
    let mut client = Client::connect_with(&socket, PLUGINS.union(Features::HOLD), None);
    // Held: an unheld block can be gone before the Attach reaches it.
    let launch = Launch {
        hold: true,
        ..Launch::default()
    };
    let block = plugin_block_with(&mut client, launch);
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    // Drawn before the Attach, the line is in the screen; after, in the output.
    if !client.text(block).contains("plugin failed") {
        client.wait_for(block, "plugin failed");
    }
}

#[test]
fn a_launch_of_a_type_is_checked() {
    let socket = serving(script("checked"));
    let mut client = Client::connect_with(&socket, PLUGINS, None);
    let window = window_for(&mut client);
    let typed = |ty: &str| Launch {
        block_type: Some(ty.into()),
        ..Launch::default()
    };

    let unknown = reason(&create(&mut client, window, typed("nope")));
    assert!(
        unknown.contains("no plugin serves the type `nope`"),
        "{unknown}"
    );

    let with_program = Launch {
        program: Some(Program {
            command: "/bin/sh".into(),
            args: Vec::new(),
        }),
        ..typed("x")
    };
    let refused = reason(&create(&mut client, window, with_program));
    assert!(refused.contains("takes no program"), "{refused}");

    let with_cwd = Launch {
        cwd: Some("/".into()),
        ..typed("x")
    };
    assert!(reason(&create(&mut client, window, with_cwd)).contains("takes no program"));
}

#[test]
fn the_feature_is_needed_and_is_offered_only_with_plugins() {
    let socket = serving(script("feature"));
    let plain = Features::CHECKPOINT_V6.union(Features::LAUNCH);
    let mut old = Client::connect_with(&socket, plain, None);
    let window = window_for(&mut old);
    let launch = Launch {
        block_type: Some("x".into()),
        ..Launch::default()
    };
    let refused = reason(&create(&mut old, window, launch.clone()));
    assert!(refused.contains("requires feature bits"), "{refused}");

    // A server with no plugins never grants the bit, so asking is refused.
    let bare = start_server_with(shell());
    let mut client = Client::connect_with(&bare, PLUGINS, None);
    let window = window_for(&mut client);
    let refused = reason(&create(&mut client, window, launch));
    assert!(refused.contains("requires feature bits"), "{refused}");
}

/// A server on `state` with `config`, stopped cleanly (saving) by `stop`.
struct Server {
    socket: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    fn start(config: Config, name: &str) -> Self {
        let socket = std::env::temp_dir().join(format!(
            "rusty-mux-plugin-{}-{name}.sock",
            std::process::id()
        ));
        let (stop, stopped) = oneshot::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let bind = socket.clone();
        let thread = std::thread::spawn(move || {
            let runtime = Builder::new_current_thread()
                .build_local(&LocalOptions::default())
                .expect("runtime");
            runtime.block_on(async move {
                let listener = UnixListener::bind(&bind).expect("bind");
                ready_tx.send(()).expect("ready");
                let stop = async {
                    let _ = stopped.await;
                };
                serve_until(listener, config, None, stop)
                    .await
                    .expect("serve");
            });
        });
        ready_rx.recv_timeout(PATIENCE).expect("server bound");
        Self {
            socket,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    fn stop(self) {
        drop(self);
    }
}

/// Stops the server (which ends every block, and so every plugin), joins its
/// thread and removes the socket, on success and on unwind alike.
impl Drop for Server {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let joined = thread.join();
            let _ = std::fs::remove_file(&self.socket);
            if joined.is_err() && !std::thread::panicking() {
                panic!("server thread panicked");
            }
        }
    }
}

#[test]
fn a_plugins_block_comes_back_read_only_with_its_screen() {
    let state = std::env::temp_dir().join(format!("rusty-mux-plugin-state-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    let with_plugin = Config {
        state_dir: Some(state.clone()),
        plugins: Plugins::new(vec![PluginDef {
            name: "x".into(),
            exec: script("restore"),
        }])
        .expect("plugins"),
        ..shell()
    };

    let first = Server::start(with_plugin, "first");
    let mut client = Client::connect_with(&first.socket, PLUGINS, None);
    let block = plugin_block(&mut client);
    client.request(|req| Message::Attach { req, block });
    client.wait_for(block, "hi");
    drop(client);
    first.stop();

    // The next server has no plugin configured: the block is not started again.
    let second = Server::start(
        Config {
            state_dir: Some(state.clone()),
            ..shell()
        },
        "second",
    );
    let mut client = Client::connect_with(&second.socket, PLUGINS, None);
    client.request(|req| Message::Attach { req, block });
    client.wait_ready(block);
    assert!(client.text(block).contains("hi"), "{}", client.text(block));
    client.request(|req| Message::AcquireLease { req, block });
    let refused = reason(&client.answer(|req| Message::Input {
        req,
        block,
        data: b"q".to_vec(),
    }));
    assert!(refused.contains("read-only"), "{refused}");
    drop(client);
    second.stop();
    let _ = std::fs::remove_dir_all(&state);
}

/// The SDK's own sample plugin (`rusty-mux-block-counter`), found beside the
/// test binary's `deps` folder; built there first if `cargo test` did not.
fn counter_binary() -> PathBuf {
    // Always ask Cargo: it is a no-op when the sample is current, and a stale
    // executable would pass this test against old SDK code. Its own report of
    // where the executable went holds for any profile or target directory.
    let mut cargo = std::process::Command::new(env!("CARGO"));
    cargo.args([
        "build",
        "-q",
        "--message-format=json-render-diagnostics",
        "-p",
        "rusty_mux_block",
        "--bin",
        "rusty-mux-block-counter",
    ]);
    if !cfg!(debug_assertions) {
        cargo.arg("--release");
    }
    let out = cargo.output().expect("run cargo");
    assert!(out.status.success(), "cannot build the sample");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split("\"executable\":\"").nth(1))
        .filter_map(|r| r.split('"').next())
        .map(PathBuf::from)
        .find(|p| p.ends_with("rusty-mux-block-counter"))
        .expect("cargo did not report the sample's executable")
}

/// The whole path of C66 with the real SDK sample: the server lists its type,
/// a client launches a block of it, the lease holder calls its methods, and
/// its events reach the client.
#[test]
fn the_sdk_sample_works_through_the_server() {
    let server = Server::start(
        Config {
            plugins: Plugins::new(vec![PluginDef {
                name: "counter".into(),
                exec: counter_binary(),
            }])
            .expect("plugins"),
            ..shell()
        },
        "sample",
    );
    let mut client = Client::connect_with(
        &server.socket,
        PLUGINS
            .union(Features::BLOCK_CALL)
            .union(Features::PLUGIN_EVENTS)
            .union(Features::EVENT_SEQ),
        None,
    );
    let window = window_for(&mut client);
    let launch = Launch {
        block_type: Some("counter".into()),
        ..Launch::default()
    };
    let block = match create(&mut client, window, launch).as_slice() {
        [
            ..,
            Message::Done {
                created: Some(id), ..
            },
        ] => BlockId::from_uuid(*id),
        other => panic!("not created: {other:?}"),
    };
    client.request(|req| Message::Attach { req, block });
    client.request(|req| Message::AcquireLease { req, block });
    screen_has(&mut client, block, "count: 0");
    let mut call = |method: &str, args: Vec<(String, Value)>| {
        let method = method.to_owned();
        client.answer(|req| Message::BlockCall {
            req,
            block,
            method: method.clone(),
            args: args.clone(),
        })
    };
    match call("counter.add", vec![("n".into(), Value::Text("5".into()))]).as_slice() {
        [Message::Text { text, .. }] => assert_eq!(text, "5"),
        other => panic!("expected 5, got {other:?}"),
    }
    match call("counter.get", Vec::new()).as_slice() {
        [Message::Text { text, .. }] => assert_eq!(text, "5"),
        other => panic!("expected 5, got {other:?}"),
    }
    screen_has(&mut client, block, "count: 5");
    // The event travels apart from the drawing, so wait for it.
    let deadline = std::time::Instant::now() + PATIENCE;
    while !client.events.iter().any(|(_, e)| {
        matches!(e, rusty_mux_core::Event::PluginEvent { name, value, .. }
            if name == "changed" && value == "5")
    }) {
        assert!(
            std::time::Instant::now() < deadline,
            "no `changed` event reached the client"
        );
        client.recv();
    }
}

/// Receive until the block's screen, from its attach checkpoint or later
/// output, shows `needle`.
fn screen_has(client: &mut Client, block: BlockId, needle: &str) {
    let deadline = std::time::Instant::now() + PATIENCE;
    while !client.text(block).contains(needle) {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {needle:?}: {}",
            client.text(block)
        );
        client.recv();
    }
}
