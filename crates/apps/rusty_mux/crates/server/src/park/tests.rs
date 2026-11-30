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
