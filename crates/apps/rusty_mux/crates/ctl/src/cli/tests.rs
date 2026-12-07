use rusty_uuid::Uuid;

use super::*;

/// Parses with no defaults.
fn parse(args: &[String]) -> Result<Invocation, String> {
    super::parse(args, &Defaults::default())
}

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

fn calls(line: &str) -> Vec<Call> {
    match parse(&args(line)).expect("parses").command {
        Command::Calls(calls) => calls,
        other => panic!("expected calls, got {other:?}"),
    }
}

const ID: &str = "00000000-0000-0000-0000-000000000009";

#[test]
fn global_flags_come_first() {
    let invocation = parse(&args("--json --socket /tmp/s create-session --name main")).unwrap();
    assert_eq!(invocation.socket, Some(PathBuf::from("/tmp/s")));
    assert!(invocation.json);
    let line = "create-session --json";
    assert!(parse(&args(line)).is_err(), "--json is not a method flag");
}

#[test]
fn a_host_is_named_once_and_never_with_a_socket() {
    for line in ["--host box list", "--json --host=box list"] {
        let invocation = parse(&args(line)).expect(line);
        assert_eq!(invocation.host.as_deref(), Some("box"), "{line}");
        assert_eq!(invocation.socket, None);
    }
    assert!(parse(&args("--host box --socket /tmp/s list")).is_err());
    assert!(parse(&args("--socket /tmp/s --host=box list")).is_err());
}

#[test]
fn hosts_verbs() {
    let hosts = |line: &str| match parse(&args(line)).map(|i| i.command) {
        Ok(Command::Hosts(command)) => Ok(command),
        Ok(other) => panic!("expected hosts, got {other:?}"),
        Err(reason) => Err(reason),
    };
    assert_eq!(hosts("hosts list"), Ok(HostsCommand::List));
    assert_eq!(
        hosts("hosts remove box"),
        Ok(HostsCommand::Remove("box".into()))
    );
    assert_eq!(
        hosts("hosts add box --ssh me@box --socket=/r.sock --udp-host u"),
        Ok(HostsCommand::Add {
            name: "box".into(),
            address: Address::Ssh {
                dest: "me@box".into(),
                socket: "/r.sock".into(),
                udp_host: Some("u".into()),
            },
        })
    );
    for bad in [
        "hosts",
        "hosts add box",
        "hosts add box --ssh me@box",
        "hosts add box --socket /a --socket /b",
        "hosts add box --socket /a --port 2",
        "hosts remove",
    ] {
        assert!(hosts(bad).is_err(), "{bad}");
    }
}

#[test]
fn tls_hosts_are_pinned_by_hex_or_on_first_use() {
    let hosts = |line: &str| match parse(&args(line)).map(|i| i.command) {
        Ok(Command::Hosts(command)) => Ok(command),
        Ok(other) => panic!("expected hosts, got {other:?}"),
        Err(reason) => Err(reason),
    };
    let pin = "AB".repeat(32);
    assert_eq!(
        hosts(&format!("hosts add box --tls box:7001 --pin {pin}")),
        Ok(HostsCommand::Add {
            name: "box".into(),
            address: Address::Tls {
                addr: "box:7001".into(),
                pin: pin.to_ascii_lowercase()
            },
        })
    );
    assert_eq!(
        hosts("hosts add box --tls box:7001 --pin-first-use"),
        Ok(HostsCommand::PinFirstUse {
            name: "box".into(),
            addr: "box:7001".into()
        })
    );
    for bad in [
        "hosts add box --tls box:7001",
        "hosts add box --tls box:7001 --pin ab --pin-first-use",
        "hosts add box --pin ab",
        "hosts add box --pin-first-use",
        "hosts add box --tls box:7001 --pin-first-use --socket /s",
        "hosts add box --tls box:7001 --pin-first-use --pin-first-use",
    ] {
        assert!(hosts(bad).is_err(), "{bad}");
    }
}

#[test]
fn flags_take_a_separate_or_attached_value() {
    let line = format!("resize --block {ID} --cols=80 --rows 24");
    let [call] = calls(&line).try_into().expect("one call");
    assert_eq!(call.method.name, "resize");
    assert_eq!(
        call.args,
        [
            ("block", Arg::Value(Value::Id(ID.parse().unwrap()))),
            ("cols", Arg::Value(Value::Cells(80))),
            ("rows", Arg::Value(Value::Cells(24))),
        ]
    );
}

fn words(line: &str) -> Vec<String> {
    line.split(' ').map(String::from).collect()
}

fn parsed(line: &str) -> Result<Vec<Call>, String> {
    match parse(&words(line))?.command {
        Command::Calls(calls) => Ok(calls),
        other => panic!("not calls: {other:?}"),
    }
}

fn stdin_of(calls: &[Call]) -> Option<&Value> {
    calls.iter().find_map(|c| {
        c.args.iter().find_map(|(n, a)| match a {
            Arg::Value(v) if *n == "data" => Some(v),
            _ => None,
        })
    })
}

#[test]
fn a_stdin_flag_parses_to_a_placeholder_and_reads_nothing_yet() {
    let calls = parsed(&format!("input --block {ID} --data-stdin")).expect("parses");
    assert!(
        calls[0]
            .args
            .iter()
            .any(|(n, a)| *n == "data" && *a == Arg::Stdin)
    );
}

#[test]
fn the_filled_flag_carries_stdin_and_other_lines_never_touch_it() {
    let mut calls = parsed(&format!("input --block {ID} --data-stdin")).expect("parses");
    let mut input: &[u8] = b"big\npayload";
    fill_stdin(&mut calls, Some(&mut input)).expect("filled");
    assert_eq!(
        stdin_of(&calls),
        Some(&Value::Bytes(b"big\npayload".to_vec()))
    );
    let mut plain = parsed(&format!("input --block {ID} --data x")).expect("parses");
    fill_stdin(&mut plain, None).expect("no stdin needed");
}

#[test]
fn a_library_caller_without_stdin_refuses_the_flag() {
    let mut calls = parsed(&format!("input --block {ID} --data-stdin")).expect("parses");
    let err = fill_stdin(&mut calls, None).expect_err("no stdin");
    assert!(err.contains("own stdin"), "{err}");
}

#[test]
fn stdin_is_bounded_at_what_one_request_carries() {
    let line = format!("input --block {ID} --data-stdin");
    let mut calls = parsed(&line).expect("parses");
    let mut at: &[u8] = &vec![b'x'; MAX_STDIN];
    fill_stdin(&mut calls, Some(&mut at)).expect("at the limit");
    let mut calls = parsed(&line).expect("parses");
    let mut over: &[u8] = &vec![b'x'; MAX_STDIN + 1];
    let err = fill_stdin(&mut calls, Some(&mut over)).expect_err("over");
    assert!(err.contains("most one request carries"), "{err}");
}

#[test]
fn a_stdin_flag_is_refused_beside_its_value_twice_or_with_a_value_of_its_own() {
    for line in [
        format!("input --block {ID} --data x --data-stdin"),
        format!("input --block {ID} --data-stdin --data-stdin"),
        format!("input --block {ID} --data-stdin=false"),
        format!("resize --block {ID} --cols-stdin --rows 24"),
    ] {
        assert!(parsed(&line).is_err(), "{line}");
    }
    let two = format!("input --block {ID} --data-stdin + input --block {ID} --data-stdin");
    let mut calls = parsed(&two).expect("each parses");
    let mut input: &[u8] = b"x";
    let err = fill_stdin(&mut calls, Some(&mut input)).expect_err("two");
    assert!(err.contains("only one"), "{err}");
}

#[test]
fn plus_chains_requests() {
    let line =
        format!("attach --block {ID} + acquire-lease --block {ID} + input --block {ID} --data x");
    let names: Vec<&str> = calls(&line).iter().map(|c| c.method.name).collect();
    assert_eq!(names, ["attach", "acquire-lease", "input"]);
}

#[test]
fn bad_calls_fail_before_sending() {
    for (line, want) in [
        ("frobnicate", "unknown command `frobnicate`"),
        (
            "create-window --session 00000000-0000-0000-0000-000000000009",
            "create-window: missing parameter `name`",
        ),
        ("create-session --nme x", "unknown parameter `nme`"),
        ("create-session --name", "--name needs a value"),
        ("create-session name", "expected a --flag"),
        (
            "resize --block x --cols 0 --rows 1",
            "`0` is not a valid cell count",
        ),
        ("close-block --block=", "`` is not a valid block id"),
        ("create-session --name a +", "empty request"),
        ("create-session --name a --name b", "given twice"),
    ] {
        let error = parse(&args(line)).expect_err(line);
        assert!(error.contains(want), "{line}: {error}");
    }
}

#[test]
fn events_flags() {
    let cursor = format!("{ID}:42");
    let parsed = parse(&args(&format!("events --follow --after {cursor}"))).unwrap();
    assert_eq!(
        parsed.command,
        Command::Events {
            after: Some(Cursor {
                epoch: ID.parse::<Uuid>().unwrap(),
                seq: 42
            }),
            follow: true,
        }
    );
    for bad in ["events --after 42", "events --after x:1", "events --tail"] {
        assert!(parse(&args(bad)).is_err(), "{bad}");
    }
}

#[test]
fn help_and_nothing_show_usage() {
    assert_eq!(parse(&[]).unwrap().command, Command::Help(None));
    let parsed = parse(&args("help input")).unwrap();
    assert_eq!(parsed.command, Command::Help(schema::method("input")));
    assert!(usage(None).contains("create-block"));
    assert!(usage(schema::method("input")).contains("--data <bytes>"));
}

#[test]
fn a_flag_alone_is_on() {
    let line = format!("terminal.format --block {ID} --trim --history 0 --vt=false --unwrap");
    let [call] = calls(&line).try_into().expect("one call");
    let flags: Vec<_> = call.args[1..].iter().collect();
    assert_eq!(
        flags,
        [
            &("trim", Arg::Value(Value::Flag(true))),
            &("history", Arg::Value(Value::Lines(0))),
            &("vt", Arg::Value(Value::Flag(false))),
            &("unwrap", Arg::Value(Value::Flag(true))),
        ]
    );
    let refused = parse(&args(&format!("terminal.format --block {ID} --history")));
    assert!(refused.is_err(), "only a flag stands alone");
    let help = usage(schema::method("terminal.format"));
    assert!(
        help.contains("--history <line count> [--trim] [--unwrap] [--vt]"),
        "{help}"
    );
}

#[test]
fn an_id_flag_takes_a_target() {
    let [call] = calls("terminal.format --block build/2 --history 0")
        .try_into()
        .expect("one call");
    assert!(call.has_target());
    assert_eq!(
        call.args[0],
        (
            "block",
            Arg::Target {
                entity: Entity::Block,
                spec: "build/2".into()
            }
        )
    );
    let [call] = calls(&format!("close-block --block {ID}"))
        .try_into()
        .expect("one call");
    assert!(!call.has_target());
}

#[test]
fn a_missing_id_flag_defaults_to_where_ctl_runs() {
    let here = Defaults {
        block: Some(ID.parse().unwrap()),
        ..Defaults::default()
    };
    let parsed = super::parse(&args("close-block"), &here).unwrap();
    let Command::Calls(calls) = parsed.command else {
        panic!("calls")
    };
    assert_eq!(
        calls[0].args,
        [("block", Arg::Value(Value::Id(ID.parse().unwrap())))]
    );
    // A given flag wins, and without a default the flag is still required.
    let Command::Calls(calls) = super::parse(&args("close-block --block 3"), &here)
        .unwrap()
        .command
    else {
        panic!("calls")
    };
    assert_eq!(
        calls[0].args,
        [(
            "block",
            Arg::Target {
                entity: Entity::Block,
                spec: "3".into()
            }
        )]
    );
    assert!(
        parse(&args("close-block"))
            .unwrap_err()
            .contains("missing parameter `block`")
    );
}

#[test]
fn uuid_shaped_text_is_an_id_never_a_name() {
    // A session named with a UUID is still reached only by that id.
    let line = format!("create-window --session {ID} --name w");
    let [call] = calls(&line).try_into().expect("one call");
    assert_eq!(
        call.args[0],
        ("session", Arg::Value(Value::Id(ID.parse().unwrap())))
    );
    assert!(!call.has_target());
}

fn wait_of(line: &str) -> Wait {
    match parse(&args(line)).expect("parses").command {
        Command::Wait(wait) => wait,
        other => panic!("expected wait, got {other:?}"),
    }
}

#[test]
fn wait_takes_a_block_or_an_event_filter_and_a_timeout() {
    assert_eq!(
        wait_of("wait --block build --timeout 1.5"),
        Wait {
            until: Until::Exit {
                block: "build".into()
            },
            timeout: Some(Duration::from_millis(1500)),
        }
    );
    // With --event, --block is one of the fields to match, in any order.
    assert_eq!(
        wait_of("wait --block build --event program-exited --code 0"),
        Wait {
            until: Until::Event {
                kind: "program-exited",
                fields: vec![("block", "build".into()), ("code", "0".into())],
            },
            timeout: None,
        }
    );
    // A window or a session alone waits for every block in it to end.
    for (line, scope, target) in [
        ("wait --window logs", Scope::Window, "logs"),
        ("wait --session main --timeout 2", Scope::Session, "main"),
    ] {
        assert_eq!(
            wait_of(line).until,
            Until::Ended {
                scope,
                target: target.into()
            },
            "{line}"
        );
    }
    for (line, want) in [
        ("wait", "usage: wait"),
        ("wait --block a --block b", "usage: wait"),
        ("wait --block a --window w", "usage: wait"),
        ("wait --window w --session s", "usage: wait"),
        ("wait --client c", "usage: wait"),
        ("wait --event nope", "unknown event `nope`"),
        ("wait --event bell --code 1", "has no field `code`"),
        ("wait --block a --timeout -1", "not a timeout"),
        ("wait --block a --timeout soon", "not a timeout"),
    ] {
        let err = parse(&args(line)).expect_err(line);
        assert!(err.contains(want), "{line}: {err}");
    }
}

fn run_of(line: &str, here: &Defaults) -> Run {
    match super::parse(&args(line), here).expect("parses").command {
        Command::Run(run) => run,
        other => panic!("expected run, got {other:?}"),
    }
}

fn arg_of<'a>(call: &'a Call, name: &str) -> Option<&'a Arg> {
    call.args.iter().find(|(n, _)| *n == name).map(|(_, a)| a)
}

#[test]
fn run_builds_a_create_block_request_in_the_current_directory() {
    fn text(s: &str) -> Option<Arg> {
        Some(Arg::Value(Value::Text(s.into())))
    }
    // Absolute on every platform.
    let work = std::env::temp_dir().join("work");
    let here = Defaults {
        window: Some(ID.parse().unwrap()),
        dir: Some(work.clone()),
        ..Defaults::default()
    };
    let native = |path: PathBuf| text(path.to_str().expect("UTF-8"));
    let run = run_of("run --wait -- make -j 4 --keep-going", &here);
    assert_eq!(run.wait, Some(None));
    assert_eq!(arg_of(&run.create, "command").cloned(), text("make"));
    assert_eq!(
        arg_of(&run.create, "arg").cloned(),
        Some(Arg::Value(Value::Words(
            ["-j", "4", "--keep-going"].map(String::from).to_vec()
        )))
    );
    assert_eq!(arg_of(&run.create, "cwd").cloned(), native(work.clone()));
    assert_eq!(
        arg_of(&run.create, "cols").cloned(),
        Some(Arg::Value(Value::Cells(80)))
    );
    assert_eq!(
        arg_of(&run.create, "window").cloned(),
        Some(Arg::Value(Value::Id(ID.parse().unwrap())))
    );

    // Flags end at the first argument that is not one; a relative --cwd is
    // taken from the current directory.
    let run = run_of(
        "run --window w --cols 100 --cwd sub --wait --timeout 2 true",
        &here,
    );
    assert_eq!(run.wait, Some(Some(Duration::from_secs(2))));
    assert_eq!(
        arg_of(&run.create, "cwd").cloned(),
        native(work.join("sub"))
    );
    assert_eq!(arg_of(&run.create, "arg"), None);
    assert!(run.create.has_target());
    // An absolute --cwd is kept as given.
    let elsewhere = std::env::temp_dir().join("elsewhere");
    let line = ["run", "--cwd", elsewhere.to_str().expect("UTF-8"), "true"].map(String::from);
    let Command::Run(run) = super::parse(&line, &here).expect("parses").command else {
        panic!("run");
    };
    assert_eq!(arg_of(&run.create, "cwd").cloned(), native(elsewhere));

    let nowhere = Defaults::default();
    assert_eq!(
        arg_of(&run_of("run --window w true", &nowhere).create, "cwd"),
        None
    );
    for (line, want) in [
        ("run", "usage: run"),
        ("run --wait --", "usage: run"),
        ("run --timeout 1 true", "--timeout needs --wait"),
        ("run --colour red true", "unknown flag `--colour`"),
        ("run --cols", "--cols needs a value"),
        ("run --cols 0 true", "not a valid cell count"),
        ("run --window w --cwd rel true", "is relative"),
    ] {
        let err = super::parse(&args(line), &nowhere).expect_err(line);
        assert!(err.contains(want), "{line}: {err}");
    }
}

#[test]
fn a_repeated_list_flag_gathers_its_values() {
    let line =
        format!("create-block --window {ID} --cols 80 --rows 24 --command sh --arg -c --arg x");
    let [call] = calls(&line).try_into().expect("one call");
    assert_eq!(
        arg_of(&call, "arg").cloned(),
        Some(Arg::Value(Value::Words(vec!["-c".into(), "x".into()])))
    );
    let line = format!("create-block --window {ID} --cols 80 --rows 24 --arg x");
    let err = parse(&args(&line)).expect_err("arguments without a command");
    assert!(err.contains("need a `command`"), "{err}");
}

#[test]
fn agent_verbs_take_agents_a_scope_and_dry_run() {
    let agent = |line: &str| parse(&args(line)).map(|i| i.command);
    let with = |agents: &[AgentKind], scope: AgentScope, dry_run: bool| AgentArgs {
        agents: agents.to_vec(),
        scope,
        dry_run,
        name_session: false,
    };
    assert_eq!(
        agent("agent setup"),
        Ok(Command::Agent(AgentCommand::Setup(with(
            &[AgentKind::Claude],
            AgentScope::User,
            false
        ))))
    );
    assert_eq!(
        agent("agent remove --dir .claude"),
        Ok(Command::Agent(AgentCommand::Remove(with(
            &[AgentKind::Claude],
            AgentScope::Dir(".claude".into()),
            false
        ))))
    );
    assert_eq!(
        agent("agent status --dir=x --agent claude"),
        Ok(Command::Agent(AgentCommand::Status(with(
            &[AgentKind::Claude],
            AgentScope::Dir("x".into()),
            false
        ))))
    );
    // Named in any order and more than once, each is kept once, in order.
    assert_eq!(
        agent("agent setup --agent pi --agent codex --project --agent pi --dry-run"),
        Ok(Command::Agent(AgentCommand::Setup(with(
            &[AgentKind::Codex, AgentKind::Pi],
            AgentScope::Project,
            true
        ))))
    );
    assert_eq!(
        agent("agent remove --agent all --dry-run"),
        Ok(Command::Agent(AgentCommand::Remove(with(
            &AgentKind::ALL,
            AgentScope::User,
            true
        ))))
    );
    let naming = |name_session| Ok(Command::Agent(AgentCommand::Hook { name_session }));
    assert_eq!(agent("agent hook"), naming(false));
    assert_eq!(agent("agent hook --name-session"), naming(true));
    assert_eq!(
        agent("agent skill"),
        Ok(Command::Agent(AgentCommand::Skill))
    );
    assert_eq!(
        agent("agent hook --event blocked --kind permission --app pi --msg hi --id sub/1"),
        Ok(Command::Agent(AgentCommand::Report(HookReport {
            state: "blocked".into(),
            id: Some("sub/1".into()),
            kind: Some("permission".into()),
            app: Some("pi".into()),
            msg: Some("hi".into()),
            tool_from_stdin: false,
        })))
    );
    assert_eq!(
        agent("agent hook --event working --app claude --tool-from-stdin"),
        Ok(Command::Agent(AgentCommand::Report(HookReport {
            state: "working".into(),
            app: Some("claude".into()),
            tool_from_stdin: true,
            ..HookReport::default()
        })))
    );
    assert_eq!(
        agent("agent hook --event=idle"),
        Ok(Command::Agent(AgentCommand::Report(HookReport {
            state: "idle".into(),
            ..HookReport::default()
        })))
    );
    assert_eq!(
        agent("agent setup --name-session --agent codex"),
        Ok(Command::Agent(AgentCommand::Setup(AgentArgs {
            name_session: true,
            ..with(&[AgentKind::Codex], AgentScope::User, false)
        })))
    );
    for bad in [
        "agent hook --name-session --name-session",
        "agent hook --name-session=true",
        "agent setup --name-session=yes",
        "agent",
        "agent install",
        "agent hook --dir x",
        "agent hook --agent codex",
        "agent skill --project",
        "agent hook --event idle --event done",
        "agent hook --event idle --tool-from-stdin --tool-from-stdin",
        "agent hook --event idle --tool-from-stdin=no",
        "agent hook --event idle --tool-from-stdin --msg hi",
        "agent hook --event idle --name-session",
        "agent hook --event",
        "agent hook --app pi",
        "agent skill show",
        "agent setup --to x",
        "agent setup x",
        "agent setup --agent cursor",
        "agent setup --agent codex --dir x",
        "agent setup --project --dir x",
        "agent setup --dir x --project",
        "agent setup --project=yes",
        "agent status --dry-run",
        "agent setup --dry-run=no",
    ] {
        assert!(agent(bad).is_err(), "{bad}");
    }
}

#[test]
fn bridge_takes_only_the_socket() {
    let parsed = parse(&args("--socket /tmp/s bridge")).unwrap();
    assert_eq!(parsed.command, Command::Bridge);
    assert_eq!(parsed.socket, Some("/tmp/s".into()));
    assert!(parse(&args("bridge now")).is_err());
}

#[test]
fn token_takes_a_verb_a_name_and_a_file() {
    let token = |line: &str| match parse(&args(line)).map(|i| i.command) {
        Ok(Command::Token(command)) => Ok(command),
        Ok(other) => panic!("expected token, got {other:?}"),
        Err(reason) => Err(reason),
    };
    assert_eq!(
        token("token rotate laptop --file /t"),
        Ok(TokenCommand {
            verb: TokenVerb::Rotate,
            name: "laptop".into(),
            file: "/t".into()
        })
    );
    for bad in [
        "token",
        "token create",
        "token create a",
        "token make a --file /t",
        "token create a --file /t --file /u",
        "token create a --path /t",
    ] {
        assert!(token(bad).is_err(), "{bad}");
    }
}

#[test]
fn forward_names_ports_and_prepares_an_attach_and_a_lease() {
    let forward = |line: &str| match parse(&args(line)).map(|i| i.command) {
        Ok(Command::Forward(forward)) => Ok(forward),
        Ok(other) => panic!("expected forward, got {other:?}"),
        Err(reason) => Err(reason),
    };
    let parsed = forward(&format!("forward --block {ID} 3000 8080:80")).unwrap();
    assert_eq!(
        parsed.ports,
        [
            Spec {
                local: None,
                remote: 3000
            },
            Spec {
                local: Some(8080),
                remote: 80
            },
        ]
    );
    let names: Vec<&str> = parsed.prepare.iter().map(|c| c.method.name).collect();
    assert_eq!(names, ["attach", "acquire-lease"]);
    for call in &parsed.prepare {
        assert_eq!(
            call.args,
            [("block", Arg::Value(Value::Id(ID.parse().unwrap())))]
        );
    }
    // The block defaults from the environment, like any other command.
    let defaults = Defaults {
        block: Some(ID.parse().unwrap()),
        ..Defaults::default()
    };
    let invocation = super::parse(&args("forward 3000"), &defaults).unwrap();
    assert!(matches!(invocation.command, Command::Forward(_)));
}

#[test]
fn forward_refuses_what_is_not_a_port() {
    for line in [
        "forward",
        "forward --block",
        "forward 0",
        "forward 70000",
        "forward x",
        "forward 80:",
        "forward :80",
        "forward --port 80",
    ] {
        assert!(parse(&args(line)).is_err(), "{line}");
    }
}

#[test]
fn upload_names_a_file_and_prepares_an_attach_and_a_lease() {
    let upload = |line: &str| match parse(&args(line)).map(|i| i.command) {
        Ok(Command::Upload(upload)) => Ok(upload),
        Ok(other) => panic!("expected upload, got {other:?}"),
        Err(reason) => Err(reason),
    };
    let parsed = upload(&format!("upload --block {ID} /tmp/a/pic.png")).unwrap();
    assert_eq!(parsed.name, "pic.png");
    assert_eq!(parsed.file, std::path::PathBuf::from("/tmp/a/pic.png"));
    let names: Vec<&str> = parsed.prepare.iter().map(|c| c.method.name).collect();
    assert_eq!(names, ["attach", "acquire-lease"]);
    let named = upload(&format!("upload --block {ID} --name x.png pic.png")).unwrap();
    assert_eq!(named.name, "x.png");
    // `--` lets a file start with a dash.
    let dashed = upload(&format!("upload --block {ID} -- -x")).unwrap();
    assert_eq!(dashed.name, "-x");
    for bad in [
        "upload",
        "upload --",
        "upload a b",
        "upload --name",
        "upload --out f a",
        "upload ..",
    ] {
        assert!(parse(&args(bad)).is_err(), "{bad}");
    }
}

#[test]
fn download_names_a_path_and_where_it_goes() {
    let download = |line: &str| match parse(&args(line)).map(|i| i.command) {
        Ok(Command::Download(download)) => Ok(download),
        Ok(other) => panic!("expected download, got {other:?}"),
        Err(reason) => Err(reason),
    };
    let parsed = download(&format!("download --block {ID} notes.txt")).unwrap();
    assert_eq!(parsed.path, "notes.txt");
    assert_eq!(parsed.out, None);
    let out = download(&format!("download --block {ID} --out here.txt /etc/x")).unwrap();
    assert_eq!(out.out, Some(std::path::PathBuf::from("here.txt")));
    for bad in [
        "download",
        "download a b",
        "download --out",
        "download --name n a",
    ] {
        assert!(parse(&args(bad)).is_err(), "{bad}");
    }
}

#[test]
fn copy_names_two_hosts_and_a_block_on_each() {
    let copy = |line: &str| match parse(&args(line)).map(|i| i.command) {
        Ok(Command::Copy(copy)) => Ok(copy),
        Ok(other) => panic!("expected copy, got {other:?}"),
        Err(reason) => Err(reason),
    };
    let parsed = copy(&format!(
        "copy --block {ID} --to-block {ID} a:/srv/x/pic.png b"
    ))
    .unwrap();
    assert_eq!(
        (parsed.from_host.as_str(), parsed.to_host.as_str()),
        ("a", "b")
    );
    assert_eq!(
        (parsed.path.as_str(), parsed.name.as_str()),
        ("/srv/x/pic.png", "pic.png")
    );
    let names: Vec<&str> = parsed.to_prepare.iter().map(|c| c.method.name).collect();
    assert_eq!(names, ["attach", "acquire-lease"]);
    // A Windows path keeps its drive colon and yields its file name.
    let win = copy(&format!(
        "copy --block {ID} --to-block {ID} a:C:\\d\\n.txt b"
    ))
    .unwrap();
    assert_eq!(
        (win.path.as_str(), win.name.as_str()),
        ("C:\\d\\n.txt", "n.txt")
    );
    let named = copy(&format!("copy --block {ID} --to-block {ID} --name n a:p b")).unwrap();
    assert_eq!(named.name, "n");
    for bad in [
        "copy a:p b".to_owned(),
        format!("copy --block {ID} a:p b"),
        format!("copy --block {ID} --to-block {ID} p b"),
        format!("copy --block {ID} --to-block {ID} :p b"),
        format!("copy --block {ID} --to-block {ID} a:p"),
        format!("copy --block {ID} --to-block {ID} a:dir/ b"),
        format!("copy --block {ID} --to-block {ID} --out f a:p b"),
    ] {
        assert!(parse(&args(&bad)).is_err(), "{bad}");
    }
}

#[test]
fn client_actions_and_run_are_the_catalog_methods_with_operands() {
    let list = calls(&format!("client actions {ID}"));
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].method.name, "client-actions");
    let run = calls(&format!("client run {ID} zoom"));
    assert_eq!(run[0].method.name, "run-client-action");
    assert!(
        run[0]
            .args
            .iter()
            .any(|(n, a)| *n == "action" && matches!(a, Arg::Value(Value::Text(t)) if t == "zoom"))
    );
    for line in ["client", "client actions", "client run X", "client list X"] {
        assert!(parse(&args(line)).is_err(), "{line}");
    }
}

#[test]
fn archive_export_takes_exactly_one_record_id() {
    assert_eq!(
        parse(&args("archive-export 001764864000-abcd1234"))
            .expect("parses")
            .command,
        Command::ArchiveExport("001764864000-abcd1234".into())
    );
    assert!(parse(&args("archive-export")).is_err());
    assert!(parse(&args("archive-export a b")).is_err());
}
