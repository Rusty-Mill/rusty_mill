//! Archive of dismissed blocks (C84): `archive-block` saves a held block's
//! transcript under the state directory and closes it; `archive-list` and
//! `archive-show` read the records back. Unix only: the scripts are
//! `/bin/sh`.

#![cfg(unix)]

mod common;

use std::path::PathBuf;

use common::{Client, PATIENCE, shell, start_server, start_server_with, window_for};
use rusty_mux_core::{BlockId, Size};
use rusty_mux_proto::schema::Value;
use rusty_mux_proto::{Entry, Features, Launch, Message, Program};

const ARCHIVING: Features = Features::CHECKPOINT_V6
    .union(Features::LAUNCH)
    .union(Features::INSPECT)
    .union(Features::HOLD)
    .union(Features::BLOCK_CALL)
    .union(Features::ARCHIVE);

fn state(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rusty-mux-archive-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("state dir");
    dir
}

fn held(client: &mut Client, script: &str) -> BlockId {
    let window = window_for(client);
    let size = Size::new(80, 24).expect("size");
    let launch = Launch {
        program: Some(Program {
            command: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
        }),
        hold: true,
        ..Launch::default()
    };
    let answer = client.answer(|req| Message::CreateBlock {
        req,
        window,
        size,
        launch,
    });
    match answer.as_slice() {
        [
            ..,
            Message::Done {
                created: Some(id), ..
            },
        ] => BlockId::from_uuid(*id),
        other => panic!("not created: {other:?}"),
    }
}

fn exited(client: &mut Client, block: BlockId) -> bool {
    client
        .answer(|req| Message::List { req })
        .into_iter()
        .any(|m| {
            matches!(
                m,
                Message::Entry {
                    entry: Entry::Block { block: b, exited: true, .. },
                    ..
                } if b == block
            )
        })
}

fn wait_exited(client: &mut Client, block: BlockId) {
    let deadline = std::time::Instant::now() + PATIENCE;
    while !exited(client, block) {
        assert!(std::time::Instant::now() < deadline, "never exited");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn archive(client: &mut Client, block: BlockId, card: &str) -> Vec<Message> {
    let card = Some(card.to_owned());
    client.answer(|req| Message::ArchiveBlock {
        req,
        block,
        card,
        label: Some("good".into()),
        why: Some("card done".into()),
    })
}

/// [`archive`] a block that has exited. A held block is listed as exited
/// while its program is still being reaped, and is refused as running until
/// then, so ask again.
fn archive_exited(client: &mut Client, block: BlockId, card: &str) -> Vec<Message> {
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        let answer = archive(client, block, card);
        let reaping = matches!(
            answer.as_slice(),
            [Message::Failed { reason, .. }] if reason.contains("still running")
        );
        if !reaping {
            return answer;
        }
        assert!(std::time::Instant::now() < deadline, "never reaped");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// [`archive_exited`], which must succeed.
fn archived(client: &mut Client, block: BlockId, card: &str) {
    let answer = archive_exited(client, block, card);
    assert!(
        matches!(answer.as_slice(), [Message::Done { .. }]),
        "not archived: {answer:?}"
    );
}

fn text(answer: &[Message]) -> String {
    match answer {
        [Message::Text { text, .. }] => text.clone(),
        other => panic!("expected Text, got {other:?}"),
    }
}

fn failed(answer: &[Message]) -> String {
    match answer {
        [Message::Failed { reason, .. }] => reason.clone(),
        other => panic!("expected Failed, got {other:?}"),
    }
}

#[test]
fn a_held_block_is_archived_listed_shown_and_closed() {
    let dir = state("flow");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, ARCHIVING, None);
    let block = held(&mut client, "echo ARCHIVED-OUT; exit 3");
    wait_exited(&mut client, block);

    let done = archive_exited(&mut client, block, "card-7");
    assert!(
        matches!(done.as_slice(), [Message::Done { .. }]),
        "{done:?}"
    );
    assert!(!exited(&mut client, block), "the block closed");

    let all = text(&client.answer(|req| Message::ArchiveList {
        req,
        card: None,
        before: None,
    }));
    let row: Vec<&str> = all.lines().next().expect("a row").split('\t').collect();
    assert_eq!(&row[2..], ["code:3", "no", "card-7", "good"], "{all}");
    let other = text(&client.answer(|req| Message::ArchiveList {
        req,
        card: Some("card-8".into()),
        before: None,
    }));
    assert_eq!(other, "");

    let id = row[0].to_owned();
    let shown = text(&client.answer(|req| Message::ArchiveShow { req, id }));
    assert!(shown.contains("why: card done"), "{shown}");
    assert!(shown.contains("\n\nARCHIVED-OUT"), "{shown}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_transcript_with_a_secret_marks_its_record_sensitive() {
    let dir = state("secret");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, ARCHIVING, None);
    let block = held(&mut client, "echo password=hunter2hunter2");
    wait_exited(&mut client, block);
    archived(&mut client, block, "c");
    let all = text(&client.answer(|req| Message::ArchiveList {
        req,
        card: None,
        before: None,
    }));
    assert!(all.contains("\tyes\t"), "{all}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_running_block_is_not_archived_and_stays() {
    let dir = state("running");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, ARCHIVING, None);
    let block = held(&mut client, "sleep 30");
    let reason = failed(&archive(&mut client, block, "c"));
    assert!(reason.contains("still running"), "{reason}");
    assert!(!exited(&mut client, block));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_server_without_state_refuses_and_the_feature_is_needed() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, ARCHIVING, None);
    let block = held(&mut client, "exit 0");
    wait_exited(&mut client, block);
    let reason = failed(&archive_exited(&mut client, block, "c"));
    assert!(reason.contains("no state directory"), "{reason}");

    let plain = Features::CHECKPOINT_V6.union(Features::INSPECT);
    let mut old = Client::connect_with(&socket, plain, None);
    let reason = failed(&old.answer(|req| Message::ArchiveList {
        req,
        card: None,
        before: None,
    }));
    assert!(reason.contains("requires feature bits"), "{reason}");
}

#[test]
fn record_ids_cannot_name_other_files() {
    let dir = state("ids");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, ARCHIVING, None);
    let reason = failed(&client.answer(|req| Message::ArchiveShow {
        req,
        id: "../sessions".into(),
    }));
    assert!(reason.contains("not a record id"), "{reason}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_transcript_too_long_for_one_reply_is_refused_and_the_block_stays() {
    let dir = state("long");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, ARCHIVING, None);
    // About 4 MiB of output, over what `archive-show` can answer in one reply
    // and what the spool and screen hold between them.
    let block = held(
        &mut client,
        "yes 0123456789012345678901234567890123456789012345678901234567890123456789012345678 | head -c 4400000",
    );
    wait_exited(&mut client, block);
    let reason = failed(&archive_exited(&mut client, block, "c"));
    assert!(
        reason.contains("too long") || reason.contains("lines"),
        "{reason}"
    );
    assert!(exited(&mut client, block), "the block must stay");
    let _ = std::fs::remove_dir_all(&dir);
}

const REPLAYING: Features = ARCHIVING.union(Features::ARCHIVE_REPLAY);

fn record_id(client: &mut Client) -> String {
    let all = text(&client.answer(|req| Message::ArchiveList {
        req,
        card: None,
        before: None,
    }));
    all.lines()
        .next()
        .and_then(|row| row.split('\t').next())
        .expect("a record")
        .to_owned()
}

fn replay(client: &mut Client, id: &str) -> Vec<Message> {
    let window = window_for(client);
    let id = id.to_owned();
    client.answer(|req| Message::ArchiveReplay {
        req,
        window,
        size: Size::new(80, 24).expect("size"),
        id,
    })
}

fn block_call(client: &mut Client, block: BlockId, method: &str) -> Vec<Message> {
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

#[test]
fn an_archived_block_replays_read_only_and_is_not_archived_again() {
    let dir = state("replay");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, REPLAYING, None);
    let block = held(&mut client, "echo REPLAY-ONE; echo REPLAY-TWO");
    wait_exited(&mut client, block);
    archived(&mut client, block, "card-9");
    let id = record_id(&mut client);

    let answer = replay(&mut client, &id);
    let replayed = match answer.as_slice() {
        [
            Message::Done {
                created: Some(id), ..
            },
        ] => BlockId::from_uuid(*id),
        other => panic!("not replayed: {other:?}"),
    };
    assert!(exited(&mut client, replayed), "a replay shows as exited");
    let named = client
        .answer(|req| Message::List { req })
        .into_iter()
        .any(|m| {
            matches!(m, Message::Entry { entry: Entry::Block { block, name, .. }, .. }
            if block == replayed && name == format!("replay {id}"))
        });
    assert!(named, "named after its record");
    client.request(|req| Message::Attach {
        req,
        block: replayed,
    });
    client.wait_ready(replayed);
    let screen = text(&block_call(&mut client, replayed, "terminal.format"));
    let one = screen.find("REPLAY-ONE").expect("first line");
    let two = screen.find("REPLAY-TWO").expect("second line");
    assert!(one < two, "{screen}");

    client.request(|req| Message::AcquireLease {
        req,
        block: replayed,
    });
    let reason = failed(&block_call(&mut client, replayed, "terminal.rerun"));
    assert!(reason.contains("replays archive record"), "{reason}");
    let reason = failed(&archive(&mut client, replayed, "card-9"));
    assert!(reason.contains("already archived"), "{reason}");

    // Closing the replay leaves its record.
    let closed = client.answer(|req| Message::CloseBlock {
        req,
        block: replayed,
    });
    assert!(
        matches!(closed.as_slice(), [Message::Done { .. }]),
        "{closed:?}"
    );
    assert_eq!(record_id(&mut client), id);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_record_is_not_replayed_and_the_feature_is_needed() {
    let dir = state("replay-missing");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, REPLAYING, None);
    let reason = failed(&replay(&mut client, "000000000001-abcdef12"));
    assert!(reason.contains("no record"), "{reason}");
    let reason = failed(&replay(&mut client, "../sessions"));
    assert!(reason.contains("not a record id"), "{reason}");

    let mut old = Client::connect_with(&socket, ARCHIVING, None);
    let reason = failed(&replay(&mut old, "000000000001-abcdef12"));
    assert!(reason.contains("requires feature bits"), "{reason}");
    let _ = std::fs::remove_dir_all(&dir);
}

const RATING: Features = ARCHIVING.union(Features::ARCHIVE_LABEL);

fn rate(client: &mut Client, id: &str, rating: Option<&str>) -> Vec<Message> {
    let (id, rating) = (id.to_owned(), rating.map(str::to_owned));
    client.answer(|req| Message::ArchiveLabel { req, id, rating })
}

fn show(client: &mut Client, id: &str) -> String {
    let id = id.to_owned();
    text(&client.answer(|req| Message::ArchiveShow { req, id }))
}

#[test]
fn a_record_is_rated_beside_itself_and_the_record_never_changes() {
    let dir = state("rate");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, RATING, None);
    let block = held(&mut client, "echo RATED-OUT");
    wait_exited(&mut client, block);
    archived(&mut client, block, "card-9");
    let id = record_id(&mut client);
    let file = dir.join("archive").join(format!("{id}.txt"));
    let before = std::fs::read(&file).expect("record");

    assert!(matches!(
        rate(&mut client, &id, Some("bad")).as_slice(),
        [Message::Done { .. }]
    ));
    let row = text(&client.answer(|req| Message::ArchiveList {
        req,
        card: None,
        before: None,
    }));
    assert!(
        row.ends_with("\tgood\tbad"),
        "label kept, rating added: {row}"
    );
    let shown = show(&mut client, &id);
    assert!(shown.contains("\nrating: bad\n\nRATED-OUT"), "{shown}");
    assert_eq!(
        std::fs::read(&file).expect("record"),
        before,
        "never rewritten"
    );

    rate(&mut client, &id, Some("good"));
    assert!(show(&mut client, &id).contains("rating: good"));
    rate(&mut client, &id, None);
    assert!(show(&mut client, &id).contains("rating: none"));
    assert!(!dir.join("archive").join(format!("{id}.label")).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bad_rating_a_missing_record_and_the_feature_are_refused() {
    let dir = state("rate-refused");
    let socket = start_server_with(rusty_mux_server::Config {
        state_dir: Some(dir.clone()),
        ..shell()
    });
    let mut client = Client::connect_with(&socket, RATING, None);
    let block = held(&mut client, "echo X");
    wait_exited(&mut client, block);
    archived(&mut client, block, "card-1");
    let id = record_id(&mut client);
    let reason = failed(&rate(&mut client, &id, Some("great")));
    assert!(reason.contains("good, bad or none"), "{reason}");
    let reason = failed(&rate(&mut client, "000000000001-abcdef12", Some("good")));
    assert!(reason.contains("no record"), "{reason}");
    let reason = failed(&rate(&mut client, "../sessions", Some("good")));
    assert!(reason.contains("not a record id"), "{reason}");
    let mut old = Client::connect_with(&socket, ARCHIVING, None);
    let reason = failed(&rate(&mut old, &id, Some("good")));
    assert!(reason.contains("requires feature bits"), "{reason}");
    // A peer that knows no ratings reads exactly the slice-1 text (D454).
    rate(&mut client, &id, Some("good"));
    let row = text(&old.answer(|req| Message::ArchiveList {
        req,
        card: None,
        before: None,
    }));
    assert_eq!(row.split('\t').count(), 6, "{row}");
    assert!(!show(&mut old, &id).contains("rating:"));
    let _ = std::fs::remove_dir_all(&dir);
}
