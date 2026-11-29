//! The segment log's own tests: framing, sealing, the recovery rule,
//! hints, checked reads, and PAGED-T2's fault cases at this layer
//! (paged-records design §13).

use super::*;
use crate::test_support::fresh_temp_dir;

const TAG: &str = "segment_log::tests::Record";
const UUID: [u8; UUID_LEN] = [7; UUID_LEN];
const W: usize = 4;

fn config(dir: &Path, segment_bytes: u32) -> LogConfig {
    LogConfig {
        path: dir.join("store.mmap"),
        tag: TAG,
        store_uuid: UUID,
        id_width: W,
        segment_bytes,
    }
}

fn small(dir: &Path) -> LogConfig {
    config(dir, MIN_SEGMENT_BYTES)
}

fn id(n: u32) -> [u8; W] {
    n.to_le_bytes()
}

fn body(n: u32, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (n as usize).wrapping_add(i) as u8)
        .collect()
}

fn put(log: &SegmentLog, n: u32, len: usize) -> Location {
    log.append(EntryKind::Put, &id(n), &body(n, len), LogSync::Now)
        .unwrap()
}

fn location(segment: u32, row: &Row) -> Location {
    Location {
        segment,
        offset: row.offset,
        len: row.len,
        seq: row.seq,
    }
}

/// The key directory §7.7 step 4 builds: highest `seq` wins, an equal
/// `seq` goes to the higher segment, a tombstone removes its id.
fn live(segments: &[SegmentRows]) -> BTreeMap<Vec<u8>, Location> {
    let mut best: BTreeMap<Vec<u8>, (u64, u32, Option<Location>)> = BTreeMap::new();
    for segment in segments {
        for row in &segment.rows {
            let wins = best
                .get(&row.id)
                .is_none_or(|&(seq, number, _)| (row.seq, segment.segment) > (seq, number));
            if wins {
                let value = match row.kind {
                    EntryKind::Put => Some(location(segment.segment, row)),
                    EntryKind::Tombstone => None,
                };
                best.insert(row.id.clone(), (row.seq, segment.segment, value));
            }
        }
    }
    best.into_iter()
        .filter_map(|(id, (_, _, value))| value.map(|at| (id, at)))
        .collect()
}

fn ids(segments: &[SegmentRows]) -> Vec<u32> {
    segments
        .iter()
        .flat_map(|segment| segment.rows.iter())
        .map(|row| u32::from_le_bytes(row.id.as_slice().try_into().unwrap()))
        .collect()
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

#[test]
fn options_out_of_range_are_refused() {
    assert!((MIN_SEGMENT_BYTES..=MAX_SEGMENT_BYTES).contains(&DEFAULT_SEGMENT_BYTES));
    let dir = fresh_temp_dir("seglog_options").unwrap();
    for bytes in [MIN_SEGMENT_BYTES - 1, MAX_SEGMENT_BYTES + 1] {
        assert!(matches!(
            SegmentLog::create(config(&dir, bytes)),
            Err(SegmentError::Invalid(_))
        ));
    }
    let mut zero_width = small(&dir);
    zero_width.id_width = 0;
    assert!(matches!(
        SegmentLog::create(zero_width),
        Err(SegmentError::Invalid(_))
    ));
    assert!(
        list_segments(&small(&dir)).unwrap().is_empty(),
        "nothing created"
    );
}

#[test]
fn create_refuses_an_existing_log_and_open_a_missing_one() {
    let dir = fresh_temp_dir("seglog_exists").unwrap();
    assert!(matches!(
        SegmentLog::open(small(&dir)),
        Err(SegmentError::Missing { .. })
    ));
    drop(SegmentLog::create(small(&dir)).unwrap());
    assert!(matches!(
        SegmentLog::create(small(&dir)),
        Err(SegmentError::Invalid(_))
    ));
}

#[test]
fn entries_read_back_and_survive_reopen() {
    let dir = fresh_temp_dir("seglog_round_trip").unwrap();
    let log = SegmentLog::create(small(&dir)).unwrap();
    let one = put(&log, 1, 10);
    let two = put(&log, 2, 0);
    let gone = log
        .append(EntryKind::Tombstone, &id(1), &[], LogSync::Now)
        .unwrap();
    let three = put(&log, 3, 300);
    assert_eq!(
        [one.seq, two.seq, gone.seq, three.seq],
        [1, 2, 3, 4],
        "one seq per write, increasing"
    );
    assert_eq!(one.offset as usize, SEGMENT_HEADER_LEN);
    assert_eq!(log.read(&one, &id(1)).unwrap(), body(1, 10));
    assert_eq!(log.read(&two, &id(2)).unwrap(), Vec::<u8>::new());
    assert_eq!(log.read(&three, &id(3)).unwrap(), body(3, 300));
    drop(log);

    let opened = SegmentLog::open(small(&dir)).unwrap();
    assert_eq!((opened.hints_rejected, opened.tail_bytes_dropped), (0, 0));
    assert_eq!(ids(&opened.segments), vec![1, 2, 1, 3]);
    let live = live(&opened.segments);
    assert_eq!(live.keys().count(), 2, "the tombstone removed id 1");
    assert_eq!(live[&id(3).to_vec()], three);
    assert_eq!(opened.log.next_seq().unwrap(), 5);
    assert_eq!(opened.log.read(&three, &id(3)).unwrap(), body(3, 300));
    assert_eq!(put(&opened.log, 4, 1).seq, 5);
}

#[test]
fn a_log_of_another_store_or_schema_is_foreign() {
    let dir = fresh_temp_dir("seglog_foreign").unwrap();
    drop(SegmentLog::create(small(&dir)).unwrap());
    let mut other_store = small(&dir);
    other_store.store_uuid = [9; UUID_LEN];
    assert!(matches!(
        SegmentLog::open(other_store),
        Err(SegmentError::Foreign { .. })
    ));
    let mut other_schema = small(&dir);
    other_schema.tag = "segment_log::tests::Other";
    assert!(matches!(
        SegmentLog::open(other_schema),
        Err(SegmentError::Foreign { .. })
    ));
}

#[test]
fn bad_append_inputs_write_nothing() {
    let dir = fresh_temp_dir("seglog_inputs").unwrap();
    let log = SegmentLog::create(small(&dir)).unwrap();
    let seg = small(&dir).segment_path(1);
    let before = file_len(&seg);
    assert!(matches!(
        log.append(EntryKind::Put, &[1, 2], b"x", LogSync::Now),
        Err(SegmentError::Invalid(_))
    ));
    assert!(matches!(
        log.append(EntryKind::Tombstone, &id(1), b"x", LogSync::Now),
        Err(SegmentError::Invalid(_))
    ));
    assert!(matches!(
        log.append_with_seq(EntryKind::Put, &id(1), b"x", 0, LogSync::Now),
        Err(SegmentError::Invalid(_))
    ));
    assert_eq!(file_len(&seg), before);
    assert!(!log.is_poisoned());
}

#[test]
fn a_full_segment_is_sealed_with_a_hint_and_open_trusts_it() {
    let dir = fresh_temp_dir("seglog_seal").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    let written: Vec<Location> = (0..20).map(|n| put(&log, n, 10_000)).collect();
    let numbers = log.segment_numbers().unwrap();
    assert!(numbers.len() >= 3, "{numbers:?}");
    let active = *numbers.last().unwrap();
    for &number in &numbers {
        assert!(file_len(&cfg.segment_path(number)) <= u64::from(cfg.segment_bytes));
        assert_eq!(
            cfg.hint_path(number).exists(),
            number != active,
            "segment {number}"
        );
    }
    drop(log);

    let opened = SegmentLog::open(cfg).unwrap();
    assert_eq!(opened.hints_rejected, 0);
    assert_eq!(opened.log.hint_failures().unwrap(), 0);
    assert_eq!(ids(&opened.segments), (0..20).collect::<Vec<_>>());
    let live = live(&opened.segments);
    for (n, at) in (0..20).zip(&written) {
        assert_eq!(&live[&id(n).to_vec()], at);
        assert_eq!(opened.log.read(at, &id(n)).unwrap(), body(n, 10_000));
    }
}

#[test]
fn a_record_larger_than_a_segment_gets_one_of_its_own() {
    let dir = fresh_temp_dir("seglog_oversized").unwrap();
    let log = SegmentLog::create(small(&dir)).unwrap();
    put(&log, 1, 10);
    let big = put(&log, 2, MIN_SEGMENT_BYTES as usize + 1000);
    assert_eq!((big.segment, big.offset as usize), (2, SEGMENT_HEADER_LEN));
    let after = put(&log, 3, 10);
    assert_eq!(after.segment, 3);
    assert_eq!(
        log.read(&big, &id(2)).unwrap(),
        body(2, MIN_SEGMENT_BYTES as usize + 1000)
    );
}

#[test]
fn a_clean_close_writes_the_active_hint_and_open_removes_it() {
    let dir = fresh_temp_dir("seglog_close").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    put(&log, 1, 50);
    log.append(EntryKind::Put, &id(2), b"deferred", LogSync::Deferred)
        .unwrap();
    log.close().unwrap();
    assert!(cfg.hint_path(1).exists());

    let opened = SegmentLog::open(cfg.clone()).unwrap();
    assert_eq!(opened.hints_rejected, 0);
    assert_eq!(ids(&opened.segments), vec![1, 2]);
    assert!(
        !cfg.hint_path(1).exists(),
        "the active hint goes before the first append"
    );
    put(&opened.log, 3, 5);
    drop(opened);
    let reopened = SegmentLog::open(cfg).unwrap();
    assert_eq!(ids(&reopened.segments), vec![1, 2, 3]);
}

#[test]
fn a_torn_tail_of_the_active_segment_is_dropped_and_appends_resume() {
    let dir = fresh_temp_dir("seglog_torn_tail").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    put(&log, 1, 20);
    let two = put(&log, 2, 20);
    drop(log);
    let seg = cfg.segment_path(1);
    let full = file_len(&seg);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&seg)
        .unwrap()
        .set_len(full - 3)
        .unwrap();

    let opened = SegmentLog::open(cfg.clone()).unwrap();
    let frame = frame_len(W, two.len);
    assert_eq!(opened.tail_bytes_dropped, frame - 3);
    assert_eq!(ids(&opened.segments), vec![1]);
    assert_eq!(file_len(&seg), full - frame);
    put(&opened.log, 3, 20);
    drop(opened);
    assert_eq!(ids(&SegmentLog::open(cfg).unwrap().segments), vec![1, 3]);
}

#[test]
fn a_zeroed_tail_is_dropped() {
    let dir = fresh_temp_dir("seglog_zero_tail").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    put(&log, 1, 20);
    drop(log);
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(cfg.segment_path(1))
        .unwrap();
    file.write_all(&[0u8; 100]).unwrap();
    drop(file);
    let opened = SegmentLog::open(cfg).unwrap();
    assert_eq!(opened.tail_bytes_dropped, 100);
    assert_eq!(ids(&opened.segments), vec![1]);
}

#[test]
fn a_bad_entry_in_a_sealed_segment_refuses_the_open() {
    let dir = fresh_temp_dir("seglog_sealed_corrupt").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    let one = put(&log, 1, 20);
    log.seal().unwrap();
    put(&log, 2, 20);
    drop(log);
    // A trusted hint would skip the scan; corruption is found by scanning.
    std::fs::remove_file(cfg.hint_path(1)).unwrap();
    let seg = cfg.segment_path(1);
    let mut bytes = std::fs::read(&seg).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    std::fs::write(&seg, &bytes).unwrap();
    match SegmentLog::open(cfg) {
        Err(SegmentError::Corrupt { path, offset, .. }) => {
            assert_eq!(path, seg);
            assert_eq!(offset, u64::from(one.offset));
        }
        other => panic!("expected Corrupt, got {other:?}"),
    }
}

#[test]
fn a_torn_header_on_the_highest_segment_is_recreated() {
    let dir = fresh_temp_dir("seglog_torn_header").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    put(&log, 1, 20);
    log.seal().unwrap();
    drop(log);
    let seg2 = cfg.segment_path(2);
    let header = std::fs::read(&seg2).unwrap();
    std::fs::write(&seg2, &header[..10]).unwrap();

    let opened = SegmentLog::open(cfg.clone()).unwrap();
    assert_eq!(ids(&opened.segments), vec![1]);
    assert_eq!(file_len(&seg2), SEGMENT_HEADER_LEN as u64, "recreated");
    assert_eq!(put(&opened.log, 2, 5).segment, 2);
    drop(opened);

    // A short highest segment that is not a header prefix is corruption.
    std::fs::write(&seg2, b"not a header").unwrap();
    assert!(matches!(
        SegmentLog::open(cfg),
        Err(SegmentError::Corrupt { .. })
    ));
}

#[test]
fn a_torn_first_segment_is_recreated_empty() {
    let dir = fresh_temp_dir("seglog_torn_first").unwrap();
    let cfg = small(&dir);
    drop(SegmentLog::create(cfg.clone()).unwrap());
    let seg1 = cfg.segment_path(1);
    let header = std::fs::read(&seg1).unwrap();
    std::fs::write(&seg1, &header[..5]).unwrap();
    let opened = SegmentLog::open(cfg).unwrap();
    assert_eq!(ids(&opened.segments), Vec::<u32>::new());
    assert_eq!(put(&opened.log, 1, 5).seq, 1);
}

/// Seal two segments of three equal-size puts each; return the clean
/// open's rows.
fn two_sealed_segments(cfg: &LogConfig, salt: u32) -> Vec<SegmentRows> {
    let log = SegmentLog::create(cfg.clone()).unwrap();
    for n in 0..3 {
        put(&log, n + salt, 100);
    }
    log.seal().unwrap();
    for n in 3..6 {
        put(&log, n + salt, 100);
    }
    log.seal().unwrap();
    drop(log);
    SegmentLog::open(cfg.clone()).unwrap().segments
}

fn assert_hint_ignored(cfg: &LogConfig, expected: &[SegmentRows]) {
    let opened = SegmentLog::open(cfg.clone()).unwrap();
    assert_eq!(opened.hints_rejected, 1);
    assert_eq!(opened.segments, expected, "every record still found");
    drop(opened);
    let again = SegmentLog::open(cfg.clone()).unwrap();
    assert_eq!(
        again.hints_rejected, 0,
        "the sealed segment's hint was rebuilt"
    );
}

#[test]
fn a_hint_swapped_in_from_another_store_is_ignored() {
    let a = fresh_temp_dir("seglog_hint_swap_a").unwrap();
    let b = fresh_temp_dir("seglog_hint_swap_b").unwrap();
    let cfg_a = small(&a);
    let mut cfg_b = small(&b);
    cfg_b.store_uuid = [8; UUID_LEN];
    let expected = two_sealed_segments(&cfg_a, 0);
    two_sealed_segments(&cfg_b, 100);
    assert_eq!(
        file_len(&cfg_a.segment_path(1)),
        file_len(&cfg_b.segment_path(1)),
        "same lengths, so only identity tells them apart"
    );
    std::fs::copy(cfg_b.hint_path(1), cfg_a.hint_path(1)).unwrap();
    assert_hint_ignored(&cfg_a, &expected);
}

#[test]
fn a_hint_left_from_an_earlier_segment_with_the_same_number_is_ignored() {
    let dir = fresh_temp_dir("seglog_hint_stale").unwrap();
    let cfg = small(&dir);
    let expected = two_sealed_segments(&cfg, 0);
    let seg1 = cfg.segment_path(1);
    let stale = hint::encode(&cfg.expect(1, 99, file_len(&seg1)), &expected[0].rows);
    hint::install(&cfg.hint_path(1), &stale).unwrap();
    assert_hint_ignored(&cfg, &expected);
}

#[test]
fn a_hint_row_past_the_segment_end_is_ignored() {
    let dir = fresh_temp_dir("seglog_hint_bounds").unwrap();
    let cfg = small(&dir);
    let expected = two_sealed_segments(&cfg, 0);
    let mut rows = expected[0].rows.clone();
    if let Some(last) = rows.last_mut() {
        last.len += 1000;
    }
    let bad = hint::encode(&cfg.expect(1, 1, file_len(&cfg.segment_path(1))), &rows);
    hint::install(&cfg.hint_path(1), &bad).unwrap();
    assert_hint_ignored(&cfg, &expected);
}

#[test]
fn a_hint_with_a_bad_crc_is_ignored() {
    let dir = fresh_temp_dir("seglog_hint_crc").unwrap();
    let cfg = small(&dir);
    let expected = two_sealed_segments(&cfg, 0);
    let mut bytes = std::fs::read(cfg.hint_path(1)).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x01;
    std::fs::write(cfg.hint_path(1), &bytes).unwrap();
    assert_hint_ignored(&cfg, &expected);
}

#[test]
fn a_read_of_an_older_version_is_corrupt_and_poisons() {
    let dir = fresh_temp_dir("seglog_read_older").unwrap();
    let log = SegmentLog::create(small(&dir)).unwrap();
    let old = put(&log, 1, 10);
    let new = put(&log, 1, 12);
    let stale = Location {
        seq: new.seq,
        ..old
    };
    assert!(matches!(
        log.read(&stale, &id(1)),
        Err(SegmentError::Corrupt { .. })
    ));
    assert!(log.is_poisoned());
    assert!(matches!(
        log.append(EntryKind::Put, &id(2), b"x", LogSync::Now),
        Err(SegmentError::Poisoned { .. })
    ));
    assert_eq!(
        log.read(&new, &id(1)).unwrap(),
        body(1, 12),
        "reads keep working"
    );
}

#[test]
fn a_read_of_another_ids_entry_is_corrupt() {
    let dir = fresh_temp_dir("seglog_read_other").unwrap();
    let log = SegmentLog::create(small(&dir)).unwrap();
    put(&log, 1, 10);
    let two = put(&log, 2, 10);
    assert!(matches!(
        log.read(&two, &id(1)),
        Err(SegmentError::Corrupt { .. })
    ));
    assert!(log.is_poisoned());
}

#[test]
fn a_read_with_a_bad_crc_is_corrupt() {
    let dir = fresh_temp_dir("seglog_read_crc").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    let one = put(&log, 1, 10);
    let seg = cfg.segment_path(1);
    let mut bytes = std::fs::read(&seg).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    std::fs::write(&seg, &bytes).unwrap();
    assert!(matches!(
        log.read(&one, &id(1)),
        Err(SegmentError::Corrupt { .. })
    ));
}

#[test]
fn a_copied_entry_keeps_its_seq() {
    let dir = fresh_temp_dir("seglog_copy").unwrap();
    let log = SegmentLog::create(small(&dir)).unwrap();
    for n in 0..5 {
        put(&log, n, 1);
    }
    let next = log.next_seq().unwrap();
    let copy = log
        .append_with_seq(EntryKind::Put, &id(1), &body(1, 1), 2, LogSync::Now)
        .unwrap();
    assert_eq!(copy.seq, 2);
    assert_eq!(
        log.next_seq().unwrap(),
        next,
        "an older seq does not move it"
    );
    log.append_with_seq(EntryKind::Put, &id(9), b"x", 50, LogSync::Now)
        .unwrap();
    assert_eq!(log.next_seq().unwrap(), 51);
}

#[test]
fn removing_a_sealed_segment_makes_the_next_one_oldest() {
    let dir = fresh_temp_dir("seglog_remove").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    put(&log, 1, 10);
    log.seal().unwrap();
    put(&log, 2, 10);
    log.seal().unwrap();
    assert_eq!(log.segment_numbers().unwrap(), vec![1, 2, 3]);
    assert!(!log.is_oldest(2).unwrap());
    assert!(matches!(
        log.remove_segment(3),
        Err(SegmentError::Invalid(_))
    ));
    log.remove_segment(1).unwrap();
    assert!(!cfg.segment_path(1).exists() && !cfg.hint_path(1).exists());
    assert!(log.is_oldest(2).unwrap());
    drop(log);
    let opened = SegmentLog::open(cfg).unwrap();
    assert_eq!(opened.log.segment_numbers().unwrap(), vec![2, 3]);
    assert_eq!(ids(&opened.segments), vec![2]);
}

#[test]
fn open_and_create_remove_stale_temp_files() {
    let dir = fresh_temp_dir("seglog_tmp").unwrap();
    let cfg = small(&dir);
    let stale = dir.join("store.mmap.hint-000001.tmp");
    let unrelated = dir.join("other.mmap.hint-000001.tmp");
    std::fs::write(&stale, b"x").unwrap();
    std::fs::write(&unrelated, b"x").unwrap();
    drop(SegmentLog::create(cfg.clone()).unwrap());
    assert!(!stale.exists());
    assert!(unrelated.exists(), "another store's temp file is not ours");
    std::fs::write(&stale, b"x").unwrap();
    drop(SegmentLog::open(cfg).unwrap());
    assert!(!stale.exists());
}

#[test]
fn next_seq_after_open_is_past_the_active_segments_first_seq() {
    let dir = fresh_temp_dir("seglog_next_seq").unwrap();
    let cfg = small(&dir);
    let log = SegmentLog::create(cfg.clone()).unwrap();
    put(&log, 1, 10);
    log.append(EntryKind::Tombstone, &id(1), &[], LogSync::Now)
        .unwrap();
    log.seal().unwrap();
    // Segment 2 starts at seq 3. Remove segment 1, which held seqs 1-2:
    // no entry is left, but the next seq must not go back.
    log.remove_segment(1).unwrap();
    drop(log);
    let opened = SegmentLog::open(cfg).unwrap();
    assert_eq!(opened.log.next_seq().unwrap(), 3, "seqs 1-2 are not reused");
}

#[cfg(feature = "test-support")]
mod faults {
    use super::*;
    use crate::test_support::{arm_fault, Fault};

    #[test]
    fn a_failed_append_is_rolled_back_and_the_next_one_succeeds() {
        let dir = fresh_temp_dir("seglog_fault_prefix").unwrap();
        let cfg = small(&dir);
        let log = SegmentLog::create(cfg.clone()).unwrap();
        put(&log, 1, 20);
        let before = file_len(&cfg.segment_path(1));
        arm_fault(Fault::SegmentWritePrefix(7));
        assert!(matches!(
            log.append(EntryKind::Put, &id(2), &body(2, 20), LogSync::Now),
            Err(SegmentError::Io { .. })
        ));
        assert!(!log.is_poisoned(), "a clean failure leaves the log good");
        assert_eq!(file_len(&cfg.segment_path(1)), before, "rolled back");
        let three = put(&log, 3, 20);
        assert_eq!(three.seq, 2, "the failed write consumed no seq");
        drop(log);
        let opened = SegmentLog::open(cfg).unwrap();
        assert_eq!(opened.tail_bytes_dropped, 0);
        assert_eq!(ids(&opened.segments), vec![1, 3]);
    }

    #[test]
    fn a_failed_truncate_poisons() {
        let dir = fresh_temp_dir("seglog_fault_truncate").unwrap();
        let cfg = small(&dir);
        let log = SegmentLog::create(cfg.clone()).unwrap();
        let one = put(&log, 1, 20);
        arm_fault(Fault::SegmentTruncate);
        assert!(matches!(
            log.append(EntryKind::Put, &id(2), &body(2, 20), LogSync::Now),
            Err(SegmentError::Poisoned { .. })
        ));
        assert!(log.is_poisoned());
        assert!(matches!(
            log.append(EntryKind::Put, &id(3), b"x", LogSync::Now),
            Err(SegmentError::Poisoned { .. })
        ));
        assert!(matches!(log.sync(), Err(SegmentError::Poisoned { .. })));
        assert_eq!(log.read(&one, &id(1)).unwrap(), body(1, 20));
        drop(log);
        let opened = SegmentLog::open(cfg).unwrap();
        assert!(
            opened.tail_bytes_dropped > 0,
            "the half entry is a torn tail"
        );
        assert_eq!(ids(&opened.segments), vec![1]);
    }

    #[test]
    fn a_failed_sync_poisons_and_the_outcome_is_unknown() {
        let dir = fresh_temp_dir("seglog_fault_sync").unwrap();
        let cfg = small(&dir);
        let log = SegmentLog::create(cfg.clone()).unwrap();
        let one = put(&log, 1, 20);
        arm_fault(Fault::SegmentSync);
        match log.append(EntryKind::Put, &id(2), &body(2, 20), LogSync::Now) {
            Err(SegmentError::Poisoned { cause }) => {
                assert!(cause.contains("sync_data"), "{cause}")
            }
            other => panic!("expected Poisoned, got {other:?}"),
        }
        assert!(matches!(
            log.append(EntryKind::Put, &id(3), b"x", LogSync::Now),
            Err(SegmentError::Poisoned { .. })
        ));
        assert_eq!(log.read(&one, &id(1)).unwrap(), body(1, 20));
        drop(log);
        // Outcome unknown: here the bytes were intact, and they survive.
        let opened = SegmentLog::open(cfg).unwrap();
        assert_eq!(ids(&opened.segments), vec![1, 2]);
    }

    #[test]
    fn a_deferred_batch_crossing_a_seal_is_durable_after_sync() {
        let dir = fresh_temp_dir("seglog_fault_batch").unwrap();
        let cfg = small(&dir);
        let log = SegmentLog::create(cfg.clone()).unwrap();
        let written: Vec<Location> = (0..10)
            .map(|n| {
                log.append(EntryKind::Put, &id(n), &body(n, 10_000), LogSync::Deferred)
                    .unwrap()
            })
            .collect();
        assert!(written.first().unwrap().segment < written.last().unwrap().segment);
        log.sync().unwrap();
        drop(log);
        let opened = SegmentLog::open(cfg).unwrap();
        assert_eq!(ids(&opened.segments), (0..10).collect::<Vec<_>>());

        // The seal's own sync failing poisons the batch mid-way.
        let dir = fresh_temp_dir("seglog_fault_batch_sync").unwrap();
        let log = SegmentLog::create(small(&dir)).unwrap();
        arm_fault(Fault::SegmentSync);
        let results: Vec<_> = (0..10)
            .map(|n| log.append(EntryKind::Put, &id(n), &body(n, 10_000), LogSync::Deferred))
            .collect();
        assert!(results
            .iter()
            .any(|r| matches!(r, Err(SegmentError::Poisoned { .. }))));
        assert!(log.is_poisoned());
        assert!(matches!(log.sync(), Err(SegmentError::Poisoned { .. })));
    }

    #[test]
    fn a_failed_hint_install_is_counted_and_rebuilt_at_open() {
        let dir = fresh_temp_dir("seglog_fault_hint").unwrap();
        let cfg = small(&dir);
        let log = SegmentLog::create(cfg.clone()).unwrap();
        put(&log, 1, 20);
        arm_fault(Fault::HintInstall);
        log.seal().unwrap();
        assert_eq!(log.hint_failures().unwrap(), 1);
        assert!(!cfg.hint_path(1).exists());
        let tmp = hint::temp_path(&cfg.hint_path(1));
        assert!(tmp.exists(), "the temp file is left for open to delete");
        put(&log, 2, 20);
        drop(log);
        let opened = SegmentLog::open(cfg.clone()).unwrap();
        assert!(!tmp.exists());
        assert!(cfg.hint_path(1).exists(), "rebuilt after the scan");
        assert_eq!(
            opened.hints_rejected, 0,
            "a missing hint is not a rejected one"
        );
        assert_eq!(ids(&opened.segments), vec![1, 2]);
    }

    #[test]
    fn an_unsynced_unlink_keeps_a_newer_tombstone_from_being_dropped() {
        let dir = fresh_temp_dir("seglog_fault_unlink").unwrap();
        let cfg = small(&dir);
        let log = SegmentLog::create(cfg.clone()).unwrap();
        put(&log, 1, 20);
        log.seal().unwrap();
        let tombstone = log
            .append(EntryKind::Tombstone, &id(1), &[], LogSync::Now)
            .unwrap();
        log.seal().unwrap();
        arm_fault(Fault::SkipDirSync);
        assert!(matches!(
            log.remove_segment(1),
            Err(SegmentError::Io { .. })
        ));
        assert!(!cfg.segment_path(1).exists(), "unlinked, not yet durable");
        assert!(
            !log.is_oldest(tombstone.segment).unwrap(),
            "segment 1 may survive a crash, so the tombstone must be kept"
        );
        log.sync().unwrap();
        assert!(log.is_oldest(tombstone.segment).unwrap());
        assert_eq!(log.segment_numbers().unwrap(), vec![2, 3]);
    }
}
