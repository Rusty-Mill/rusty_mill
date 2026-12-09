use std::collections::BTreeSet;

use rusty_mux_core::{BlockId, ClientId, EntityId, SessionId, Size, WindowId};
use rusty_uuid::Uuid;

use super::*;
use crate::{decode, encode};

fn id(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

/// One well-typed value per parameter.
fn sample(ty: Ty) -> Value {
    match ty {
        Ty::Id(_) => Value::Id(id(9)),
        Ty::Text => Value::Text("main".into()),
        Ty::Bytes => Value::Bytes(b"ls\r".to_vec()),
        Ty::Cells => Value::Cells(80),
        Ty::Lines => Value::Lines(0),
        Ty::Words => Value::Words(vec!["-c".into(), "exit 3".into()]),
        Ty::Flag => Value::Flag(true),
    }
}

fn samples(method: &Method) -> Vec<(&'static str, Value)> {
    method
        .params
        .iter()
        .map(|p| match p.name {
            // Text, but one of four words.
            "side" => (p.name, Value::Text("right".into())),
            "axis" => (p.name, Value::Text("rows".into())),
            "toward" => (p.name, Value::Text("next".into())),
            "to" => (p.name, Value::Text("top".into())),
            // Percents of a window, as a float takes them.
            "x" | "y" => (p.name, Value::Lines(10)),
            "width" | "height" => (p.name, Value::Lines(40)),
            // A number, but a share from 1 to 99.
            "percent" => (p.name, Value::Lines(30)),
            // Text, but a colour.
            "foreground" | "background" | "cursor" => (p.name, Value::Text("#102030".into())),
            "palette" => (p.name, Value::Words(vec!["1=#cc0000".into()])),
            _ => (p.name, sample(p.ty)),
        })
        .collect()
}

/// Kebab case, optionally after a block type and a dot.
fn is_method_name(name: &str) -> bool {
    match name.split_once('.') {
        Some((ty, verb)) => is_kebab(ty) && is_kebab(verb),
        None => is_kebab(name),
    }
}

fn is_kebab(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

#[test]
fn names_are_unique_kebab_case() {
    let names: BTreeSet<_> = CATALOG.iter().map(|m| m.name).collect();
    assert_eq!(names.len(), CATALOG.len());
    for method in CATALOG {
        assert!(is_method_name(method.name), "{}", method.name);
        let params: BTreeSet<_> = method.params.iter().map(|p| p.name).collect();
        assert_eq!(params.len(), method.params.len(), "{}", method.name);
        assert!(params.iter().all(|p| is_kebab(p)), "{}", method.name);
    }
}

#[test]
fn every_method_builds_a_message_that_round_trips() {
    for method in CATALOG {
        let message = method.request(3, &samples(method)).expect(method.name);
        let frame = encode(&message).expect("encode");
        assert_eq!(
            decode(&frame).expect("decode"),
            Some((message, frame.len()))
        );
    }
}

#[test]
fn catalog_covers_each_request_type_once() {
    let ty = |m: &Method| encode(&m.request(1, &samples(m)).expect(m.name)).expect("encode")[4];
    let (block, other): (Vec<&Method>, Vec<&Method>) =
        CATALOG.iter().partition(|m| m.is_block_method());
    let (renames, other): (Vec<&Method>, Vec<&Method>) = other
        .into_iter()
        .partition(|m| m.name.starts_with("rename-"));
    let types: Vec<u8> = other.iter().map(|m| ty(m)).collect();
    let unique: BTreeSet<u8> = types.iter().copied().collect();
    assert_eq!(unique.len(), types.len(), "two methods build one type");
    // 0x0d was Capture; 0x0f is BlockCall, 0x10 Rename. 0x15, OpenDatagram,
    // is the attach client's own, not an agent's; 0x16 is Whoami, 0x17
    // SelectWindow, 0x18 ReloadConfig, 0x19 to 0x1d the layout edits,
    // 0x1e and 0x1f focus, 0x20 NameSession. 0x21 to 0x23, the leases, and
    // 0x24 Shutdown (`rusty-mux-ctl server stop`) are not agent methods;
    // 0x25 and 0x26, the session share (C14), are; so are 0x2e and 0x2f,
    // the floats (C42), 0x31 to 0x34 and 0x38, the archive (C84), and 0x36
    // and 0x37, another client's actions (C44); 0x35 SetActions is the
    // client's own; 0x39 is the API history (C67), 0x3a close-window (D595), 0x3b block-types (C66, D611).
    let expected = (0x02..=0x14)
        .filter(|t| ![0x0d, 0x0f, 0x10].contains(t))
        .chain(0x16..=0x20)
        .chain(0x25..=0x26)
        .chain(0x2e..=0x2f)
        .chain(0x31..=0x34)
        .chain(0x36..=0x3b);
    assert_eq!(unique, expected.collect());
    assert!(block.iter().all(|m| ty(m) == 0x0f));
    assert_eq!(renames.len(), 4);
    assert!(renames.iter().all(|m| ty(m) == 0x10));
}

#[test]
fn block_methods_take_the_block_first_and_send_the_rest() {
    let block_methods: Vec<&str> = CATALOG
        .iter()
        .filter(|m| m.is_block_method())
        .map(|m| m.name)
        .collect();
    assert_eq!(
        block_methods,
        [
            "terminal.format",
            "terminal.send-keys",
            "terminal.pwd",
            "terminal.title",
            "terminal.status",
            "terminal.process",
            "terminal.size",
            "terminal.list-dir",
            "terminal.upload",
            "terminal.download",
            "terminal.workspace-list",
            "terminal.workspace-stat",
            "terminal.workspace-touched",
            "terminal.workspace-touched-by",
            "terminal.reset",
            "terminal.set-theme",
            "terminal.modes",
            "terminal.clear",
            "terminal.shell",
            "terminal.report-status",
            "terminal.history",
            "terminal.prompts",
            "terminal.find",
            "terminal.blob-read",
            "terminal.ports",
            "terminal.rerun"
        ]
    );
    let control = ["terminal.size", "terminal.reset", "terminal.set-theme"];
    let more = ["terminal.modes", "terminal.clear"];
    for name in block_methods {
        let method = block_method(name).expect(name);
        assert_eq!(method.params[0].ty, Ty::Id(Entity::Block), "{name}");
        let needs = match (control.contains(&name), more.contains(&name), name) {
            (true, _, _) => Features::BLOCK_CALL.union(Features::TERMINAL_CONTROL),
            (_, true, _) => Features::BLOCK_CALL.union(Features::TERMINAL_MORE),
            (_, _, "terminal.shell") => Features::BLOCK_CALL.union(Features::TERMINAL_SHELL),
            (_, _, "terminal.report-status") => Features::BLOCK_CALL.union(Features::AGENT_STATUS),
            (_, _, "terminal.history") => Features::BLOCK_CALL.union(Features::TERMINAL_HISTORY),
            (_, _, "terminal.prompts" | "terminal.find") => {
                Features::BLOCK_CALL.union(Features::TERMINAL_FIND)
            }
            (_, _, "terminal.ports") => Features::BLOCK_CALL.union(Features::PORTS),
            (_, _, "terminal.download") => Features::BLOCK_CALL.union(Features::DOWNLOAD),
            (_, _, "terminal.upload") => Features::BLOCK_CALL.union(Features::UPLOAD),
            (_, _, "terminal.workspace-list") => Features::BLOCK_CALL.union(Features::WORKSPACE),
            (_, _, "terminal.rerun") => Features::BLOCK_CALL.union(Features::HOLD),
            (_, _, "terminal.workspace-stat" | "terminal.workspace-touched") => {
                Features::BLOCK_CALL.union(Features::WORKSPACE_STATUS)
            }
            (_, _, "terminal.workspace-touched-by") => {
                Features::BLOCK_CALL.union(Features::WORKSPACE_ATTRIBUTION)
            }
            (_, _, "terminal.list-dir") => Features::BLOCK_CALL.union(Features::DIR_LISTING),
            _ => Features::BLOCK_CALL,
        };
        assert_eq!(method.needs, needs, "{name}");
        let returns = match name {
            "terminal.send-keys" => Returns::Unanswered,
            "terminal.reset"
            | "terminal.set-theme"
            | "terminal.clear"
            | "terminal.rerun"
            | "terminal.report-status" => Returns::Nothing,
            _ => Returns::Text,
        };
        assert_eq!(method.returns, returns, "{name}");
    }
    // A theme is checked whole before anything is sent.
    let theme = method("terminal.set-theme").expect("set-theme");
    let block = ("block", Value::Id(id(1)));
    assert!(matches!(
        theme.request(1, std::slice::from_ref(&block)),
        Err(CallError::Invalid {
            param: "palette",
            ..
        })
    ));
    assert!(matches!(
        theme.request(1, &[block, ("background", Value::Text("red".into()))]),
        Err(CallError::Invalid {
            param: "background",
            ..
        })
    ));
    let format = method("terminal.format").expect("format");
    let args = [("history", Value::Lines(3)), ("block", Value::Id(id(1)))];
    assert_eq!(
        format.request(2, &args),
        Ok(Message::BlockCall {
            req: 2,
            block: BlockId::from_uuid(id(1)),
            method: "terminal.format".into(),
            args: vec![("history".into(), Value::Lines(3))],
        })
    );
    assert!(
        CATALOG
            .iter()
            .all(|m| m.params.len() <= crate::args::MAX_ARGS)
    );
    assert!(block_method("list").is_none());
    assert!(block_method("terminal.nope").is_none());
}

#[test]
fn only_create_methods_return_an_id() {
    for method in CATALOG {
        let creates = matches!(method.returns, Returns::Created(_));
        assert_eq!(
            creates,
            method.name.starts_with("create-")
                || matches!(method.name, "split-block" | "archive-replay"),
            "{}",
            method.name
        );
    }
}

#[test]
fn only_writes_go_unanswered() {
    let unanswered: Vec<&str> = CATALOG
        .iter()
        .filter(|m| m.returns == Returns::Unanswered)
        .map(|m| m.name)
        .collect();
    assert_eq!(unanswered, ["input", "terminal.send-keys"]);
}

#[test]
fn methods_need_the_features_their_messages_are_gated_by() {
    let needs = |name| method(name).expect(name).needs;
    assert_eq!(needs("attach"), Features::CHECKPOINT_V6);
    assert_eq!(needs("sync"), Features::SYNC);
    assert_eq!(needs("terminal.format"), Features::BLOCK_CALL);
    assert_eq!(needs("list"), Features::INSPECT);
    assert_eq!(needs("whoami"), Features::IDENTITY);
    assert_eq!(needs("create-session"), Features::NONE);
    assert_eq!(needs("create-block"), Features::NONE);
    for name in [
        "rename-session",
        "rename-window",
        "rename-block",
        "rename-client",
        "disconnect-client",
    ] {
        assert_eq!(needs(name), Features::LABELS, "{name}");
    }
    for name in ["share-session", "unshare-session"] {
        assert_eq!(needs(name), Features::SHARING, "{name}");
    }
    for name in ["split-block", "zoom-block", "unzoom-window"] {
        assert_eq!(needs(name), Features::LAYOUT, "{name}");
    }
    assert_eq!(needs("select-window"), Features::ACTIVE_WINDOW);
    for name in [
        "resize-split",
        "swap-blocks",
        "move-block",
        "detach-block",
        "move-window",
    ] {
        assert_eq!(needs(name), Features::LAYOUT_EDIT, "{name}");
    }
    for name in ["focus-block", "move-focus"] {
        assert_eq!(needs(name), Features::FOCUS, "{name}");
    }
    for name in ["place-float", "stack-float"] {
        assert_eq!(
            needs(name),
            Features::FLOATS.union(Features::LAYOUT_EDIT),
            "{name}"
        );
    }
    assert_eq!(needs("reload-config"), Features::CONFIG_RELOAD);
    assert_eq!(needs("name-session"), Features::NAME_SESSION);
}

#[test]
fn each_rename_names_its_own_kind() {
    let cases = [
        (
            "rename-session",
            EntityId::Session(SessionId::from_uuid(id(1))),
        ),
        (
            "rename-window",
            EntityId::Window(WindowId::from_uuid(id(1))),
        ),
        ("rename-block", EntityId::Block(BlockId::from_uuid(id(1)))),
        (
            "rename-client",
            EntityId::Client(ClientId::from_uuid(id(1))),
        ),
    ];
    for (name, target) in cases {
        let method = method(name).expect(name);
        let entity = method.params[0].name;
        let args = [
            ("name", Value::Text("x".into())),
            (entity, Value::Id(id(1))),
        ];
        assert_eq!(
            method.request(4, &args),
            Ok(Message::Rename {
                req: 4,
                target,
                name: "x".into()
            }),
            "{name}"
        );
    }
}

#[test]
fn optional_parameters_add_their_features_only_when_given() {
    let create = method("create-block").expect("create-block");
    assert_eq!(create.needs_for(["window", "cols", "rows"]), Features::NONE);
    assert_eq!(create.needs_for(["window", "cwd"]), Features::LAUNCH);
    assert_eq!(create.needs_for(["command", "arg"]), Features::LAUNCH);
    let optional: Vec<&str> = CATALOG
        .iter()
        .flat_map(|m| m.params)
        .filter(|p| matches!(p.presence, Presence::Optional { .. }))
        .map(|p| p.name)
        .collect();
    assert_eq!(
        optional,
        [
            "command",
            "arg",
            "cwd",
            "type",
            "command",
            "arg",
            "cwd",
            "type",
            "beside",
            "card",
            "label",
            "why",
            "card",
            "before",
            "rating",
            "trim",
            "unwrap",
            "vt",
            "path",
            "done",
            "path",
            "foreground",
            "background",
            "cursor",
            "palette",
            "id",
            "kind",
            "app",
            "msg",
            "skip",
            "trim",
            "unwrap",
            "vt",
            "limit",
            "length"
        ]
    );
    let history = method("terminal.history").expect("history");
    assert_eq!(
        history.needs_for(["block", "history", "skip", "vt"]),
        Features::BLOCK_CALL.union(Features::TERMINAL_HISTORY)
    );
    let format = method("terminal.format").expect("format");
    assert_eq!(format.needs_for(["block", "history"]), Features::BLOCK_CALL);
    assert_eq!(
        format.needs_for(["history", "vt"]),
        Features::BLOCK_CALL.union(Features::CAPTURE)
    );
}

#[test]
fn create_block_launches_a_program_only_with_a_command() {
    let create = method("create-block").expect("create-block");
    let base = || {
        vec![
            ("window", Value::Id(id(1))),
            ("cols", Value::Cells(80)),
            ("rows", Value::Cells(24)),
        ]
    };
    let launch = |extra: Vec<(&'static str, Value)>| {
        let mut args = base();
        args.extend(extra);
        match create.request(1, &args) {
            Ok(Message::CreateBlock { launch, .. }) => Ok(launch),
            Ok(other) => panic!("{other:?}"),
            Err(e) => Err(e),
        }
    };
    assert_eq!(launch(Vec::new()), Ok(Launch::default()));
    assert_eq!(
        launch(vec![
            ("cwd", Value::Text("/srv".into())),
            ("command", Value::Text("make".into())),
            ("arg", Value::Words(vec!["-j".into(), "4".into()])),
        ]),
        Ok(Launch {
            program: Some(Program {
                command: "make".into(),
                args: vec!["-j".into(), "4".into()],
            }),
            cwd: Some("/srv".into()),
            ..Launch::default()
        })
    );
    assert!(matches!(
        launch(vec![("arg", Value::Words(vec!["x".into()]))]),
        Err(CallError::Invalid { param: "arg", .. })
    ));
    assert_eq!(Ty::Words.parse("a b"), Ok(Value::Words(vec!["a b".into()])));
}

#[test]
fn arguments_land_in_their_fields() {
    let resize = method("resize").expect("resize");
    let args = [
        ("rows", Value::Cells(24)),
        ("block", Value::Id(id(1))),
        ("cols", Value::Cells(100)),
    ];
    assert_eq!(
        resize.request(5, &args),
        Ok(Message::Resize {
            req: 5,
            block: BlockId::from_uuid(id(1)),
            size: Size::new(100, 24).expect("non-zero"),
        })
    );
}

#[test]
fn parses_text_arguments() {
    let block = Ty::Id(Entity::Block);
    assert_eq!(block.parse(&id(4).to_string()), Ok(Value::Id(id(4))));
    assert_eq!(Ty::Bytes.parse("é"), Ok(Value::Bytes("é".into())));
    assert_eq!(Ty::Cells.parse("65535"), Ok(Value::Cells(u16::MAX)));
    assert_eq!(Ty::Lines.parse("0"), Ok(Value::Lines(0)));
    assert_eq!(Ty::Flag.parse("true"), Ok(Value::Flag(true)));
    assert_eq!(Ty::Flag.parse("false"), Ok(Value::Flag(false)));
    for (ty, text) in [
        (block, "not-a-uuid"),
        (Ty::Cells, "0"),
        (Ty::Cells, "65536"),
        (Ty::Cells, "-1"),
        (Ty::Cells, ""),
        (Ty::Lines, "-1"),
        (Ty::Lines, "4294967296"),
        (Ty::Flag, "yes"),
        (Ty::Flag, ""),
    ] {
        assert_eq!(
            ty.parse(text),
            Err(CallError::Unparsable {
                ty,
                text: text.into()
            })
        );
    }
}

#[test]
fn rejects_bad_argument_lists() {
    let input = method("input").expect("input");
    let data = || ("data", Value::Bytes(vec![1]));
    let block = || ("block", Value::Id(id(2)));
    let cases = [
        (
            vec![block(), data(), ("echo", Value::Text("x".into()))],
            CallError::UnknownParam("echo".into()),
        ),
        (vec![block()], CallError::Missing("data")),
        (vec![block(), data(), data()], CallError::Repeated("data")),
        (
            vec![block(), ("data", Value::Text("x".into()))],
            CallError::WrongType {
                param: "data",
                ty: Ty::Bytes,
            },
        ),
    ];
    for (args, error) in cases {
        assert_eq!(input.request(1, &args), Err(error));
    }
}

#[test]
fn rejects_a_zero_size_naming_the_zero_side() {
    let resize = method("resize").expect("resize");
    for (cols, rows, side) in [(0, 24, "cols"), (80, 0, "rows"), (0, 0, "cols")] {
        let args = [
            ("block", Value::Id(id(1))),
            ("cols", Value::Cells(cols)),
            ("rows", Value::Cells(rows)),
        ];
        assert!(
            matches!(
                resize.request(1, &args),
                Err(CallError::Invalid { param, .. }) if param == side
            ),
            "{cols}x{rows}"
        );
    }
}

#[test]
fn unknown_method_is_none() {
    assert!(method("hello").is_none());
    assert!(method("").is_none());
}

#[test]
fn split_names_its_side_and_launch() {
    let method = method("split-block").expect("split-block");
    let args = [
        ("block", Value::Id(id(1))),
        ("side", Value::Text("up".into())),
        ("command", Value::Text("top".into())),
    ];
    assert_eq!(
        method.request(3, &args),
        Ok(Message::Split {
            req: 3,
            block: BlockId::from_uuid(id(1)),
            side: rusty_mux_core::Side::Up,
            launch: Launch {
                program: Some(Program {
                    command: "top".into(),
                    args: Vec::new()
                }),
                cwd: None,
                ..Launch::default()
            },
        })
    );
    let bad = [
        ("block", Value::Id(id(1))),
        ("side", Value::Text("north".into())),
    ];
    assert!(matches!(
        method.request(3, &bad),
        Err(CallError::Invalid { param: "side", .. })
    ));
    assert_eq!(
        method.needs_for(["block", "side", "cwd"]),
        Features::LAYOUT.union(Features::LAUNCH)
    );
}

#[test]
fn layout_edits_check_their_axis_share_and_neighbour() {
    let block = ("block", Value::Id(id(1)));
    let resize = method("resize-split").expect("resize-split");
    let args = |axis: &str, percent| {
        [
            block.clone(),
            ("axis", Value::Text(axis.into())),
            ("percent", Value::Lines(percent)),
        ]
    };
    assert_eq!(
        resize.request(1, &args("cols", 25)),
        Ok(Message::ResizeSplit {
            req: 1,
            block: BlockId::from_uuid(id(1)),
            axis: Axis::Columns,
            share: Share::new(25).expect("in range"),
        })
    );
    for percent in [0, 100, 256] {
        assert!(
            matches!(
                resize.request(1, &args("rows", percent)),
                Err(CallError::Invalid {
                    param: "percent",
                    ..
                })
            ),
            "{percent}"
        );
    }
    assert!(matches!(
        resize.request(1, &args("left", 50)),
        Err(CallError::Invalid { param: "axis", .. })
    ));
    let move_block = method("move-block").expect("move-block");
    let side = ("side", Value::Text("up".into()));
    assert_eq!(
        move_block.request(2, &[block.clone(), side.clone()]),
        Ok(Message::MoveBlock {
            req: 2,
            block: BlockId::from_uuid(id(1)),
            beside: None,
            side: Side::Up,
        })
    );
    assert_eq!(
        move_block.request(2, &[block, ("beside", Value::Id(id(2))), side]),
        Ok(Message::MoveBlock {
            req: 2,
            block: BlockId::from_uuid(id(1)),
            beside: Some(BlockId::from_uuid(id(2))),
            side: Side::Up,
        })
    );
}

#[test]
fn a_defaulted_parameter_adds_its_features_only_when_left_out() {
    let create = method("create-session").expect("create-session");
    let defaulted: Vec<&str> = CATALOG
        .iter()
        .flat_map(|m| m.params)
        .filter(|p| matches!(p.presence, Presence::Defaulted { .. }))
        .map(|p| p.name)
        .collect();
    assert_eq!(defaulted, ["name"]);
    assert_eq!(create.needs_for(["name"]), Features::NONE);
    assert_eq!(create.needs_for([]), Features::SESSION_NAMES);
    assert_eq!(create.all_needs(), Features::SESSION_NAMES);
    assert_eq!(
        create.request(4, &[]),
        Ok(Message::CreateSession {
            req: 4,
            name: String::new()
        })
    );
    let launch = method("create-block").expect("create-block");
    assert_eq!(
        launch.all_needs(),
        Features::LAUNCH.union(Features::BLOCK_PLUGINS)
    );
    assert_eq!(
        launch.needs_for(["window", "type"]),
        Features::LAUNCH.union(Features::BLOCK_PLUGINS)
    );
}
