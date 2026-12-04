use super::*;
use crate::store::Started;

fn block() -> BlockRt {
    let started = Started {
        shell: true,
        read_only: true,
        program: "sh".into(),
        args: vec![],
        cwd: "/".into(),
        workspace: Default::default(),
    };
    let mut rt = BlockRt::read_only(Grid::new(40, 6), AnsiParser::new(), started);
    rt.unsaved = false;
    rt
}

fn print(rt: &mut BlockRt, text: &[u8]) {
    rt.parser.advance(&mut rt.grid, text);
}

fn long_idle(rt: &mut BlockRt) {
    rt.active = Instant::now() - Duration::from_secs(3600);
}

const HOUR: Duration = Duration::from_secs(1800);

#[test]
fn a_parked_block_wakes_to_an_identical_screen() {
    let mut rt = block();
    rt.grid.set_scrollback_max(500);
    print(
        &mut rt,
        b"\x1b]0;a title\x07\x1b]7;file:///tmp/x\x07\x1b[31mred\x1b[0m \x1b]8;;http://e/\x07link\x1b]8;;\x07\r\n",
    );
    for n in 0..40 {
        print(&mut rt, format!("line {n} \u{1F600} \u{e9}\r\n").as_bytes());
    }
    print(&mut rt, b"\x1b[?25l\x1b[?1h\x1b[3;4H");
    let before = rt.grid.encode_snapshot();
    let parser_before = checkpoint::encode(&rt.grid, &rt.parser).unwrap();
    long_idle(&mut rt);
    assert!(rt.parkable(HOUR, true));
    rt.park().unwrap();
    assert!(rt.is_parked());
    // A stand-in: one cell, but the title and directory listings read.
    assert_eq!((rt.grid.cols, rt.grid.rows), (1, 1));
    assert_eq!(rt.grid.title, "a title");
    assert_eq!(terminal_cwd(&rt), "file:///tmp/x");
    rt.rouse().unwrap();
    assert!(!rt.is_parked());
    assert_eq!(rt.grid.encode_snapshot(), before);
    assert_eq!(
        checkpoint::encode(&rt.grid, &rt.parser).unwrap(),
        parser_before
    );
    assert_eq!(rt.grid.scrollback_max(), 500);
    assert!(rt.grid.collect_program_status);
    assert!(rt.active.elapsed() < Duration::from_secs(60));
}

fn terminal_cwd(rt: &BlockRt) -> &str {
    &rt.grid.cwd
}

#[test]
fn parking_twice_and_waking_twice_change_nothing() {
    let mut rt = block();
    print(&mut rt, b"hello\r\n");
    let before = rt.grid.encode_snapshot();
    for _ in 0..2 {
        long_idle(&mut rt);
        rt.park().unwrap();
        rt.rouse().unwrap();
        rt.rouse().unwrap();
    }
    assert_eq!(rt.grid.encode_snapshot(), before);
}

#[test]
fn a_parked_block_keeps_its_screen_for_the_store() {
    let mut rt = block();
    print(&mut rt, b"saved text\r\n");
    let live = rt.screen_bytes().unwrap();
    long_idle(&mut rt);
    rt.park().unwrap();
    let parked = rt.screen_bytes().unwrap();
    let (grid, _) = checkpoint::decode(&parked).unwrap();
    let (want, _) = checkpoint::decode(&live).unwrap();
    assert_eq!(grid.encode_snapshot(), want.encode_snapshot());
}

#[test]
fn only_a_block_idle_long_enough_and_saved_is_parked() {
    let mut rt = block();
    assert!(!rt.parkable(HOUR, true), "just used");
    long_idle(&mut rt);
    assert!(rt.parkable(HOUR, true));
    rt.unsaved = true;
    assert!(!rt.parkable(HOUR, true), "unsaved, with a store");
    assert!(rt.parkable(HOUR, false), "unsaved, no store to wait for");
    rt.unsaved = false;
    rt.replay = Some("record".into());
    assert!(!rt.parkable(HOUR, true), "a replay");
    rt.replay = None;
    rt.park().unwrap();
    assert!(!rt.parkable(HOUR, true), "already parked");
}

#[test]
fn a_damaged_snapshot_leaves_the_block_parked_with_an_error() {
    let mut rt = block();
    print(&mut rt, b"x");
    rt.park().unwrap();
    rt.parked.as_mut().unwrap().snapshot.truncate(8);
    assert!(rt.rouse().is_err());
    assert!(rt.is_parked(), "the snapshot is kept, not lost");
}

#[test]
fn spilling_resumes_after_a_wake() {
    let mut rt = block();
    rt.grid.spill_evicted(true);
    rt.park().unwrap();
    rt.spool = None;
    rt.rouse().unwrap();
    // No spool, so the wake leaves spilling off: spilling is on exactly
    // while the block has a spool.
    assert!(rt.grid.take_spilled().is_empty());
}

#[test]
fn the_shell_phase_survives_parking() {
    for (mark, phase) in [
        (&b"\x1b]133;A\x07"[..], ShellPhase::Prompt),
        (b"\x1b]133;C\x07", ShellPhase::Running),
        (b"\x1b]133;D;0\x07", ShellPhase::Finished),
    ] {
        let mut rt = block();
        print(&mut rt, mark);
        assert_eq!(rt.grid.shell_phase(), Some(phase));
        rt.park().unwrap();
        assert_eq!(rt.grid.shell_phase(), None, "the stand-in knows nothing");
        rt.rouse().unwrap();
        assert_eq!(rt.grid.shell_phase(), Some(phase));
    }
    let mut rt = block();
    rt.park().unwrap();
    rt.rouse().unwrap();
    assert_eq!(rt.grid.shell_phase(), None, "a shell with no integration");
}
