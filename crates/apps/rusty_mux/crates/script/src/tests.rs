use super::*;

const SCRATCH: &str = r#"{
  "actions": [
    {
      "name": "scratch",
      "title": "Open a scratch window",
      "args": ["name"],
      "run": [
        {"call": "create-window", "args": {"name": "${name}"}},
        {"call": "create-block", "args": {"window": "${name}", "cols": 80, "rows": 24}},
        {"call": "attach"},
        {"call": "input", "args": {"data": "cd ${HOME} && echo ${name}\r"}}
      ]
    },
    {"name": "new-session", "args": ["name"], "run": [{"call": "create-session", "args": {"name": "${name}"}}]}
  ],
  "binds": [
    {"keys": "ctrl+b>c", "action": "scratch", "args": {"name": "new"}},
    {"keys": "cmd+shift+l", "action": "list"}
  ]
}"#;

fn problems(text: &str) -> Vec<String> {
    parse(text)
        .expect_err("invalid")
        .iter()
        .map(Problem::to_string)
        .collect()
}

#[test]
fn a_valid_config_keeps_its_actions_and_binds_in_order() {
    let config = parse(SCRATCH).expect("valid");
    let names: Vec<&str> = config.actions.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["scratch", "new-session"]);
    let scratch = config.action("scratch").expect("defined");
    assert_eq!(scratch.title.as_deref(), Some("Open a scratch window"));
    assert_eq!(scratch.args, ["name"]);
    assert_eq!(
        scratch.run[2],
        Call {
            method: "attach",
            params: Vec::new()
        }
    );
    assert_eq!(config.binds[0].keys, "ctrl+b>c");
    assert_eq!(config.binds[1].action, "list");
    assert_eq!(parse("{}"), Ok(Config::default()));
}

#[test]
fn expanding_fills_declared_placeholders_only() {
    let config = parse(SCRATCH).expect("valid");
    let given = [("name".to_owned(), "logs".to_owned())];
    let calls = config
        .action("scratch")
        .expect("defined")
        .expand(&given)
        .expect("expands");
    assert_eq!(calls[0].params, [("name", "logs".to_owned())]);
    let mut block = calls[1].params.clone();
    block.sort();
    assert_eq!(
        block,
        [
            ("cols", "80".to_owned()),
            ("rows", "24".to_owned()),
            ("window", "logs".to_owned())
        ]
    );
    assert_eq!(
        calls[3].params,
        [("data", "cd ${HOME} && echo logs\r".to_owned())]
    );
}

#[test]
fn expanding_needs_exactly_the_declared_arguments() {
    let config = parse(SCRATCH).expect("valid");
    let scratch = config.action("scratch").expect("defined");
    assert_eq!(
        scratch.expand(&[]),
        Err("scratch: missing argument `name`".into())
    );
    let extra = [("name".into(), "a".into()), ("size".into(), "b".into())];
    assert_eq!(
        scratch.expand(&extra),
        Err("scratch: unknown argument `size`".into())
    );
}

#[test]
fn a_value_is_never_expanded_again() {
    assert_eq!(
        substitute(
            "${a}-${b}",
            &[("a".into(), "${b}".into()), ("b".into(), "x".into())]
        ),
        "${b}-x"
    );
    assert_eq!(substitute("${a", &[("a".into(), "x".into())]), "${a");
    assert_eq!(substitute("$${a}}", &[("a".into(), "x".into())]), "$x}");
}

#[test]
fn every_problem_is_reported_with_where_it_is() {
    let text = r#"{
      "actions": [
        {"name": "Bad Name", "run": [{"call": "nope"}]},
        {"name": "list", "run": []},
        {"name": "ok", "args": ["x", "x", "Y"], "run": [
          {"call": "terminal.format", "args": {"block": "${y}", "lines": 3, "history": -1}}
        ]},
        {"name": "ok", "run": [{"call": "list", "extra": 1}]},
        {"name": "norun"}
      ],
      "binds": [
        {"keys": "ctrl+b>c", "action": "ok", "args": {"z": "1"}},
        {"keys": "ctrl+b>c", "action": "missing"},
        {"keys": "ctrl b", "action": "list", "args": {"block": "1"}}
      ],
      "colour": "red"
    }"#;
    let found = problems(text);
    let expected = [
        "config: unknown key `colour`",
        "actions[0]: `Bad Name` is not an action name (lowercase letters, digits, `.`, `_`, `-`)",
        "actions[0].run[0]: unknown method `nope`",
        "actions[1]: `list` is a catalog method",
        "actions[1].run: needs at least one request",
        "actions[2].args[1]: argument `x` is declared twice",
        "actions[2].args[2]: `Y` is not an argument name",
        "actions[2].run[0].args.history: expected a string, a non-negative integer or a boolean",
        "actions[2].run[0].args.block: `${y}` is not an argument of this action",
        "actions[2].run[0].args.lines: `terminal.format` has no parameter `lines`",
        "actions[2].run[0]: `terminal.format` needs parameter `history`",
        "actions[3].run[0]: unknown key `extra`",
        "actions[3]: action `ok` is defined twice",
        "actions[4]: missing `run`",
        "binds[0]: `ok` needs argument `x`",
        "binds[0]: `ok` has no argument `z`",
        "binds[1]: unknown action `missing`",
        "binds[1]: `ctrl+b>c` is bound twice",
        "binds[2]: `ctrl b` is not a key sequence such as `ctrl+b>c`",
        "binds[2]: `list` has no parameter `block`",
    ];
    for problem in expected {
        assert!(
            found.iter().any(|f| f == problem),
            "missing {problem:?} in {found:#?}"
        );
    }
    assert_eq!(found.len(), expected.len(), "{found:#?}");
}

#[test]
fn a_bound_action_needs_all_its_arguments() {
    let text = r#"{
      "actions": [{"name": "go", "args": ["to"], "run": [{"call": "list"}]}],
      "binds": [{"keys": "g", "action": "go"}]
    }"#;
    assert_eq!(problems(text), ["binds[0]: `go` needs argument `to`"]);
}

#[test]
fn malformed_json_and_shapes_are_problems() {
    assert_eq!(problems("{")[0].split(':').next(), Some("config"));
    assert_eq!(problems("[]"), ["config: expected an object"]);
    assert_eq!(
        problems(r#"{"actions": {}}"#),
        ["actions: expected an array"]
    );
    assert_eq!(
        problems(r#"{"actions": [{"run": [{"call": "list"}]}]}"#),
        ["actions[0].name: missing"]
    );
}

#[test]
fn key_sequences_and_names_have_a_grammar() {
    for ok in ["ctrl+b>c", "cmd+d", "f1", "ctrl+b>shift+%"] {
        assert!(parse::is_key_sequence_for_tests(ok), "{ok}");
    }
    for bad in ["", "ctrl+", "a>>b", "ctrl b", "+a"] {
        assert!(!parse::is_key_sequence_for_tests(bad), "{bad:?}");
    }
    assert!(is_arg_name("block-id") && is_arg_name("n2") && !is_arg_name("2n") && !is_arg_name(""));
}

#[test]
fn values_must_suit_the_catalog_as_ctl_would_check_them() {
    let text = r#"{
      "actions": [
        {"name": "bad", "run": [
          {"call": "create-window"},
          {"call": "input"},
          {"call": "resize", "args": {"cols": 0, "rows": "wide"}},
          {"call": "resize", "args": {"cols": 65536, "rows": 24}}
        ]},
        {"name": "size", "args": ["cols"], "run": [
          {"call": "resize", "args": {"block": "1/2/3", "cols": "${cols}", "rows": 24}},
          {"call": "create-window", "args": {"name": "${HOME}"}}
        ]}
      ],
      "binds": [
        {"keys": "a", "action": "size", "args": {"cols": "0"}},
        {"keys": "b", "action": "size", "args": {"cols": "120"}},
        {"keys": "c", "action": "resize", "args": {"cols": "80", "rows": "x"}},
        {"keys": "d", "action": "create-window"},
        {"keys": "e", "action": "create-window", "args": {"name": "w"}}
      ]
    }"#;
    assert_eq!(
        problems(text),
        [
            "actions[0].run[0]: `create-window` needs parameter `name`",
            "actions[0].run[1]: `input` needs parameter `data`",
            "actions[0].run[2].args.cols: `cols`: `0` is not a valid cell count",
            "actions[0].run[2].args.rows: `rows`: `wide` is not a valid cell count",
            "actions[0].run[3].args.cols: `cols`: `65536` is not a valid cell count",
            "binds[0]: `cols`: `0` is not a valid cell count",
            "binds[2]: `rows`: `x` is not a valid cell count",
            "binds[3]: `create-window` needs parameter `name`",
        ]
    );
}

const RULES: &str = r#"{
  "actions": [
    {"name": "note", "args": ["dir", "where"], "run": [
      {"call": "input", "args": {"block": "${where}", "data": "echo ${dir}\r"}}
    ]},
    {"name": "fit", "args": ["cols"], "run": [
      {"call": "resize", "args": {"cols": "${cols}", "rows": 24}}
    ]}
  ],
  "on": [
    {"event": "pwd-changed", "action": "note", "args": {"dir": "${pwd}", "where": "${block}"}},
    {"event": "block-created", "action": "fit", "args": {"cols": "${cols}"}},
    {"event": "block-closed", "action": "terminal.title", "args": {"block": "${block}"}}
  ]
}"#;

#[test]
fn rules_fill_event_fields_then_expand() {
    let config = parse(RULES).expect("valid");
    assert_eq!(config.rules.len(), 3);
    assert_eq!(config.rules[0].event, "pwd-changed");
    let fields = [
        ("block".to_owned(), "b1".to_owned()),
        ("pwd".to_owned(), "/tmp/${where}".to_owned()),
    ];
    let calls = config.rules[0].calls(&config, &fields).expect("expands");
    let mut params = calls[0].params.clone();
    params.sort();
    assert_eq!(
        params,
        [
            ("block", "b1".to_owned()),
            ("data", "echo /tmp/${where}\r".to_owned())
        ],
        "a field's value is never expanded again"
    );
    let calls = config.rules[2]
        .calls(&config, &[("block".into(), "b2".into())])
        .expect("a request");
    assert_eq!(
        calls,
        [Call {
            method: "terminal.title",
            params: vec![("block", "b2".to_owned())]
        }]
    );
}

#[test]
fn rules_are_checked_against_events_and_their_fields() {
    let text = r#"{
      "actions": [{"name": "fit", "args": ["cols"], "run": [
        {"call": "resize", "args": {"cols": "${cols}", "rows": 24}}
      ]}],
      "on": [
        {"event": "pwd_changed", "action": "fit", "args": {"cols": "80"}},
        {"event": "block-closed", "action": "fit", "args": {"cols": "${cols}"}},
        {"event": "block-created", "action": "fit", "args": {"cols": "0"}},
        {"event": "block-created", "action": "fit"},
        {"event": "pwd-changed", "action": "create-session", "args": {"name": "${pwd}", "x": "1"}},
        {"event": "pwd-changed", "action": "resize", "args": {"cols": "wide", "rows": "${block}"}},
        {"event": "attached", "action": "nope"},
        {"action": "fit", "args": {"cols": "1"}}
      ]
    }"#;
    assert_eq!(
        problems(text),
        [
            "on[0].event: unknown event `pwd_changed`",
            "on[1].args.cols: `${cols}` is not a field of `block-closed`",
            "on[2]: `cols`: `0` is not a valid cell count",
            "on[3]: `fit` needs argument `cols`",
            "on[4]: `create-session` has no parameter `x`",
            "on[5]: `cols`: `wide` is not a valid cell count",
            "on[6]: unknown action `nope`",
            "on[7].event: missing",
        ]
    );
}

#[test]
fn the_server_section_gives_new_block_defaults() {
    // Absolute on this platform.
    let (cwd, json) = match cfg!(windows) {
        true => (r"C:\srv", r"C:\\srv"),
        false => ("/srv", "/srv"),
    };
    let text = format!(r#"{{"server": {{"command": "fish", "args": ["-l"], "cwd": "{json}"}}}}"#);
    let expected = Defaults {
        command: Some("fish".into()),
        args: vec!["-l".into()],
        cwd: Some(cwd.into()),
        grapheme_clustering: None,
        plugins: Vec::new(),
    };
    assert_eq!(parse(&text).expect("valid").server, expected);
    assert_eq!(parse_server(&text), Ok(expected));
    assert_eq!(parse("{}").expect("valid").server, Defaults::default());
    assert_eq!(
        parse(r#"{"server": {}}"#).expect("valid").server,
        Defaults::default()
    );
}

#[test]
fn the_server_section_takes_grapheme_clustering() {
    let on = parse_server(r#"{"server": {"grapheme_clustering": true}}"#).expect("valid");
    assert_eq!(on.grapheme_clustering, Some(true));
    let found =
        parse_server(r#"{"server": {"grapheme_clustering": "yes"}}"#).expect_err("not a bool");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].at, "server.grapheme_clustering");
}

#[test]
fn the_server_reads_only_its_own_section() {
    // A rule for an event this build does not know is ctl's problem.
    let text =
        r#"{"on": [{"event": "from-the-future", "action": "x"}], "server": {"command": "sh"}}"#;
    assert!(parse(text).is_err());
    assert_eq!(
        parse_server(text).expect("valid").command.as_deref(),
        Some("sh")
    );
    let found = parse_server(r#"{"server": {"cwd": "rel"}}"#).expect_err("relative");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(parse_server("[]").is_err());
    assert!(parse_server("not json").is_err());
}

#[test]
fn a_bad_server_section_is_reported() {
    let found =
        problems(r#"{"server": {"command": "", "args": ["a", 1], "cwd": "rel", "shell": "x"}}"#);
    for expected in [
        "server: unknown key `shell`",
        "server.command: must not be empty",
        "server.args[1]: expected a string",
        "server.cwd: `rel` is not an absolute path",
    ] {
        assert!(found.iter().any(|p| p == expected), "{expected}: {found:?}");
    }
    let found = problems(r#"{"server": {"args": ["-l"]}}"#);
    assert_eq!(found, ["server.args: needs a `command`"]);
    let found = problems(r#"{"server": {"command": "a\u0000b"}}"#);
    assert_eq!(found, ["server.command: must not hold a NUL"]);
    assert_eq!(problems(r#"{"server": 3}"#), ["server: expected an object"]);
}

#[test]
fn the_config_file_is_found_as_documented() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| std::ffi::OsString::from(v))
        }
    };
    let path = |pairs| default_path(env(pairs));
    let under = |base: &str| Some(Path::new(base).join("rusty_mux").join("config.json"));
    assert_eq!(
        path(&[("RUSTY_MUX_CONFIG", "/c.json"), ("HOME", "/h")]),
        Some("/c.json".into())
    );
    assert_eq!(
        path(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]),
        under("/x")
    );
    assert_eq!(
        path(&[("HOME", "/h")]),
        Some(
            Path::new("/h")
                .join(".config")
                .join("rusty_mux")
                .join("config.json")
        )
    );
    assert_eq!(path(&[]), None);
}

const DECLARED: &str = r#"{
  "hosts": [{"name": "box", "addresses": [{"ssh": "me@box", "socket": "/run/box.sock"}]}],
  "home": "box",
  "on": [{"event": "no-such-event", "action": "list"}]
}"#;

#[test]
fn declared_hosts_are_read_apart_from_the_rest() {
    let declared = parse_declared(DECLARED).expect("only hosts and home are checked");
    assert_eq!(declared.home.as_deref(), Some("box"));
    let host = declared.host("box").expect("declared");
    assert_eq!(host.addresses.len(), 1);
    assert_eq!(declared.host("other"), None);
    let found = problems(DECLARED);
    assert_eq!(
        found.len(),
        1,
        "the full parse still sees the rule: {found:?}"
    );
    let config = parse(r#"{"hosts": [], "home": "lab"}"#).expect("valid");
    assert_eq!(config.declared.home.as_deref(), Some("lab"));
    assert_eq!(parse_declared("{}"), Ok(hosts::Declared::default()));
}

#[test]
fn bad_declared_hosts_are_reported() {
    let text = r#"{"hosts": [{"name": "-x", "addresses": []}, {"name": "a", "addresses": [{"socket": "rel"}]}], "home": 3}"#;
    let found: Vec<String> = parse_declared(text)
        .expect_err("invalid")
        .iter()
        .map(Problem::to_string)
        .collect();
    for expected in [
        "hosts[0].name: `-x` is not a host name",
        "hosts[0].addresses: expected an array of at least one address",
        "hosts[1].addresses[0]:",
        "home: expected a string",
    ] {
        assert!(
            found.iter().any(|p| p.starts_with(expected)),
            "{expected}: {found:?}"
        );
    }
    assert_eq!(problems(text).len(), found.len(), "parse reports the same");
    let twice = r#"{"hosts": [{"name": "a", "addresses": [{"socket": "/a"}]}, {"name": "a", "addresses": [{"socket": "/b"}]}]}"#;
    assert_eq!(problems(twice), ["hosts[1]: a second host called `a`"]);
    assert!(problems(r#"{"home": "a b"}"#)[0].starts_with("home: `a b` is not a host name"));
    assert_eq!(problems(r#"{"hosts": {}}"#), ["hosts: expected an array"]);
    assert!(parse_declared("[]").is_err());
    assert!(parse_declared("not json").is_err());
}

#[test]
fn bindings_name_tables_modes_and_client_actions() {
    let config = parse(
        r#"{"binds": [
          {"keys": "ctrl+r", "action": "table:resize"},
          {"keys": "h", "table": "resize", "keep": true, "action": "client:focus-left"},
          {"keys": "esc", "table": "resize", "action": "table:"}
        ]}"#,
    )
    .expect("valid");
    assert_eq!(config.binds[0].table, "root");
    assert!(!config.binds[0].keep);
    assert_eq!(config.binds[1].table, "resize");
    assert!(config.binds[1].keep);
}

#[test]
fn bad_tables_overlaps_and_client_actions_are_problems() {
    let text = r#"{"binds": [
      {"keys": "ctrl+b", "action": "table:t"},
      {"keys": "ctrl+b>c", "action": "client:close"},
      {"keys": "ctrl+b>c", "table": "t", "action": "client:close"},
      {"keys": "x", "table": "t", "action": "client:nope"},
      {"keys": "y", "table": "a b", "action": "table:"},
      {"keys": "z", "action": "client:close", "args": {"a": "b"}},
      {"keys": "Ctrl+B>x", "action": "client:close"},
      {"keys": "return", "action": "client:close"},
      {"keys": "Enter", "action": "client:close"}
    ]}"#;
    assert_eq!(
        problems(text),
        [
            "binds[1]: `ctrl+b` and `ctrl+b>c` overlap",
            "binds[3]: `client:nope` is not a client action",
            "binds[4]: `a b` is not a table name",
            "binds[5]: `client:close` takes no arguments",
            "binds[6]: `ctrl+b` and `Ctrl+B>x` overlap",
            "binds[8]: `Enter` is bound twice",
        ]
    );
}

fn hash_of(binds: &str) -> u64 {
    let text = format!(r#"{{"binds": {binds}}}"#);
    binds_hash(&parse(&text).expect("valid").binds)
}

#[test]
fn the_binds_hash_changes_with_any_field_and_not_with_the_rest() {
    let base = r#"[{"keys": "ctrl+r", "action": "client:focus-left"}]"#;
    assert_eq!(hash_of(base), hash_of(base));
    for other in [
        r#"[{"keys": "ctrl+t", "action": "client:focus-left"}]"#,
        r#"[{"keys": "ctrl+r", "action": "client:focus-right"}]"#,
        r#"[{"keys": "ctrl+r", "keep": true, "table": "t", "action": "client:focus-left"}]"#,
        "[]",
    ] {
        assert_ne!(hash_of(base), hash_of(other), "{other}");
    }
    // Config outside `binds` is not part of the keymap.
    let text = r#"{"binds": [{"keys": "ctrl+r", "action": "client:focus-left"}], "server": {}}"#;
    assert_eq!(
        binds_hash(&parse(text).expect("valid").binds),
        hash_of(base)
    );
}

#[test]
fn the_server_section_takes_plugins() {
    let (path, json) = match cfg!(windows) {
        true => (r"C:\p\counter", r"C:\\p\\counter"),
        false => ("/opt/p/counter", "/opt/p/counter"),
    };
    let text = format!(r#"{{"server": {{"plugins": {{"counter": "{json}"}}}}}}"#);
    let got = parse_server(&text).expect("valid");
    assert_eq!(got.plugins, vec![("counter".to_owned(), path.to_owned())]);

    for bad in [
        r#"{"server": {"plugins": []}}"#,
        r#"{"server": {"plugins": {"Counter": "/opt/p"}}}"#,
        r#"{"server": {"plugins": {"counter": "relative"}}}"#,
        r#"{"server": {"plugins": {"counter": 3}}}"#,
    ] {
        let found = parse_server(bad).expect_err(bad);
        assert!(
            found[0].at.starts_with("server.plugins"),
            "{bad}: {found:?}"
        );
    }
}
