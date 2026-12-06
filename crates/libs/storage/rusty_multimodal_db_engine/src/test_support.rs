//! Test-only helpers, copied from `rusty_multimodal_db`'s `test_support`
//! when the engine was extracted (ADR-0124), so the engine's own tests do
//! not depend on that crate.

#[cfg(feature = "test-support")]
use std::cell::RefCell;

/// One-shot, thread-local durability fault used only by deterministic tests.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    JournalWritePrefix(usize),
    JournalSync,
    InsertWritePrefix(usize),
    /// A partial insert-log write whose rollback then fails too.
    InsertWritePrefixUnrecoverable(usize),
    /// Fail the insert log's rollback truncate (armed by the variant above).
    InsertRollback,
    InsertSync,
    CheckpointAfterRename,
    BatchApply(usize),
    InsertAfterLog,
    ReplaceAfterLog,
    GroupSync,
    SlotFlush,
    /// Write only the first `n` bytes of the next segment-log entry, then
    /// fail the write (paged-records design §13, PAGED-T2).
    SegmentWritePrefix(usize),
    /// Fail the segment log's next append half-way through its write, then
    /// fail the rollback truncate that follows, which poisons the log. One
    /// variant arms both because only one fault is armed at a time.
    SegmentTruncate,
    /// Fail the segment log's next `sync_data` of a segment.
    SegmentSync,
    /// Fail the next hint install after its temp file is written, before
    /// the rename.
    HintInstall,
    /// Skip the directory sync after the segment log unlinks a segment:
    /// the unlink is done but not durable, and the call reports it.
    SkipDirSync,
    /// Make the next checked segment read see a CRC mismatch (paged-records
    /// design §13, PAGED-T2's read cases).
    ReadCrc,
    /// Fail reverse-migration verification after the destination is reopened.
    MigrationVerify,
}

#[cfg(feature = "test-support")]
thread_local! { static FAULT: RefCell<Option<Fault>> = const { RefCell::new(None) }; }

#[cfg(feature = "test-support")]
pub fn arm_fault(fault: Fault) {
    FAULT.with(|slot| *slot.borrow_mut() = Some(fault));
}

#[cfg(feature = "test-support")]
pub fn take_fault(expected: impl FnOnce(Fault) -> bool) -> Option<Fault> {
    FAULT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_some_and(expected) {
            slot.take()
        } else {
            None
        }
    })
}
/// See module docs.
///
/// Uniqueness (PID + atomic counter, not just `label`) matters because
/// Rust's test harness runs tests concurrently by default — two tests
/// both naming themselves the same label must not collide on the same
/// on-disk files.
///
/// # Errors
///
/// Returns the underlying [`std::io::Error`] if the directory can't be
/// created (e.g. no space, no permission on the OS temp dir).
pub fn fresh_temp_dir(label: &str) -> std::io::Result<std::path::PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "rusty_multimodal_db_engine_{label}_{}_{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Format bytes as a ready-to-paste Rust byte-array literal body
/// (`0x01, 0x02, …`), so a golden-vector test that fails prints the
/// bytes in the exact form the pinned constant is written in.
#[cfg(test)]
pub(crate) fn hex_literal(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("0x{b:02x}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The golden-vector check every `BINENC-FR-004` test makes: `value`
/// encodes to exactly `golden`, and `golden` decodes to a value that
/// encodes to `golden` again (the decode half stated without needing
/// `PartialEq` — `Request` has none). `label` names the vector in the
/// failure message, which also prints the actual bytes as a literal.
#[cfg(test)]
#[track_caller]
pub(crate) fn assert_golden<T>(label: &str, value: &T, golden: &[u8])
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let encoded = crate::codec::encode(value).unwrap();
    assert_eq!(
        encoded,
        golden,
        "{label}: encoding drifted from the pinned bytes; actual: [{}]",
        hex_literal(&encoded)
    );
    let decoded: T = crate::codec::decode(golden).unwrap();
    assert_eq!(
        crate::codec::encode(&decoded).unwrap(),
        golden,
        "{label}: the pinned bytes did not decode to a value that re-encodes to them"
    );
}

/// [`assert_golden`] plus `decode(golden) == value` for types that can
/// say so directly.
#[cfg(test)]
#[track_caller]
pub(crate) fn assert_golden_eq<T>(label: &str, value: &T, golden: &[u8])
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_golden(label, value, golden);
    let decoded: T = crate::codec::decode(golden).unwrap();
    assert_eq!(
        &decoded, value,
        "{label}: the pinned bytes decode to a different value"
    );
}

/// A companion blob with `rusty_multimodal_db`'s Dog `RecordBlob` magic
/// (`DOGBLOB\0`, version 2), built with the shared header encoder. The
/// engine's blobs must refuse it by magic, which is all the tests that
/// once wrote a real Dog blob here were checking; the Dog type itself
/// stayed in that crate.
#[cfg(test)]
pub(crate) fn foreign_dog_blob() -> crate::durability::record_blob::EncodedRecordBlob {
    crate::durability::record_blob::EncodedRecordBlob {
        image: crate::durability::record_blob::encode_image(b"DOGBLOB\0", 2, 0, b"dog body"),
    }
}
