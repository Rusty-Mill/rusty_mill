//! The recorder on what a real Rocket League sent (`live_freeplay_slice.bin`): the capture
//! format comes out the other end, with no BakkesMod anywhere.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use rb_capture_ingest::{write_frames, CaptureFileSource};
use rb_domain::PhysicsStateSource;
use rb_rl_game_bridge::{decode_game_packet_strict, Clump, GameFolder, Recorder};
use rb_rlbot_wire::frame::FrameDecoder;

const SLICE: &[u8] = include_bytes!("fixtures/live_freeplay_slice.bin");

#[test]
fn a_live_freeplay_slice_becomes_a_readable_capture() {
    let (mut decoder, mut folder, mut recorder) =
        (FrameDecoder::new(), GameFolder::new(), Recorder::new());
    decoder.push(SLICE);
    let mut frames = Vec::new();
    while let Some(payload) = decoder.next_frame() {
        let bundle = decode_game_packet_strict(&payload).unwrap();
        let map_just_loaded = folder.apply(&bundle);
        let clump = Clump {
            packet: folder.packet(),
            map_just_loaded,
        };
        frames.extend(recorder.on_clump(&clump));
    }
    assert!(frames.len() > 100, "{} ticks", frames.len());
    assert!(frames.len() < 250, "repeats are dropped");
    assert!(frames
        .windows(2)
        .all(|w| w[0].timestamp_secs < w[1].timestamp_secs));
    assert_eq!(frames[0].timestamp_secs, 0.0);
    assert!(frames.iter().any(|f| !f.cars.is_empty()), "the human car");

    let path = std::env::temp_dir().join("rb_rl_game_bridge_live_capture_test.jsonl");
    write_frames(&frames, std::fs::File::create(&path).unwrap()).unwrap();
    let back = CaptureFileSource::new(path.clone()).frames();
    std::fs::remove_file(&path).ok();
    assert_eq!(back.unwrap(), frames);
}
