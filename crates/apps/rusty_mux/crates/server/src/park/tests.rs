use super::*;
use rusty_uuid::Uuid;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rusty-mux-park-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn block() -> BlockId {
    BlockId::from_uuid(Uuid::new_v4())
}

#[test]
fn a_sealed_screen_opens_to_the_same_bytes_and_holds_no_plaintext() {
    let dir = scratch("round");
    let keys = Keys::open(&dir).unwrap();
    let b = block();
    let text = b"SECRET terminal text SECRET".repeat(20);
    let sealed = keys.seal(b, &text).unwrap();
    assert!(!sealed.windows(6).any(|w| w == b"SECRET"));
    assert_eq!(keys.open_sealed(b, &sealed), Ok(text));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_flipped_bit_or_another_blocks_id_does_not_open() {
    let dir = scratch("tamper");
    let keys = Keys::open(&dir).unwrap();
    let b = block();
    let mut sealed = keys.seal(b, b"screen").unwrap();
    assert_eq!(keys.open_sealed(block(), &sealed), Err(Unsealed::Damaged));
    let last = sealed.len() - 1;
    sealed[last] ^= 1;
    assert_eq!(keys.open_sealed(b, &sealed), Err(Unsealed::Damaged));
    assert_eq!(keys.open_sealed(b, &sealed[..10]), Err(Unsealed::Damaged));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_unsealed_screen_is_plain_and_a_lost_key_is_named() {
    let dir = scratch("lost");
    let keys = Keys::open(&dir).unwrap();
    let b = block();
    assert_eq!(keys.open_sealed(b, b"RTCP plain"), Err(Unsealed::Plain));
    let sealed = keys.seal(b, b"screen").unwrap();
    let other = scratch("lost-other");
    let mut elsewhere = Keys::open(&other).unwrap();
    elsewhere.held[0].0 = 9;
    assert_eq!(elsewhere.open_sealed(b, &sealed), Err(Unsealed::NoKey(1)));
    fs::remove_dir_all(dir).unwrap();
    fs::remove_dir_all(other).unwrap();
}

#[test]
fn the_key_is_made_once_and_survives_a_reopen() {
    let dir = scratch("reopen");
    let b = block();
    let sealed = Keys::open(&dir).unwrap().seal(b, b"screen").unwrap();
    assert_eq!(
        Keys::open(&dir).unwrap().open_sealed(b, &sealed),
        Ok(b"screen".to_vec())
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_damaged_key_file_is_an_error_not_a_new_key() {
    let dir = scratch("damaged");
    Keys::open(&dir).unwrap();
    let path = dir.join("parking.key");
    fs::write(&path, b"garbage").unwrap();
    assert!(Keys::open(&dir).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"garbage");
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn the_key_and_its_directory_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("mode");
    Keys::open(&dir).unwrap();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("parking.key")), 0o600);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_crash_while_staging_the_key_leaves_no_partial_key_to_block_a_reopen() {
    let dir = scratch("stage");
    fs::create_dir_all(&dir).unwrap();
    // What an interrupted earlier run leaves: a short temp, never the key.
    let stale = dir.join(format!("parking.{}.tmp", std::process::id()));
    fs::write(&stale, &KEY_FILE[..3]).unwrap();
    let keys = Keys::open(&dir).unwrap();
    assert!(!stale.exists());
    let b = block();
    let sealed = keys.seal(b, b"screen").unwrap();
    assert_eq!(
        Keys::open(&dir).unwrap().open_sealed(b, &sealed),
        Ok(b"screen".to_vec())
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn publishing_a_key_never_replaces_one_already_there() {
    let dir = scratch("keep");
    let keys = Keys::open(&dir).unwrap();
    let path = dir.join("parking.key");
    let before = fs::read(&path).unwrap();
    let other = fresh_file().unwrap();
    let err = create(&path, &other).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&path).unwrap(), before);
    let b = block();
    let sealed = keys.seal(b, b"screen").unwrap();
    assert_eq!(
        Keys::open(&dir).unwrap().open_sealed(b, &sealed),
        Ok(b"screen".to_vec())
    );
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn the_published_key_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("mode");
    Keys::open(&dir).unwrap();
    let mode = fs::metadata(dir.join("parking.key"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_directory_sync_fails_the_open_instead_of_going_on() {
    let dir = scratch("dirsync");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("parking.key");
    let bytes = fresh_file().unwrap();
    let err = create_with(&path, &bytes, |_| Err(io::Error::other("no sync"))).unwrap_err();
    assert_eq!(err.to_string(), "no sync");
    // Fail closed: the key is whole and immutable, so the next open reads it.
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(Keys::open(&dir).is_ok());
    #[cfg(unix)]
    assert!(sync_dir(&dir.join("missing")).is_err());
    fs::remove_dir_all(dir).unwrap();
}
