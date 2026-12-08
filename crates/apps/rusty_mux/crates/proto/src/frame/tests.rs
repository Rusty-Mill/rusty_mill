use rusty_mux_core::{
    Axis, BlockId, ClientId, EntityId, Event, ExitStatus, Float, FloatRect, Layout, Principal,
    Progress, Selection, SessionId, Share, Side, Size, TailscaleState, Toward, Transport, WindowId,
};
use rusty_uuid::Uuid;
use rusty_wire::Writer;

use super::*;
use crate::AgentMeta;
use crate::field::Out;
use crate::schema::Value;
use crate::{
    BlockSignal, Code, Cursor, DatagramKey, Echo, Entry, Features, Launch, Program, ShowTo,
    Takeover,
};
use rusty_mux_core::InputMode;

const REQ_ID: u32 = 1;

fn size(cols: u16, rows: u16) -> Size {
    Size::new(cols, rows).expect("non-zero size")
}

fn round_trip(message: Message) {
    let frame = encode(&message).expect("encode");
    let decoded = decode(&frame).expect("decode").expect("whole frame");
    assert_eq!(decoded, (message, frame.len()));
}

/// A frame built by hand, for bodies `encode` would never produce.
fn raw_frame(ty: u8, body: impl FnOnce(&mut Out)) -> Vec<u8> {
    let mut out = Out(Writer::new());
    body(&mut out);
    let body = out.0.into_vec();
    let mut frame = ((body.len() + 1) as u32).to_be_bytes().to_vec();
    frame.push(ty);
    frame.extend(body);
    frame
}

#[test]
fn every_message_round_trips() {
    let session = SessionId::from_uuid(Uuid::new_v4());
    let window = WindowId::from_uuid(Uuid::new_v4());
    let block = BlockId::from_uuid(Uuid::new_v4());
    let client = ClientId::from_uuid(Uuid::new_v4());
    let messages = [
        Message::Checkpoint {
            block,
            offset: u64::MAX,
            total: u64::MAX,
            data: vec![1, 2, 3],
        },
        Message::Hello {
            lazy_images: false,
            version: None,
            features: Features::from_bits(0b101),
            resume: None,
            takeover: None,
        },
        Message::Hello {
            lazy_images: false,
            version: Some("0.2.0".into()),
            features: Features::EVENT_SEQ,
            resume: Some(Cursor {
                epoch: block.uuid(),
                seq: u64::MAX,
            }),
            takeover: Some(Takeover {
                client,
                token: block.uuid(),
            }),
        },
        Message::CreateSession {
            req: 1,
            name: "wörk".into(),
        },
        Message::CreateWindow {
            req: 2,
            session,
            name: String::new(),
        },
        Message::CreateBlock {
            req: 3,
            window,
            size: size(80, 24),
            launch: Launch::default(),
        },
        Message::CreateBlock {
            req: 3,
            window,
            size: size(80, 24),
            launch: Launch {
                program: Some(Program {
                    command: "sh".into(),
                    args: vec!["-c".into(), String::new(), "exit 3".into()],
                }),
                cwd: Some("/tmp/wörk".into()),
                ..Launch::default()
            },
        },
        Message::CreateBlock {
            req: 3,
            window,
            size: size(80, 24),
            launch: Launch {
                program: Some(Program {
                    command: "true".into(),
                    args: Vec::new(),
                }),
                cwd: None,
                ..Launch::default()
            },
        },
        // C75: an empty exact environment is still exact.
        Message::CreateBlock {
            req: 3,
            window,
            size: size(80, 24),
            launch: Launch {
                env: Some(Vec::new()),
                ..Launch::default()
            },
        },
        Message::CreateBlock {
            req: 3,
            window,
            size: size(80, 24),
            launch: Launch {
                own: true,
                env: Some(vec![
                    ("PATH".into(), "/usr/bin:/bin".into()),
                    ("EMPTY".into(), String::new()),
                    ("EQ".into(), "a=b".into()),
                ]),
                fds: 8,
                ..Launch::default()
            },
        },
        Message::Attach { req: 4, block },
        Message::Detach { req: 5 },
        Message::AcquireLease { req: 6, block },
        Message::ReleaseLease { req: 7, block },
        Message::Input {
            req: u64::MAX,
            block,
            data: b"ls\r".to_vec(),
        },
        Message::Resize {
            req: 9,
            block,
            size: size(u16::MAX, 1),
        },
        Message::CloseBlock { req: 10, block },
        Message::Sync { req: 14 },
        Message::OpenDatagram { req: 16 },
        Message::Datagram {
            req: 16,
            port: u16::MAX,
            id: [9; 8],
            key: DatagramKey([0xa5; 32]),
        },
        Message::BlockCall {
            req: 15,
            block,
            method: "terminal.format".into(),
            args: vec![
                ("history".into(), Value::Lines(u32::MAX)),
                ("id".into(), Value::Id(Uuid::from_bytes([7; 16]))),
                ("text".into(), Value::Text("\u{4e2d}".into())),
                ("data".into(), Value::Bytes(vec![0, 0xff])),
                ("cols".into(), Value::Cells(u16::MAX)),
            ],
        },
        Message::BlockCall {
            req: 15,
            block,
            method: String::new(),
            args: Vec::new(),
        },
        Message::List { req: 16 },
        Message::Text {
            req: 17,
            text: "$ ls\n\u{4e2d}".into(),
        },
        Message::Entry {
            req: 18,
            entry: Entry::Session {
                session,
                name: "main".into(),
                active: None,
                generated: false,
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Session {
                session,
                name: "quiet-harbor".into(),
                active: Some(window),
                generated: true,
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Floats {
                window,
                floats: vec![Float {
                    block,
                    at: FloatRect::new(0, 0, 100, 100).expect("a float rect"),
                }],
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Window {
                window,
                session,
                name: String::new(),
                layout: None,
                zoomed: None,
                focused: None,
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Window {
                window,
                session,
                name: "w".into(),
                layout: Some(split_layout(block)),
                zoomed: Some(block),
                focused: Some(block),
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Block {
                block,
                window,
                size: size(80, 24),
                holder: Some(client),
                title: "vim".into(),
                name: "editor".into(),
                owner: None,
                input: InputMode::Open,
                exited: false,
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Block {
                block,
                window,
                size: size(1, 1),
                holder: None,
                title: String::new(),
                name: String::new(),
                owner: None,
                input: InputMode::Open,
                exited: false,
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Client {
                client,
                name: "laptop".into(),
                attached: Some(block),
                principal: Some(Principal::unix(1000, Some("alice".into())).expect("valid")),
                transport: Some(Transport::Datagram),
                showable: Some(true),
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Client {
                client,
                name: String::new(),
                attached: None,
                principal: None,
                transport: None,
                showable: None,
            },
        },
        Message::Entry {
            req: 18,
            entry: Entry::Client {
                client,
                name: String::new(),
                attached: None,
                principal: Some(Principal::new("sid:S-1-5-21-1", "").expect("valid")),
                transport: Some(Transport::Socket),
                showable: Some(false),
            },
        },
        Message::Whoami { req: 18 },
        Message::Rename {
            req: 19,
            target: EntityId::Session(session),
            name: "work".into(),
        },
        Message::Rename {
            req: 19,
            target: EntityId::Window(window),
            name: String::new(),
        },
        Message::Rename {
            req: 19,
            target: EntityId::Block(block),
            name: "build".into(),
        },
        Message::Rename {
            req: 19,
            target: EntityId::Client(client),
            name: "laptop".into(),
        },
        Message::Disconnect { req: 20, client },
        Message::Split {
            req: 21,
            block,
            side: Side::Down,
            launch: Launch::default(),
        },
        Message::Split {
            req: 21,
            block,
            side: Side::Left,
            launch: Launch {
                program: None,
                cwd: Some("/tmp".into()),
                ..Launch::default()
            },
        },
        Message::Zoom { req: 22, block },
        Message::Unzoom { req: 23, window },
        Message::SelectWindow { req: 24, window },
        Message::CloseWindow { req: 37, window },
        Message::ReloadConfig { req: 25 },
        Message::ResizeSplit {
            req: 26,
            block,
            axis: Axis::Rows,
            share: Share::new(99).expect("in range"),
        },
        Message::SwapBlocks {
            req: 27,
            block,
            other: block,
        },
        Message::MoveBlock {
            req: 28,
            block,
            beside: Some(block),
            side: Side::Down,
        },
        Message::MoveBlock {
            req: 29,
            block,
            beside: None,
            side: Side::Left,
        },
        Message::DetachBlock { req: 30, block },
        Message::PlaceFloat {
            req: 70,
            block,
            at: FloatRect::new(5, 10, 40, 90).expect("a float rect"),
        },
        Message::StackFloat {
            req: 71,
            block,
            top: true,
        },
        Message::StackFloat {
            req: 72,
            block,
            top: false,
        },
        Message::MoveWindow {
            req: 31,
            window,
            index: 7,
        },
        Message::FocusBlock { req: 32, block },
        Message::MoveFocus {
            req: 33,
            window,
            toward: Toward::Side(Side::Up),
        },
        Message::MoveFocus {
            req: 34,
            window,
            toward: Toward::Previous,
        },
        Message::NameSession {
            req: 35,
            session,
            name: "fix-login".into(),
        },
        Message::Welcome {
            lazy_images: false,
            version: None,
            features: Features::NONE,
            client,
            cursor: None,
            token: None,
        },
        Message::Welcome {
            lazy_images: false,
            version: Some("0.1.0".into()),
            features: Features::EVENT_SEQ,
            client,
            cursor: Some(Cursor {
                epoch: client.uuid(),
                seq: 0,
            }),
            token: Some(block.uuid()),
        },
        Message::Done {
            req: 11,
            created: Some(block.uuid()),
        },
        Message::Done {
            req: 12,
            created: None,
        },
        Message::Failed {
            req: 13,
            reason: "no lease".into(),
            code: None,
        },
        Message::Failed {
            req: 13,
            reason: "unknown block".into(),
            code: Some(Code::NotFound),
        },
        Message::Failed {
            req: 13,
            reason: "no such method".into(),
            code: Some(Code::MethodNotFound),
        },
        Message::Failed {
            req: 13,
            reason: "limit_reached(blocks)".into(),
            code: Some(Code::LimitReached),
        },
        Message::Snapshot {
            block,
            data: vec![0; 70_000],
        },
        Message::History {
            block,
            offset: 65_536,
            total: 70_000,
            data: vec![7; 4_464],
        },
        Message::Ready { block },
        Message::Output {
            block,
            data: Vec::new(),
        },
        Message::EchoAck { block, req: 14 },
        Message::EchoMode {
            block,
            mode: Echo::Kernel,
        },
        Message::EchoMode {
            block,
            mode: Echo::Hidden,
        },
        Message::EchoMode {
            block,
            mode: Echo::Program,
        },
        Message::EchoMode {
            block,
            mode: Echo::Unknown,
        },
        Message::GrantLease {
            req: 20,
            block,
            client: ClientId::from_uuid(Uuid::new_v4()),
            until: 1_700_000_000_000,
        },
        Message::RevokeLease {
            req: 21,
            block,
            client: ClientId::from_uuid(Uuid::new_v4()),
        },
        Message::RequestLease { req: 22, block },
        Message::ShareSession {
            req: 23,
            session: SessionId::from_uuid(Uuid::new_v4()),
            client: ClientId::from_uuid(Uuid::new_v4()),
            until: 1_700_000_000_000,
        },
        Message::UnshareSession {
            req: 24,
            session: SessionId::from_uuid(Uuid::new_v4()),
            client: ClientId::from_uuid(Uuid::new_v4()),
        },
        Message::Shutdown { req: 23 },
        Message::SignalBlock {
            req: 24,
            block,
            signal: BlockSignal::Term,
        },
        Message::ReleaseBlock { req: 25, block },
        Message::InputBatch {
            block,
            client: ClientId::from_uuid(Uuid::new_v4()),
            seq: 3,
            data: b"ls\r".to_vec(),
        },
        Message::LeaseRequested {
            block,
            client: ClientId::from_uuid(Uuid::new_v4()),
            principal: Principal::unix(1000, Some("alice".into())).expect("valid"),
        },
        Message::RerunRequested {
            block,
            client: ClientId::from_uuid(Uuid::new_v4()),
            principal: Principal::unix(1000, Some("alice".into())).expect("valid"),
            resume: true,
            card: "1635".into(),
        },
        Message::RerunRequested {
            block,
            client: ClientId::from_uuid(Uuid::new_v4()),
            principal: Principal::unix(1000, Some("alice".into())).expect("valid"),
            resume: false,
            card: String::new(),
        },
        Message::ClipboardRead {
            block,
            selection: Selection::Primary,
        },
        Message::ClipboardReply {
            req: 26,
            block,
            selection: Selection::Clipboard,
            data: Some(b"text".to_vec()),
        },
        Message::ShowSession {
            req: 28,
            session,
            to: ShowTo::Client(ClientId::from_uuid(Uuid::new_v4())),
        },
        Message::ShowSession {
            req: 29,
            session,
            to: ShowTo::Others,
        },
        Message::SessionShown {
            session,
            by: ClientId::from_uuid(Uuid::new_v4()),
        },
        Message::SetActions {
            req: 36,
            actions: vec!["zoom".into(), "open-switcher".into()],
        },
        Message::SetActions {
            req: 37,
            actions: Vec::new(),
        },
        Message::ApiHistory { req: 36 },
        Message::BlockTypes { req: 39 },
        Message::ListActions {
            req: 38,
            client: ClientId::from_uuid(Uuid::new_v4()),
        },
        Message::RunAction {
            req: 39,
            client: ClientId::from_uuid(Uuid::new_v4()),
            action: "zoom".into(),
        },
        Message::ActionRun {
            action: "zoom".into(),
            by: ClientId::from_uuid(Uuid::new_v4()),
        },
        Message::ClipboardReply {
            req: 27,
            block,
            selection: Selection::Clipboard,
            data: None,
        },
        Message::OpenForward {
            req: 30,
            block,
            port: 8080,
            id: 3,
        },
        Message::ForwardData {
            id: 3,
            data: b"GET /".to_vec(),
        },
        Message::ForwardAck { id: 3, n: 5 },
        Message::CloseForward {
            id: 3,
            reason: Some("refused".into()),
        },
        Message::CloseForward {
            id: 4,
            reason: None,
        },
        Message::ArchiveBlock {
            req: 31,
            block,
            card: Some("card-7".into()),
            label: Some("good".into()),
            why: None,
        },
        Message::ArchiveBlock {
            req: 32,
            block,
            card: None,
            label: None,
            why: Some("done".into()),
        },
        Message::ArchiveList {
            req: 33,
            card: None,
            before: None,
        },
        Message::ArchiveList {
            req: 34,
            card: Some("card-7".into()),
            before: Some("000000000001-abcdef12".into()),
        },
        Message::ArchiveShow {
            req: 35,
            id: "000000000001-abcdef12".into(),
        },
        Message::ArchiveReplay {
            req: 36,
            window: WindowId::from_uuid(Uuid::new_v4()),
            size: Size::new(80, 24).expect("size"),
            id: "000000000001-abcdef12".into(),
        },
        Message::ArchiveLabel {
            req: 37,
            id: "000000000001-abcdef12".into(),
            rating: Some("good".into()),
        },
        Message::ArchiveLabel {
            req: 38,
            id: "000000000001-abcdef12".into(),
            rating: None,
        },
    ];
    for message in messages {
        round_trip(message);
    }
}

#[test]
fn every_event_round_trips() {
    let session = SessionId::from_uuid(Uuid::new_v4());
    let window = WindowId::from_uuid(Uuid::new_v4());
    let block = BlockId::from_uuid(Uuid::new_v4());
    let client = ClientId::from_uuid(Uuid::new_v4());
    let events = [
        Event::SessionCreated { session },
        Event::SessionClosed { session },
        Event::WindowCreated { window, session },
        Event::WindowClosed { window },
        Event::WindowMoved { window, index: 0 },
        Event::FocusChanged {
            window,
            block: Some(block),
        },
        Event::FocusChanged {
            window,
            block: None,
        },
        Event::ActiveWindowChanged {
            session,
            window: Some(window),
        },
        Event::ActiveWindowChanged {
            session,
            window: None,
        },
        Event::ConfigReloaded,
        Event::ShareChanged {
            session: SessionId::from_uuid(Uuid::new_v4()),
            client: ClientId::from_uuid(Uuid::new_v4()),
            until: Some(1_700_000_000_000),
        },
        Event::ShareChanged {
            session: SessionId::from_uuid(Uuid::new_v4()),
            client: ClientId::from_uuid(Uuid::new_v4()),
            until: None,
        },
        Event::TailscaleStatusChanged {
            state: TailscaleState::Running,
            node: Some("box.t.ts.net".into()),
        },
        Event::TailscaleStatusChanged {
            state: TailscaleState::NeedsLogin,
            node: None,
        },
        Event::BlockCreated {
            block,
            window,
            size: size(80, 24),
        },
        Event::BlockResized {
            block,
            size: size(100, 30),
        },
        Event::BlockClosed { block },
        Event::ClientConnected {
            client,
            principal: None,
        },
        Event::ClientConnected {
            client,
            principal: Some(Principal::unix(0, Some("root".into())).expect("valid")),
        },
        Event::ClientDisconnected { client },
        Event::ClientConnectionChanged {
            client,
            principal: Principal::new("sid:S-1-5-21-1", "").expect("valid"),
            transport: Transport::Socket,
        },
        Event::ClientConnectionChanged {
            client,
            principal: Principal::unix(1000, None).expect("valid"),
            transport: Transport::Datagram,
        },
        Event::Attached { client, block },
        Event::Detached { client, block },
        Event::LeaseChanged {
            block,
            holder: Some(client),
        },
        Event::LeaseChanged {
            block,
            holder: None,
        },
        Event::BlockStatus { block },
        Event::PwdChanged { block },
        Event::TitleChanged { block },
        Event::ProgramExited {
            block,
            status: ExitStatus::Code(-1),
        },
        Event::ProgramExited {
            block,
            status: ExitStatus::Signal(9),
        },
        Event::Bell { block },
        Event::ProgressChanged {
            block,
            progress: Progress::Cleared,
        },
        Event::ProgressChanged {
            block,
            progress: Progress::Normal(100),
        },
        Event::ProgressChanged {
            block,
            progress: Progress::Error(5),
        },
        Event::ProgressChanged {
            block,
            progress: Progress::Indeterminate,
        },
        Event::ProgressChanged {
            block,
            progress: Progress::Paused(0),
        },
        Event::Notification {
            block,
            title: String::new(),
            body: "done; ok".into(),
        },
        Event::PortsChanged { block },
        Event::KeymapChanged {
            hash: u64::MAX,
            count: 12,
        },
        Event::ProcessChanged {
            block,
            pid: u32::MAX,
            name: "vim".into(),
        },
        Event::ProcessChanged {
            block,
            pid: 1,
            name: String::new(),
        },
        Event::SessionRenamed {
            session,
            name: "work".into(),
        },
        Event::WindowRenamed {
            window,
            name: String::new(),
        },
        Event::BlockRenamed {
            block,
            name: "build".into(),
        },
        Event::ClientRenamed {
            client,
            name: "laptop".into(),
        },
        Event::LayoutChanged {
            window,
            layout: Some(split_layout(block)),
            zoomed: Some(block),
        },
        Event::LayoutChanged {
            window,
            layout: None,
            zoomed: None,
        },
        Event::FloatsChanged {
            window,
            floats: vec![
                Float {
                    block: BlockId::from_uuid(Uuid::new_v4()),
                    at: FloatRect::new(0, 0, 100, 100).expect("a float rect"),
                },
                Float {
                    block,
                    at: FloatRect::new(0, 0, 100, 100).expect("a float rect"),
                },
            ],
        },
        Event::FloatsChanged {
            window,
            floats: vec![],
        },
        Event::ClipboardWritten {
            block,
            selection: Selection::Clipboard,
        },
        Event::ClipboardWritten {
            block,
            selection: Selection::Primary,
        },
        Event::StatusRemoved {
            block,
            id: "build/test".into(),
        },
        Event::StatusRemoved {
            block,
            id: String::new(),
        },
        Event::PluginEvent {
            block,
            name: "changed".into(),
            value: "7".into(),
        },
    ];
    for event in events {
        round_trip(Message::Event {
            seq: None,
            event: event.clone(),
        });
        round_trip(Message::Event {
            seq: Some(7),
            event,
        });
    }
}

#[test]
fn partial_frames_wait_for_more_bytes() {
    let frame = encode(&Message::Detach { req: 300 }).unwrap();
    for cut in 0..frame.len() {
        assert_eq!(decode(&frame[..cut]), Ok(None), "cut at {cut}");
    }
}

#[test]
fn decode_reports_only_the_first_frame() {
    let mut stream = encode(&Message::Detach { req: 1 }).unwrap();
    let first = stream.len();
    stream.extend(encode(&Message::Detach { req: 2 }).unwrap());
    let (message, used) = decode(&stream).unwrap().unwrap();
    assert_eq!((message, used), (Message::Detach { req: 1 }, first));
    assert_eq!(
        decode(&stream[used..]).unwrap().unwrap().0,
        Message::Detach { req: 2 }
    );
}

#[test]
fn unknown_fields_are_skipped() {
    let frame = raw_frame(0x06, |o| {
        o.bytes(99, b"from a newer peer")
            .varint(REQ_ID, 7)
            .varint(100, 1);
    });
    assert_eq!(
        decode(&frame).unwrap().unwrap().0,
        Message::Detach { req: 7 }
    );
}

/// Fields repeated past any real use: one per id is kept, so decode state is
/// fixed whatever the count.
const REPEATS: u64 = 1 << 20;
const FEATURES_ID: u32 = 10;

#[test]
fn decode_state_is_bounded_by_ids_not_by_field_count() {
    // `In` owns nothing to free, so it cannot grow with the frame.
    assert!(!std::mem::needs_drop::<crate::field::In<'static>>());
    // One slot per known id (FIELD_COUNT of them), whatever the frame holds.
    assert!(std::mem::size_of::<crate::field::In<'static>>() <= 2304);
    // Unknown ids, both below and above the kept range.
    let unknown = raw_frame(0x01, |o| {
        for i in 0..REPEATS {
            o.varint(15, i).varint(99, i).bytes(1000, b"x");
        }
        o.varint(FEATURES_ID, 0);
    });
    assert_eq!(
        decode(&unknown).unwrap().unwrap().0,
        Message::Hello {
            lazy_images: false,
            version: None,
            features: Features::NONE,
            resume: None,
            takeover: None,
        }
    );
    // A known id repeated: the last occurrence wins.
    let repeated = raw_frame(0x01, |o| {
        for i in 0..=REPEATS {
            o.varint(FEATURES_ID, i);
        }
    });
    assert_eq!(
        decode(&repeated).unwrap().unwrap().0,
        Message::Hello {
            lazy_images: false,
            version: None,
            features: Features::from_bits(REPEATS),
            resume: None,
            takeover: None,
        }
    );
}

#[test]
fn the_last_occurrence_of_a_field_is_the_one_validated() {
    let frame = raw_frame(0x01, |o| {
        o.varint(FEATURES_ID, 1).bytes(FEATURES_ID, b"x");
    });
    assert_eq!(
        decode(&frame),
        Err(Error::InvalidField {
            message: 0x01,
            field: FEATURES_ID
        })
    );
}

#[test]
fn malformed_unknown_fields_are_still_rejected() {
    // Unknown id 99 as a byte string whose length runs past the frame.
    assert_eq!(
        decode(&[0, 0, 0, 4, 0x06, 0xc7, 0x01, 0x05]),
        Err(Error::Truncated)
    );
    // Unknown id 99 as a varint cut off mid-value.
    assert_eq!(
        decode(&[0, 0, 0, 4, 0x06, 0xc6, 0x01, 0x80]),
        Err(Error::Truncated)
    );
}

#[test]
fn oversized_length_is_rejected_from_the_prefix_alone() {
    let prefix = (MAX_FRAME + 1).to_be_bytes();
    assert_eq!(decode(&prefix), Err(Error::FrameTooLarge(MAX_FRAME + 1)));
    let big = Message::Output {
        block: BlockId::from_uuid(Uuid::nil()),
        data: vec![0; MAX_FRAME as usize],
    };
    assert!(matches!(encode(&big), Err(Error::FrameTooLarge(_))));
}

#[test]
fn malformed_frames_are_rejected() {
    assert_eq!(decode(&[0, 0, 0, 0]), Err(Error::EmptyFrame));
    assert_eq!(
        decode(&raw_frame(0x7f, |_| {})),
        Err(Error::UnknownType(0x7f))
    );
    assert_eq!(
        decode(&raw_frame(0x06, |_| {})),
        Err(Error::MissingField {
            message: 0x06,
            field: REQ_ID
        })
    );
    assert_eq!(
        decode(&raw_frame(0x06, |o| {
            o.bytes(REQ_ID, b"7");
        })),
        Err(Error::InvalidField {
            message: 0x06,
            field: REQ_ID
        })
    );
    // A byte-string field whose length runs past the frame.
    assert_eq!(
        decode(&[0, 0, 0, 3, 0x06, 0x03, 0x05]),
        Err(Error::Truncated)
    );
}

#[test]
fn invalid_values_are_rejected() {
    let block = BlockId::from_uuid(Uuid::nil());
    let zero_cols = raw_frame(0x0a, |o| {
        o.varint(REQ_ID, 1)
            .uuid(4, block.uuid())
            .varint(7, 0)
            .varint(8, 24);
    });
    assert_eq!(
        decode(&zero_cols),
        Err(Error::InvalidField {
            message: 0x0a,
            field: 7
        })
    );
    let wide_cols = raw_frame(0x0a, |o| {
        o.varint(REQ_ID, 1)
            .uuid(4, block.uuid())
            .varint(7, 70_000)
            .varint(8, 24);
    });
    assert_eq!(
        decode(&wide_cols),
        Err(Error::InvalidField {
            message: 0x0a,
            field: 7
        })
    );
    let short_uuid = raw_frame(0x05, |o| {
        o.varint(REQ_ID, 1).bytes(4, &[1, 2, 3]);
    });
    assert_eq!(
        decode(&short_uuid),
        Err(Error::InvalidField {
            message: 0x05,
            field: 4
        })
    );
    let bad_utf8 = raw_frame(0x02, |o| {
        o.varint(REQ_ID, 1).bytes(6, &[0xff]);
    });
    assert_eq!(
        decode(&bad_utf8),
        Err(Error::InvalidField {
            message: 0x02,
            field: 6
        })
    );
    let bad_kind = raw_frame(0x84, |o| {
        o.varint(13, 99);
    });
    assert_eq!(
        decode(&bad_kind),
        Err(Error::InvalidField {
            message: 0x84,
            field: 13
        })
    );
}

#[test]
fn program_event_values_are_checked() {
    let block = BlockId::from_uuid(Uuid::nil());
    let event = |kind: u64, fields: &dyn Fn(&mut Out)| {
        decode(&raw_frame(0x84, |o| {
            o.varint(13, kind).uuid(4, block.uuid());
            fields(o);
        }))
    };
    let invalid = |field| {
        Err(Error::InvalidField {
            message: 0x84,
            field,
        })
    };
    assert_eq!(
        event(18, &|o| {
            o.varint(26, 1).varint(27, 101);
        }),
        invalid(27),
        "over 100%"
    );
    assert_eq!(
        event(18, &|o| {
            o.varint(26, 5);
        }),
        invalid(26),
        "unknown state"
    );
    assert_eq!(
        event(18, &|o| {
            o.varint(26, 4);
        }),
        Err(Error::MissingField {
            message: 0x84,
            field: 27
        }),
        "paused needs a percentage"
    );
    assert_eq!(
        event(16, &|o| {
            o.varint(24, 1 << 32);
        }),
        invalid(24),
        "wider than 32 bits"
    );
    assert_eq!(
        event(16, &|_| {}),
        Err(Error::MissingField {
            message: 0x84,
            field: 25
        }),
        "neither a code nor a signal"
    );
    assert_eq!(
        event(27, &|o| {
            o.varint(44, 3);
        }),
        invalid(44),
        "an unknown selection"
    );
    assert_eq!(
        event(27, &|_| {}),
        Err(Error::MissingField {
            message: 0x84,
            field: 44
        }),
        "a clipboard write names its selection"
    );
    assert_eq!(
        event(28, &|_| {}),
        Err(Error::MissingField {
            message: 0x84,
            field: 45
        }),
        "a removal names its record"
    );
    assert_eq!(
        event(20, &|o| {
            o.varint(32, 1 << 32).bytes(6, b"vim");
        }),
        invalid(32),
        "a pid wider than 32 bits"
    );
}

#[test]
fn the_second_features_word_round_trips_and_a_missing_one_is_empty() {
    let both = Features::CLIENT_ACTIONS.union(Features::KEYMAP);
    round_trip(Message::Hello {
        version: None,
        features: both,
        resume: None,
        takeover: None,
        lazy_images: false,
    });
    // A peer that sends no second word has none of its features.
    let first_only = Message::Hello {
        version: None,
        features: Features::CLIENT_ACTIONS,
        resume: None,
        takeover: None,
        lazy_images: false,
    };
    let bytes = encode(&first_only).expect("encode");
    match decode(&bytes).expect("decode").expect("whole frame").0 {
        Message::Hello { features, .. } => assert!(!features.contains(Features::KEYMAP)),
        other => panic!("{other:?}"),
    }
    // Only the second word is ever the keymap.
    assert!(!Features::CLIENT_ACTIONS.contains(Features::KEYMAP));
    assert_eq!(
        both.intersection(Features::KEYMAP),
        Features::KEYMAP,
        "intersection covers both words"
    );
    assert_eq!(both.without(Features::KEYMAP), Features::CLIENT_ACTIONS);
}

#[test]
fn features_intersect() {
    let ours = Features::from_bits(0b0110);
    let theirs = Features::from_bits(0b0011);
    assert_eq!(ours.intersection(theirs), Features::from_bits(0b0010));
    assert!(ours.contains(Features::from_bits(0b0100)));
    assert!(!ours.contains(theirs));
    assert!(ours.contains(Features::NONE));
}

#[test]
fn near_limit_unknown_and_duplicate_fields_decode_last_value() {
    for key in [0x1e, 0x14] {
        // The review's legal 16,777,215-byte Hello payload, for both unknown
        // fields and duplicate features. Retained state is checked in field tests.
        let mut frame = Vec::with_capacity(MAX_FRAME as usize + 4);
        frame.extend_from_slice(&[0x00, 0xff, 0xff, 0xff, 0x01]);
        for _ in 0..8_388_606 {
            frame.extend_from_slice(&[key, 0]);
        }
        frame.extend_from_slice(&[0x14, 42]);
        assert_eq!(
            decode(&frame),
            Ok(Some((
                Message::Hello {
                    lazy_images: false,
                    version: None,
                    features: Features::from_bits(42),
                    resume: None,
                    takeover: None,
                },
                frame.len()
            )))
        );
        // A malformed final recognized field must still override valid fields.
        let end = frame.len() - 2;
        frame[end..].copy_from_slice(&[0x15, 0]);
        assert_eq!(
            decode(&frame),
            Err(Error::InvalidField {
                message: 1,
                field: 10
            })
        );
    }
}

#[test]
fn malformed_unknown_field_lengths_varints_and_ids_are_rejected() {
    let mut oversized_id = Writer::new();
    crate::varint::write(&mut oversized_id, (u64::from(u32::MAX) + 1) << 1);
    let cases = [
        (vec![0x1e, 0x80], Error::Truncated),
        ([vec![0x1e], vec![0x80; 10]].concat(), Error::VarintOverflow),
        (vec![0x1f, 0x80], Error::Truncated),
        ([vec![0x1f], vec![0xff; 10]].concat(), Error::VarintOverflow),
        (vec![0x1f, 2, 0], Error::Truncated),
        (
            oversized_id.into_vec(),
            Error::FieldIdTooLarge((u64::from(u32::MAX) + 1) << 1),
        ),
    ];
    for (tail, expected) in cases {
        let mut frame = raw_frame(1, |o| {
            o.varint(10, 0);
        });
        frame.extend(tail);
        let len = (frame.len() - 4) as u32;
        frame[..4].copy_from_slice(&len.to_be_bytes());
        assert_eq!(decode(&frame), Err(expected));
    }
}

#[test]
fn maximum_size_snapshot_still_round_trips() {
    // Type (1), UUID key/length/value (18), data key/length (5).
    let message = Message::Snapshot {
        block: BlockId::from_uuid(Uuid::nil()),
        data: vec![0; MAX_FRAME as usize - 24],
    };
    let frame = encode(&message).unwrap();
    assert_eq!(frame.len(), MAX_FRAME as usize + 4);
    assert_eq!(decode(&frame), Ok(Some((message, frame.len()))));
}

#[test]
fn a_cursor_needs_both_its_fields() {
    const EPOCH_ID: u32 = 17;
    const SEQ_ID: u32 = 18;
    let seq_only = raw_frame(0x01, |o| {
        o.varint(10, 0).varint(SEQ_ID, 3);
    });
    assert_eq!(
        decode(&seq_only),
        Err(Error::MissingField {
            message: 0x01,
            field: EPOCH_ID
        })
    );
    let epoch_only = raw_frame(0x81, |o| {
        o.varint(10, 0)
            .uuid(5, Uuid::nil())
            .uuid(EPOCH_ID, Uuid::nil());
    });
    assert_eq!(
        decode(&epoch_only),
        Err(Error::MissingField {
            message: 0x81,
            field: SEQ_ID
        })
    );
}

#[test]
fn feature_bits_are_distinct() {
    let all = [
        Features::REPLAY_SNAPSHOT,
        Features::CHECKPOINT_V1,
        Features::CHECKPOINT_V2,
        Features::CHECKPOINT_V3,
        Features::EVENT_SEQ,
        Features::SYNC,
        Features::INSPECT,
        Features::BLOCK_CALL,
        Features::STATUS,
        Features::TERMINAL_EVENTS,
        Features::PROGRAM_EVENTS,
        Features::LAUNCH,
        Features::PROCESS,
        Features::CAPTURE,
        Features::LABELS,
        Features::LAYOUT,
        Features::CHECKPOINT_V4,
        Features::CHECKPOINT_V5,
        Features::CHECKPOINT_V6,
        Features::TAKEOVER,
        Features::ECHO_ACK,
        Features::DATAGRAM,
        Features::IDENTITY,
    ];
    let mut seen = 0u64;
    for feature in all {
        assert_eq!(feature.bits().count_ones(), 1, "{feature:?}");
        assert_eq!(seen & feature.bits(), 0, "{feature:?} reuses a bit");
        seen |= feature.bits();
    }
}

/// An unknown transport, or a principal without an id, is refused rather
/// than guessed.
#[test]
fn a_bad_transport_or_principal_is_rejected() {
    let client = Uuid::new_v4();
    let entry = |transport: u64, principal: &[u8]| {
        raw_frame(0x8a, |o| {
            o.varint(REQ_ID, 1)
                .uuid(5, client)
                .bytes(6, b"")
                .varint(13, 4)
                .varint(41, transport)
                .bytes(42, principal)
                .bytes(43, b"");
        })
    };
    assert!(decode(&entry(1, b"uid:1")).is_ok());
    assert_eq!(
        decode(&entry(3, b"uid:1")),
        Err(Error::InvalidField {
            message: 0x8a,
            field: 41
        })
    );
    assert_eq!(
        decode(&entry(1, b"")),
        Err(Error::InvalidField {
            message: 0x8a,
            field: 42
        })
    );
}

#[test]
fn the_retired_capture_type_is_unknown() {
    let frame = raw_frame(0x0d, |out| {
        out.varint(REQ_ID, 1).uuid(4, Uuid::new_v4()).varint(19, 5);
    });
    assert_eq!(decode(&frame), Err(Error::UnknownType(0x0d)));
}

#[test]
fn an_unknown_failure_code_decodes_as_none() {
    let frame = raw_frame(0x83, |out| {
        out.varint(REQ_ID, 1).bytes(12, b"why").varint(21, 999);
    });
    assert_eq!(
        decode(&frame).expect("decode").map(|(m, _)| m),
        Some(Message::Failed {
            req: 1,
            reason: "why".into(),
            code: None
        })
    );
}

#[test]
fn malformed_block_call_args_are_invalid() {
    let block = [9u8; 16];
    // A name, then: an unknown tag; a truncated id; text that is not UTF-8;
    // a cell count over u16; a line count over u32; a name that runs past
    // the end.
    let cases: [&[u8]; 6] = [
        b"\x01a\x09",
        b"\x01a\x01\x00\x00",
        b"\x01a\x02\x01\xff",
        b"\x01a\x04\x80\x80\x04",
        b"\x01a\x05\x80\x80\x80\x80\x10",
        b"\x05ab",
    ];
    for args in cases {
        let frame = raw_frame(0x0f, |out| {
            out.varint(REQ_ID, 1)
                .bytes(4, &block)
                .bytes(22, b"terminal.format")
                .bytes(23, args);
        });
        assert!(
            matches!(decode(&frame), Err(Error::InvalidField { field: 23, .. })),
            "{args:?}"
        );
    }
}

#[test]
fn block_call_args_are_bounded_in_count() {
    use crate::args::MAX_ARGS;
    // The smallest argument: an empty name and a zero line count.
    let minimal: &[u8] = b"\x00\x05\x00";
    let frame = |count: usize| {
        raw_frame(0x0f, |out| {
            out.varint(REQ_ID, 1)
                .bytes(4, &[9; 16])
                .bytes(22, b"terminal.format")
                .bytes(23, &minimal.repeat(count));
        })
    };
    let Ok(Some((Message::BlockCall { args, .. }, _))) = decode(&frame(MAX_ARGS)) else {
        panic!("{MAX_ARGS} arguments decode");
    };
    assert_eq!(args.len(), MAX_ARGS);
    // One more, or a frame's worth, is refused rather than materialized.
    for count in [MAX_ARGS + 1, 1 << 20] {
        assert!(
            matches!(
                decode(&frame(count)),
                Err(Error::InvalidField { field: 23, .. })
            ),
            "{count}"
        );
    }
}

#[test]
fn launch_arguments_need_a_command_and_well_formed_texts() {
    let window = [9u8; 16];
    let create = |body: &dyn Fn(&mut Out)| {
        raw_frame(0x04, |out| {
            out.varint(REQ_ID, 1)
                .bytes(3, &window)
                .varint(7, 80)
                .varint(8, 24);
            body(out);
        })
    };
    // Arguments without a command; one running past the end; one not UTF-8.
    let cases: [&dyn Fn(&mut Out); 3] = [
        &|out| {
            out.bytes(30, b"\x01a");
        },
        &|out| {
            out.bytes(29, b"sh").bytes(30, b"\x05ab");
        },
        &|out| {
            out.bytes(29, b"sh").bytes(30, b"\x01\xff");
        },
    ];
    for body in cases {
        assert!(matches!(
            decode(&create(body)),
            Err(Error::InvalidField { field: 30, .. })
        ));
    }
    // A command alone runs with no arguments.
    let Ok(Some((Message::CreateBlock { launch, .. }, _))) = decode(&create(&|out| {
        out.bytes(29, b"true");
    })) else {
        panic!("a command alone decodes");
    };
    assert_eq!(
        launch.program,
        Some(Program {
            command: "true".into(),
            args: Vec::new()
        })
    );
}

#[test]
fn block_call_words_round_trip_and_are_bounded() {
    round_trip(Message::BlockCall {
        req: 1,
        block: BlockId::from_uuid(Uuid::nil()),
        method: "terminal.format".into(),
        args: vec![(
            "words".into(),
            Value::Words(vec!["a".into(), String::new()]),
        )],
    });
    // A count larger than the bytes left is refused before reading.
    let frame = raw_frame(0x0f, |out| {
        out.varint(REQ_ID, 1)
            .bytes(4, &[9; 16])
            .bytes(22, b"terminal.format")
            .bytes(23, b"\x01a\x06\xff\xff\xff\x0f");
    });
    assert!(matches!(
        decode(&frame),
        Err(Error::InvalidField { field: 23, .. })
    ));
}

#[test]
fn block_call_flags_round_trip_and_are_one_bit() {
    round_trip(Message::BlockCall {
        req: 1,
        block: BlockId::from_uuid(Uuid::nil()),
        method: "terminal.format".into(),
        args: vec![
            ("trim".into(), Value::Flag(true)),
            ("vt".into(), Value::Flag(false)),
        ],
    });
    let frame = raw_frame(0x0f, |out| {
        out.varint(REQ_ID, 1)
            .bytes(4, &[9; 16])
            .bytes(22, b"terminal.format")
            .bytes(23, b"\x02vt\x07\x02");
    });
    assert!(matches!(
        decode(&frame),
        Err(Error::InvalidField { field: 23, .. })
    ));
}

#[test]
fn a_rename_names_exactly_one_entity() {
    const RENAME: u8 = 0x10;
    let (session, block) = (Uuid::new_v4(), Uuid::new_v4());
    let none = raw_frame(RENAME, |out| {
        out.varint(REQ_ID, 1).bytes(6, b"x");
    });
    let two = raw_frame(RENAME, |out| {
        out.varint(REQ_ID, 1)
            .uuid(2, session)
            .uuid(4, block)
            .bytes(6, b"x");
    });
    for frame in [none, two] {
        assert!(matches!(
            decode(&frame),
            Err(Error::InvalidField {
                message: RENAME,
                ..
            })
        ));
    }
}

#[test]
fn a_block_entry_from_an_older_server_has_an_empty_name() {
    const ENTRY: u8 = 0x8a;
    let frame = raw_frame(ENTRY, |out| {
        out.varint(REQ_ID, 1)
            .varint(13, 3)
            .uuid(4, Uuid::nil())
            .uuid(3, Uuid::nil())
            .bytes(20, b"")
            .varint(7, 80)
            .varint(8, 24);
    });
    let Ok(Some((Message::Entry { entry, .. }, _))) = decode(&frame) else {
        panic!("a block entry");
    };
    assert!(matches!(entry, Entry::Block { name, .. } if name.is_empty()));
}

/// `block` beside a second block.
fn split_layout(block: BlockId) -> Layout {
    let other = BlockId::from_uuid(Uuid::new_v4());
    format!("cols50({block},{other})")
        .parse()
        .expect("a layout")
}

#[test]
fn a_bad_side_or_layout_is_refused() {
    const SPLIT: u8 = 0x12;
    let side = raw_frame(SPLIT, |out| {
        out.varint(REQ_ID, 1).uuid(4, Uuid::nil()).varint(33, 4);
    });
    assert!(matches!(
        decode(&side),
        Err(Error::InvalidField { field: 33, .. })
    ));
    const EVENT: u8 = 0x84;
    let layout = raw_frame(EVENT, |out| {
        out.varint(13, 25)
            .uuid(3, Uuid::nil())
            .bytes(34, b"cols50(");
    });
    assert!(matches!(
        decode(&layout),
        Err(Error::InvalidField { field: 34, .. })
    ));
}

#[test]
fn a_window_entry_from_an_older_server_has_no_layout() {
    const ENTRY: u8 = 0x8a;
    let frame = raw_frame(ENTRY, |out| {
        out.varint(REQ_ID, 1)
            .varint(13, 2)
            .uuid(3, Uuid::nil())
            .uuid(2, Uuid::nil())
            .bytes(6, b"w");
    });
    let Ok(Some((Message::Entry { entry, .. }, _))) = decode(&frame) else {
        panic!("a window entry");
    };
    assert!(matches!(
        entry,
        Entry::Window {
            layout: None,
            zoomed: None,
            ..
        }
    ));
}

#[test]
fn an_unknown_echo_mode_decodes_as_unknown() {
    let block = Uuid::new_v4();
    let frame = raw_frame(0x8c, |out| {
        out.uuid(4, block).varint(37, 9);
    });
    assert_eq!(
        decode(&frame).expect("decode").map(|(m, _)| m),
        Some(Message::EchoMode {
            block: BlockId::from_uuid(block),
            mode: Echo::Unknown,
        })
    );
}

#[test]
fn a_datagram_key_never_shows_in_debug_and_a_short_one_is_refused() {
    let message = Message::Datagram {
        req: 1,
        port: 60001,
        id: [1; 8],
        key: DatagramKey([0xab; 32]),
    };
    let shown = format!("{message:?}");
    assert!(
        shown.contains("DatagramKey(..)") && !shown.contains("171"),
        "{shown}"
    );
    let short = raw_frame(0x8d, |out| {
        out.varint(1, 1)
            .varint(38, 60001)
            .bytes(39, &[1; 8])
            .bytes(40, &[0xab; 31]);
    });
    assert!(decode(&short).is_err());
}

#[test]
fn a_version_that_is_not_short_printable_ascii_is_dropped() {
    let long = "1".repeat(65);
    for bad in ["0.1.0\x1b[2J", "", long.as_str()] {
        let frame = encode(&Message::Hello {
            lazy_images: false,
            version: Some(bad.into()),
            features: Features::NONE,
            resume: None,
            takeover: None,
        })
        .expect("encode");
        let (decoded, _) = decode(&frame).expect("decode").expect("whole frame");
        let Message::Hello { version, .. } = decoded else {
            panic!("expected Hello");
        };
        assert_eq!(version, None, "{bad:?}");
    }
    let frame = raw_frame(0x01, |out| {
        out.varint(10, 0);
        out.bytes(57, &[0xff, 0xfe]);
    });
    let (decoded, _) = decode(&frame)
        .expect("bad UTF-8 decodes")
        .expect("whole frame");
    assert!(matches!(decoded, Message::Hello { version: None, .. }));
}

#[test]
fn a_signal_outside_the_closed_set_is_refused() {
    let block = BlockId::from_uuid(Uuid::new_v4());
    let frame = raw_frame(0x28, |o| {
        o.varint(REQ_ID, 1).uuid(4, block.uuid()).varint(25, 10);
    });
    assert_eq!(
        decode(&frame),
        Err(Error::InvalidField {
            message: 0x28,
            field: 25
        })
    );
}

#[test]
fn block_signals_keep_their_linux_numbers_and_names() {
    let pairs: Vec<(u8, &str)> = BlockSignal::ALL
        .iter()
        .map(|s| (s.number(), s.name()))
        .collect();
    assert_eq!(
        pairs,
        [
            (1, "hup"),
            (2, "int"),
            (9, "kill"),
            (15, "term"),
            (18, "cont"),
            (19, "stop")
        ]
    );
    for signal in BlockSignal::ALL {
        assert_eq!(BlockSignal::from_name(signal.name()), Some(signal));
        assert_eq!(
            BlockSignal::from_number(signal.number().into()),
            Some(signal)
        );
    }
    assert_eq!(BlockSignal::from_name("usr1"), None);
}

#[test]
fn agent_meta_round_trips_in_a_launch_and_an_entry() {
    let meta = AgentMeta {
        agent: "claude".into(),
        role: "critic".into(),
        card: "#1570".into(),
    };
    round_trip(Message::CreateBlock {
        req: 1,
        window: WindowId::from_uuid(Uuid::from_bytes([9; 16])),
        size: Size::new(80, 24).expect("size"),
        launch: Launch {
            agent: Some(meta.clone()),
            ..Launch::default()
        },
    });
    round_trip(Message::Entry {
        req: 1,
        entry: Entry::Agent {
            block: BlockId::from_uuid(Uuid::from_bytes([8; 16])),
            meta,
        },
    });
}

#[test]
fn a_launch_in_a_blocks_workspace_round_trips() {
    round_trip(Message::Split {
        req: 1,
        block: BlockId::from_uuid(Uuid::from_bytes([7; 16])),
        side: Side::Right,
        launch: Launch {
            workspace_of: Some(BlockId::from_uuid(Uuid::from_bytes([6; 16]))),
            ..Launch::default()
        },
    });
}

#[test]
fn a_launch_of_a_plugins_block_type_round_trips() {
    round_trip(Message::CreateBlock {
        req: 1,
        window: WindowId::from_uuid(Uuid::from_bytes([3; 16])),
        size: Size::new(80, 24).unwrap(),
        launch: Launch {
            block_type: Some("counter".into()),
            ..Launch::default()
        },
    });
}

#[test]
fn a_launch_key_and_its_entry_round_trip() {
    round_trip(Message::CreateBlock {
        req: 1,
        window: WindowId::from_uuid(Uuid::from_bytes([3; 16])),
        size: Size::new(80, 24).unwrap(),
        launch: Launch {
            key: Some("s7:g2".into()),
            ..Launch::default()
        },
    });
    round_trip(Message::Entry {
        req: 1,
        entry: Entry::LaunchKey {
            block: BlockId::from_uuid(Uuid::from_bytes([4; 16])),
            key: "s7:g2".into(),
        },
    });
}

#[test]
fn a_launch_key_that_is_empty_long_or_unprintable_is_malformed() {
    let long = "x".repeat(Launch::KEY_MAX + 1);
    for key in ["", long.as_str(), "a\nb", "a\u{202E}b"] {
        let frame = raw_frame(0x04, |out| {
            out.varint(REQ_ID, 1)
                .bytes(3, &[9u8; 16])
                .varint(7, 80)
                .varint(8, 24)
                .bytes(86, key.as_bytes());
        });
        assert!(decode(&frame).is_err(), "{key:?}");
    }
}

#[test]
fn agent_meta_is_all_three_texts_and_printable_or_malformed() {
    let create = |body: &dyn Fn(&mut Out)| {
        raw_frame(0x04, |out| {
            out.varint(REQ_ID, 1)
                .bytes(3, &[9u8; 16])
                .varint(7, 80)
                .varint(8, 24);
            body(out);
        })
    };
    let long = "x".repeat(AgentMeta::MAX_LEN + 1);
    let cases: [&dyn Fn(&mut Out); 4] = [
        &|out| {
            out.bytes(72, b"claude");
        },
        &|out| {
            out.bytes(73, b"builder").bytes(74, b"#1");
        },
        &|out| {
            out.bytes(72, b"a\x1b[31m").bytes(73, b"r").bytes(74, b"c");
        },
        &|out| {
            out.bytes(72, long.as_bytes())
                .bytes(73, b"r")
                .bytes(74, b"c");
        },
    ];
    for body in cases {
        assert!(decode(&create(body)).is_err());
    }
}

#[test]
fn agent_meta_refuses_bidi_and_zero_width_characters() {
    let with = |c: char| AgentMeta {
        agent: "claude".into(),
        role: "builder".into(),
        card: format!("#15{c}72"),
    };
    assert!(with('7').is_valid());
    for c in [
        '\u{200B}', '\u{200F}', '\u{202E}', '\u{2066}', '\u{2069}', '\u{FEFF}',
    ] {
        assert!(!with(c).is_valid(), "{c:?}");
    }
}

/// A name list past the wire bound is refused before it is split into
/// entries; the largest allowed list still decodes (C44).
#[test]
fn an_action_list_past_the_wire_bound_is_refused() {
    let names = vec!["a".repeat(64); 128];
    round_trip(Message::SetActions {
        req: 1,
        actions: names,
    });
    let frame = encode(&Message::SetActions {
        req: 2,
        actions: vec![String::new(); crate::message::ACTIONS_WIRE_MAX + 2],
    })
    .expect("encode");
    assert!(matches!(decode(&frame), Err(Error::InvalidField { .. })));
}
