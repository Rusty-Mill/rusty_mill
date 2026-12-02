//! Changing and measuring a block's terminal: `terminal.size`,
//! `terminal.reset` and `terminal.set-theme` (C40), `terminal.modes`,
//! `terminal.clear` and `terminal.shell` (C71).

#![cfg(target_os = "linux")]

mod common;

use common::{Client, block_for, start_server};
use rusty_mux_core::{BlockId, Event, Selection, Size};
use rusty_mux_proto::schema::Value;
use rusty_mux_proto::{Features, Message};

const CONTROL: Features = Features::CHECKPOINT_V6
    .union(Features::INSPECT)
    .union(Features::BLOCK_CALL)
    .union(Features::TERMINAL_CONTROL)
    .union(Features::TERMINAL_MORE)
    .union(Features::TERMINAL_SHELL)
    .union(Features::DIR_LISTING)
    .union(Features::WORKSPACE)
    .union(Features::WORKSPACE_STATUS)
    .union(Features::WORKSPACE_ATTRIBUTION);

/// What a clear feeds the terminal.
const CLEAR: &str = "\x1b[H\x1b[2J\x1b[3J";

/// How what a reset feeds the terminal ends: RIS.
const RESET: &str = "\x1bc";

fn call(block: BlockId, method: &str, args: &[(&str, Value)]) -> impl FnOnce(u64) -> Message {
    let method = method.to_owned();
    let args = args
        .iter()
        .map(|(n, v)| ((*n).to_owned(), v.clone()))
        .collect();
    move |req| Message::BlockCall {
        req,
        block,
        method,
        args,
    }
}

fn text(client: &mut Client, block: BlockId, method: &str) -> String {
    match client.answer(call(block, method, &[])).as_slice() {
        [Message::Text { text, .. }] => text.clone(),
        other => panic!("expected Text, got {other:?}"),
    }
}

fn screen(client: &mut Client, block: BlockId) -> String {
    let args = [("history", Value::Lines(1000))];
    match client
        .answer(call(block, "terminal.format", &args))
        .as_slice()
    {
        [Message::Text { text, .. }] => text.clone(),
        other => panic!("expected Text, got {other:?}"),
    }
}

fn done(client: &mut Client, block: BlockId, method: &str, args: &[(&str, Value)]) {
    match client.answer(call(block, method, args)).as_slice() {
        [Message::Done { created: None, .. }] => {}
        other => panic!("{method}: expected Done, got {other:?}"),
    }
}

fn refusal(client: &mut Client, block: BlockId, method: &str, args: &[(&str, Value)]) -> String {
    match client.answer(call(block, method, args)).as_slice() {
        [Message::Failed { reason, .. }] => reason.clone(),
        other => panic!("{method}: expected Failed, got {other:?}"),
    }
}

fn colour(name: &str, value: &str) -> (&'static str, Value) {
    let name = match name {
        "foreground" => "foreground",
        "background" => "background",
        "cursor" => "cursor",
        other => panic!("not a colour parameter: {other}"),
    };
    (name, Value::Text(value.to_owned()))
}

fn palette(entries: &[&str]) -> (&'static str, Value) {
    (
        "palette",
        Value::Words(entries.iter().map(|e| (*e).to_owned()).collect()),
    )
}

/// Leaves the block's terminal inside an OSC string that never ends, so it
/// swallows everything after: the raw output shows the marker, the screen
/// does not.
fn stick(client: &mut Client, block: BlockId) {
    client.input(block, b"printf '\\033]0;stuck'; echo HIDDEN$((1+1))\r");
    client.wait_for(block, "HIDDEN2");
    assert!(
        !screen(client, block).contains("HIDDEN2"),
        "the OSC string swallows later output"
    );
}

#[test]
fn size_follows_the_blocks_resizes() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    assert_eq!(text(&mut client, block, "terminal.size"), "80x24");
    let size = Size::new(100, 30).expect("size");
    client.request(|req| Message::Resize { req, block, size });
    assert_eq!(text(&mut client, block, "terminal.size"), "100x30");
}

#[cfg(target_os = "linux")]
#[test]
fn workspace_list_reads_the_launch_directory_and_refuses_to_leave_it() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let at = |p: &str| [("path", Value::Text(p.into()))];
    assert!(
        !text(&mut client, block, "terminal.workspace-list")
            .lines()
            .next()
            .unwrap_or_default()
            .is_empty()
    );
    for outside in ["..", "/", "../.."] {
        let reason = refusal(&mut client, block, "terminal.workspace-list", &at(outside));
        assert!(
            reason.contains("outside the workspace"),
            "{outside}: {reason}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn workspace_stat_and_touched_stay_in_the_launch_directory() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let at = |p: &str| [("path", Value::Text(p.into()))];
    // The workspace itself is a directory.
    let stat = match client
        .answer(call(block, "terminal.workspace-stat", &at(".")))
        .as_slice()
    {
        [Message::Text { text, .. }] => text.clone(),
        other => panic!("expected Text, got {other:?}"),
    };
    assert!(stat.starts_with("d\t"), "{stat}");
    for outside in ["..", "/", "../.."] {
        let reason = refusal(&mut client, block, "terminal.workspace-stat", &at(outside));
        assert!(
            reason.contains("outside the workspace"),
            "{outside}: {reason}"
        );
    }
    // The launch directory need not be a git work tree: a first line of `.`,
    // or a refusal that names no path.
    match client
        .answer(call(block, "terminal.workspace-touched", &[]))
        .as_slice()
    {
        [Message::Text { text, .. }] => assert_eq!(text.lines().next(), Some(".")),
        [Message::Failed { reason, .. }] => assert!(!reason.contains('/'), "{reason}"),
        other => panic!("unexpected {other:?}"),
    }
    // The data-only form: the same, and a refusal names no path either.
    match client
        .answer(call(block, "terminal.workspace-touched-by", &[]))
        .as_slice()
    {
        [Message::Text { text, .. }] => assert_eq!(text.lines().next(), Some(".")),
        [Message::Failed { reason, .. }] => assert!(!reason.contains('/'), "{reason}"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn list_dir_reads_a_directory_and_refuses_one_that_is_missing() {
    let dir = std::env::temp_dir().join(format!("rusty-mux-listdir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).expect("dir");
    std::fs::write(dir.join("a.txt"), "").expect("file");
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let at = |p: &str| [("path", Value::Text(p.into()))];
    let listing = match client
        .answer(call(
            block,
            "terminal.list-dir",
            &at(dir.to_str().expect("utf8")),
        ))
        .as_slice()
    {
        [Message::Text { text, .. }] => text.clone(),
        other => panic!("expected Text, got {other:?}"),
    };
    let lines: Vec<_> = listing.lines().skip(1).collect();
    assert_eq!(lines, ["d\tsub", "f\ta.txt"]);
    let reason = refusal(&mut client, block, "terminal.list-dir", &at("/no/such/dir"));
    assert!(reason.contains("terminal.list-dir"), "{reason}");
    // With no path it lists the block's own directory.
    assert!(
        text(&mut client, block, "terminal.list-dir")
            .lines()
            .count()
            >= 1
    );
    std::fs::remove_dir_all(dir).expect("clean");
}

#[test]
fn reset_clears_the_screen_and_modes_for_the_server_and_every_client() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let mut watcher = Client::connect_with(&path, CONTROL, None);
    watcher.request(|req| Message::Attach { req, block });
    watcher.wait_ready(block);
    // DECCKM on, then a line only the output has (the echo shows `%s`).
    client.input(block, b"printf '\\033[?1hBEFORE%s\\n' $((1+1))\r");
    client.wait_for(block, "BEFORE2");
    watcher.wait_for(block, "BEFORE2");

    done(&mut client, block, "terminal.reset", &[]);

    assert!(!screen(&mut client, block).contains("BEFORE2"));
    watcher.wait_for(block, RESET);
    assert!(
        !watcher.text(block).contains("BEFORE2"),
        "the watcher's copy too"
    );
    // The server's own terminal left application cursor keys: Up is CSI A
    // again, not SS3 A.
    client.input(block, b"cat -v\r");
    client.wait_for(block, "cat -v\r\n");
    let keys = Value::Words(vec!["up".into(), "enter".into()]);
    client.send(&call(block, "terminal.send-keys", &[("key", keys)])(99));
    client.wait_for(block, "^[[A");
}

#[test]
fn reset_recovers_a_terminal_stuck_in_a_sequence() {
    // `printf` text for each state a program can leave the terminal in, and
    // the bytes it writes: strings, an ESC inside a string (the start of
    // its terminator), escapes waiting for a byte, a cut CSI and UTF-8.
    let cases = [
        ("\\033]0;stuck", "\x1b]0;stuck"),
        ("\\033]0;stuck\\033", "\x1b]0;stuck\x1b"),
        ("\\033P1$r", "\x1bP1$r"),
        ("\\033_Gstuck\\033", "\x1b_Gstuck\x1b"),
        ("\\033^stuck", "\x1b^stuck"),
        ("\\033", "\x1b"),
        ("\\033(", "\x1b("),
        ("\\033[3", "\x1b[3"),
    ];
    for (n, (printf, written)) in cases.into_iter().enumerate() {
        let path = start_server();
        let mut client = Client::connect_with(&path, CONTROL, None);
        let block = block_for(&mut client);
        // DECCKM on and a marker, then the unfinished sequence, then `read`
        // writes nothing until a line comes. (Not `cat` and Ctrl-C: SIGINT
        // flushes the tty's input, keys typed behind it included.)
        let before = format!("BEFORE{n}");
        let line = format!("printf '\\033[?1hBEFORE%s\\n' {n}; printf '{printf}'; read x\r");
        client.input(block, line.as_bytes());
        client.wait_for(block, &format!("{before}\r\n{written}"));
        assert!(screen(&mut client, block).contains(&before), "{printf}");

        done(&mut client, block, "terminal.reset", &[]);

        assert!(!screen(&mut client, block).contains(&before), "{printf}");
        assert!(
            !client.text(block).contains(&before),
            "{printf}: the client's copy"
        );
        // Out of application cursor keys: Up is CSI A, not SS3 A.
        client.input(block, b"\rcat -v\r");
        client.wait_for(block, "cat -v\r\n");
        let keys = Value::Words(vec!["up".into(), "enter".into()]);
        client.send(&call(block, "terminal.send-keys", &[("key", keys)])(99));
        client.wait_for(block, "^[[A");
    }
}

#[test]
fn reset_drops_a_clipboard_write_the_program_left_unfinished() {
    let path = start_server();
    let wanted = CONTROL
        .union(Features::EVENT_SEQ)
        .union(Features::MORE_PROGRAM_EVENTS);
    // "YQ==" is "a": the write is whole but for its terminator, or its ST's
    // ESC came and the `\` did not.
    let cases = [
        ("\\033]52;c;YQ==", "\x1b]52;c;YQ=="),
        ("\\033]52;c;YQ==\\033", "\x1b]52;c;YQ==\x1b"),
    ];
    for (printf, written) in cases {
        let mut client = Client::connect_with(&path, wanted, None);
        let block = block_for(&mut client);
        let line = format!("printf '{printf}'; read x\r");
        client.input(block, line.as_bytes());
        client.wait_for(block, written);

        done(&mut client, block, "terminal.reset", &[]);

        // A whole write after it is announced; the abandoned one never is.
        client.input(block, b"\rprintf '\\033]52;p;aGk=\\007'\r");
        let primary = Event::ClipboardWritten {
            block,
            selection: Selection::Primary,
        };
        while !client.events.iter().any(|(_, e)| *e == primary) {
            client.recv();
        }
        let clipboard = Event::ClipboardWritten {
            block,
            selection: Selection::Clipboard,
        };
        assert!(
            !client.events.iter().any(|(_, e)| *e == clipboard),
            "{printf}"
        );
    }
}

/// A client built before CAN ended an OSC string would act on the
/// program's unfinished one and miss the RIS: while one is attached, a
/// reset changes nothing, for it or anyone.
#[test]
fn reset_is_refused_while_an_older_client_is_attached() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let older = Features::CHECKPOINT_V6
        .union(Features::INSPECT)
        .union(Features::BLOCK_CALL);
    let mut watcher = Client::connect_with(&path, older, None);
    watcher.request(|req| Message::Attach { req, block });
    watcher.wait_ready(block);
    client.input(block, b"printf '\\033]52;c;YQ==\\033'; read x\r");
    client.wait_for(block, "\x1b]52;c;YQ==\x1b");
    watcher.wait_for(block, "\x1b]52;c;YQ==\x1b");
    let before = client.text(block);

    let reason = refusal(&mut client, block, "terminal.reset", &[]);
    assert!(reason.contains("too old"), "{reason}");
    assert_eq!(client.text(block), before, "nothing was fed");

    watcher.request(|req| Message::Detach { req });
    done(&mut client, block, "terminal.reset", &[]);
    client.wait_for(block, RESET);
}

#[test]
fn set_theme_sets_the_colours_programs_ask_for() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let mut watcher = Client::connect_with(&path, CONTROL, None);
    watcher.request(|req| Message::Attach { req, block });
    watcher.wait_ready(block);

    let theme = [
        colour("foreground", "#c0c0c0"),
        colour("background", "#102030"),
        colour("cursor", "#FF8000"),
        palette(&["1=#ff0000", "200=#010203"]),
    ];
    done(&mut client, block, "terminal.set-theme", &theme);
    watcher.wait_for(block, "\x1b]11;#102030\x1b\\");

    // The tty echoes the terminal's answers, ESC as `^[`.
    client.input(
        block,
        b"printf '\\033]10;?\\033\\\\\\033]11;?\\033\\\\\\033]12;?\\033\\\\\\033]4;1;?\\033\\\\\\033]4;200;?\\033\\\\'\r",
    );
    client.wait_for(block, "]10;rgb:c0c0/c0c0/c0c0");
    client.wait_for(block, "]11;rgb:1010/2020/3030");
    client.wait_for(block, "]12;rgb:ffff/8080/0000");
    client.wait_for(block, "]4;1;rgb:ffff/0000/0000");
    client.wait_for(block, "]4;200;rgb:0101/0202/0303");

    // `default` puts a colour back to the terminal's own.
    let back = [colour("background", "default"), palette(&["1=default"])];
    done(&mut client, block, "terminal.set-theme", &back);
    client.input(
        block,
        b"\x15printf '\\033]11;?\\033\\\\\\033]4;1;?\\033\\\\'\r",
    );
    client.wait_for(block, "]11;rgb:0000/0000/0000");
    client.wait_for(block, "]4;1;rgb:8080/0000/0000");
}

#[test]
fn set_theme_refuses_what_it_cannot_apply_whole() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    for (args, why) in [
        (vec![], "at least one"),
        (vec![colour("background", "red")], "background"),
        (vec![colour("cursor", "#12345")], "cursor"),
        (vec![colour("foreground", "#1234567")], "foreground"),
        (vec![palette(&["256=#000000"])], "palette"),
        (vec![palette(&["1=#000000", "1=#ffffff"])], "palette"),
        (vec![palette(&["1"])], "palette"),
        (vec![palette(&["x=#000000"])], "palette"),
    ] {
        let reason = refusal(&mut client, block, "terminal.set-theme", &args);
        assert!(reason.contains(why), "{args:?}: {reason}");
    }

    // A sequence the program left unfinished would take the theme's bytes
    // as its own, so the theme waits for a whole one; a reset ends it.
    stick(&mut client, block);
    let theme = [colour("background", "#102030")];
    let reason = refusal(&mut client, block, "terminal.set-theme", &theme);
    assert!(reason.contains("unfinished"), "{reason}");
    done(&mut client, block, "terminal.reset", &[]);
    done(&mut client, block, "terminal.set-theme", &theme);
}

#[test]
fn changes_need_the_lease_and_reads_do_not() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let mut other = Client::connect_with(&path, CONTROL, None);
    let theme = [colour("background", "#102030")];
    for attached in [false, true] {
        if attached {
            other.request(|req| Message::Attach { req, block });
        }
        for (method, args) in [
            ("terminal.reset", &[][..]),
            ("terminal.set-theme", &theme[..]),
            ("terminal.clear", &[][..]),
            ("terminal.list-dir", &[][..]),
            ("terminal.workspace-list", &[][..]),
            (
                "terminal.workspace-stat",
                &[("path", Value::Text(".".into()))][..],
            ),
            ("terminal.workspace-touched", &[][..]),
            ("terminal.workspace-touched-by", &[][..]),
        ] {
            let reason = refusal(&mut other, block, method, args);
            assert!(
                reason.contains("lease") || reason.contains("attached"),
                "{method}: {reason}"
            );
        }
        assert_eq!(text(&mut other, block, "terminal.size"), "80x24");
        assert!(text(&mut other, block, "terminal.modes").contains("mouse\toff"));
        assert!(text(&mut other, block, "terminal.shell").contains("program\t"));
    }
}

#[test]
fn a_client_without_the_feature_is_refused() {
    let path = start_server();
    let older = Features::CHECKPOINT_V6
        .union(Features::INSPECT)
        .union(Features::BLOCK_CALL);
    let mut client = Client::connect_with(&path, older, None);
    let block = block_for(&mut client);
    for method in [
        "terminal.size",
        "terminal.reset",
        "terminal.list-dir",
        "terminal.workspace-list",
        "terminal.workspace-stat",
        "terminal.workspace-touched",
        "terminal.workspace-touched-by",
    ] {
        let args = [("path", Value::Text(".".into()))];
        let reason = refusal(
            &mut client,
            block,
            method,
            &args[..usize::from(method.ends_with("stat"))],
        );
        assert!(
            reason.contains("requires feature bits"),
            "{method}: {reason}"
        );
    }
    let theme = [colour("background", "#102030")];
    let reason = refusal(&mut client, block, "terminal.set-theme", &theme);
    assert!(reason.contains("requires feature bits"), "{reason}");

    // C40's bit does not bring C71's methods.
    let mut client = Client::connect_with(&path, older.union(Features::TERMINAL_CONTROL), None);
    let block = block_for(&mut client);
    for method in ["terminal.modes", "terminal.clear"] {
        let reason = refusal(&mut client, block, method, &[]);
        assert!(
            reason.contains("requires feature bits"),
            "{method}: {reason}"
        );
    }

    // Nor does part 1's bring `terminal.shell`.
    let part1 = older
        .union(Features::TERMINAL_CONTROL)
        .union(Features::TERMINAL_MORE);
    let mut client = Client::connect_with(&path, part1, None);
    let block = block_for(&mut client);
    let reason = refusal(&mut client, block, "terminal.shell", &[]);
    assert!(reason.contains("requires feature bits"), "{reason}");
}

/// The value of `terminal.shell`'s line `name`.
fn shell_line(client: &mut Client, block: BlockId, name: &str) -> String {
    let text = text(client, block, "terminal.shell");
    let found = text
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{name}\t")));
    found
        .unwrap_or_else(|| panic!("no {name} in {text:?}"))
        .to_owned()
}

/// Asks until `terminal.shell`'s `activity` is `want`: the shell hands the
/// terminal to a job a moment after it reads the command.
fn wait_activity(client: &mut Client, block: BlockId, want: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let activity = shell_line(client, block, "activity");
        if activity == want {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "still {activity}, not {want}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn shell_reports_the_program_its_activity_and_its_marks() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    assert_eq!(shell_line(&mut client, block, "program"), "/bin/sh");
    wait_activity(&mut client, block, "idle");
    assert_eq!(shell_line(&mut client, block, "phase"), "unknown");
    assert_eq!(shell_line(&mut client, block, "exit"), "unknown");

    client.input(block, b"sleep 30\r");
    wait_activity(&mut client, block, "busy");
    client.input(block, b"\x03");
    wait_activity(&mut client, block, "idle");

    // A shell with OSC 133 integration marks its command's end.
    client.input(
        block,
        b"printf '\\033]133;C\\007\\033]133;D;3\\007DONE%s\\n' 1\r",
    );
    client.wait_for(block, "DONE1");
    assert_eq!(shell_line(&mut client, block, "phase"), "finished");
    assert_eq!(shell_line(&mut client, block, "exit"), "3");
}

#[test]
fn shell_is_refused_once_the_program_exits_and_its_block_closes() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    assert!(!shell_line(&mut client, block, "activity").is_empty());
    client.input(block, b"exit\r");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match client.answer(call(block, "terminal.shell", &[])).as_slice() {
            [Message::Failed { reason, .. }] => {
                assert!(reason.contains("block"), "{reason}");
                return;
            }
            [Message::Text { .. }] => {}
            other => panic!("expected Text or Failed, got {other:?}"),
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the block stayed open"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn modes_follow_what_the_program_sets() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let modes = text(&mut client, block, "terminal.modes");
    assert!(modes.contains("bracketed-paste\toff"), "{modes}");
    assert!(modes.contains("mouse\toff"), "{modes}");

    // The echo shows `%s`, so the marker means printf ran.
    client.input(
        block,
        b"printf '\\033[?2004h\\033[?1002h\\033[?1006hSET%s\\n' 1\r",
    );
    client.wait_for(block, "SET1");
    let modes = text(&mut client, block, "terminal.modes");
    assert!(modes.contains("bracketed-paste\ton"), "{modes}");
    assert!(modes.contains("mouse\tdrag"), "{modes}");
    assert!(modes.contains("mouse-encoding\tsgr"), "{modes}");
}

#[test]
fn clear_empties_the_screen_and_scrollback_for_the_server_and_every_client() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    let mut watcher = Client::connect_with(&path, CONTROL, None);
    watcher.request(|req| Message::Attach { req, block });
    watcher.wait_ready(block);
    // Bracketed paste on, then more lines than the screen holds.
    client.input(block, b"printf '\\033[?2004h'; seq -f 'ROW%g' 1 60\r");
    client.wait_for(block, "ROW60");
    watcher.wait_for(block, "ROW60");
    assert!(screen(&mut client, block).contains("ROW1\n"));

    done(&mut client, block, "terminal.clear", &[]);

    assert!(!screen(&mut client, block).contains("ROW"));
    watcher.wait_for(block, CLEAR);
    assert!(
        !watcher.text(block).contains("ROW"),
        "the watcher's copy too"
    );
    let modes = text(&mut client, block, "terminal.modes");
    assert!(modes.contains("bracketed-paste\ton"), "modes stay: {modes}");
}

#[test]
fn clear_waits_for_a_whole_sequence() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CONTROL, None);
    let block = block_for(&mut client);
    stick(&mut client, block);
    let reason = refusal(&mut client, block, "terminal.clear", &[]);
    assert!(reason.contains("unfinished"), "{reason}");
    done(&mut client, block, "terminal.reset", &[]);
    done(&mut client, block, "terminal.clear", &[]);
}
