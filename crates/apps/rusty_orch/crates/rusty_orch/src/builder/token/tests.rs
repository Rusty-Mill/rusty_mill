use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;

use orch_jail::spec::JailSpec;
use orch_token::AUDIENCE;
use rusty_json::Value;

use orch_jail::spec::Resolved;

use super::*;
use crate::builder::live::{jail_file, JailInputs};

/// orch-token's throwaway test key; signs nothing real.
const PEM: &[u8] = include_bytes!("../../../../orch-token/testdata/test-only-p256.pem");
const BUILDER: &str = "schema = 1\nlens = \"builder-rust\"\nrole = \"builder\"\n";
const SEAT: Seat<'static> = Seat {
    project: "bbp_factory",
    task: "t-1382",
    claim: "42",
    n: 3,
};

fn signer() -> Signer {
    let key = SigningKey::from_pem(PEM, "orch-1").expect("test key");
    let policy = policy("builder-rust.toml", BUILDER.as_bytes()).expect("policy");
    Signer::new(key, policy, "baileyai")
}

/// The real path, as the launcher's resolver sees it.
fn canonical(p: &Path) -> Result<Resolved, String> {
    let real = std::fs::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(Resolved {
        handle: real.clone(),
        real,
    })
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("orch-token-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

/// The payload, read without checking the signature (orch-token's own tests
/// check that); enough to see what the claims say.
fn payload(token: &str) -> Value {
    let body = token.split('.').nth(1).expect("three parts");
    let bytes = rusty_base64::decode_url_safe(body).expect("base64url");
    Value::parse(std::str::from_utf8(&bytes).expect("utf-8")).expect("json")
}

fn text<'a>(claims: &'a Value, key: &str) -> &'a str {
    claims.get(key).and_then(Value::as_str).unwrap_or_default()
}

#[test]
fn the_token_names_the_seat_lens_and_policy() {
    let minted =
        mint_for(&signer(), SEAT, [7; 16], 1_000, Duration::from_secs(2_700)).expect("mints");
    let claims = payload(&minted.token);
    assert_eq!(text(&claims, "iss"), "lel-orch@baileyai");
    assert_eq!(text(&claims, "aud"), AUDIENCE);
    assert_eq!(text(&claims, "sub"), "bbp_factory/42/builder-rust/3");
    assert_eq!(text(&claims, "lel.task"), "t-1382");
    assert_eq!(text(&claims, "lel.role"), "builder");
    assert_eq!(text(&claims, "lel.lens"), "builder-rust");
    assert_eq!(
        text(&claims, "lel.policy"),
        policy_digest(BUILDER.as_bytes()).as_str()
    );
    assert_eq!(
        claims.get("exp").and_then(Value::as_u64),
        Some(1_000 + 2_700 + 300)
    );
    assert_eq!(minted.sub, "bbp_factory/42/builder-rust/3");
    assert_eq!(minted.jti, "07".repeat(16));
    assert_eq!(minted.exp, 1_000 + 2_700 + 300);
}

#[test]
fn a_policy_whose_lens_is_not_its_file_name_is_refused() {
    let err = policy("builder.toml", BUILDER.as_bytes()).expect_err("refused");
    assert!(err.contains("must match the file name"), "{err}");
}

#[test]
fn a_critic_policy_is_refused_for_a_builder() {
    let critic = "schema = 1\nlens = \"critic-rust\"\nrole = \"critic\"\n";
    let err = policy("critic-rust.toml", critic.as_bytes()).expect_err("refused");
    assert!(err.contains("role = \"builder\""), "{err}");
}

#[test]
fn a_policy_without_a_lens_or_not_utf8_is_refused() {
    assert!(policy("x.toml", b"schema = 1\nrole = \"builder\"\n").is_err());
    assert!(policy("x.toml", &[0xff, 0xfe]).is_err());
}

/// A minted token as `write` takes it; only the token, `jti` and `exp` are
/// read.
fn minted(token: &str) -> Minted {
    Minted {
        token: token.to_owned(),
        jti: "ab".repeat(16),
        sub: "bbp_factory/42/builder-rust/3".to_owned(),
        exp: 4_000,
    }
}

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).expect("meta").permissions().mode() & 0o777
}

#[test]
fn acquire_makes_a_0600_file_in_a_0700_dir_and_drop_removes_both() {
    let state = scratch("acquire");
    let file = path(&state, "42", 3);
    assert_eq!(file, state.join("tokens/42/3/token"));
    let dir = file.parent().expect("dir").to_owned();
    {
        let mut held = acquire(&file).expect("acquires");
        held.write(&minted("secret")).expect("writes");
        assert_eq!(std::fs::read_to_string(&file).expect("reads"), "secret");
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&dir), 0o700);
    }
    assert!(
        !file.exists() && !dir.exists(),
        "drop removes what acquire made"
    );
    assert!(
        state.join("tokens/42").exists(),
        "the claim dir is shared, kept"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn an_existing_session_dir_is_refused_and_left_untouched() {
    let state = scratch("occupied");
    let file = path(&state, "42", 3);
    let dir = file.parent().expect("dir").to_owned();
    std::fs::create_dir_all(&dir).expect("earlier run's dir");
    std::fs::write(&file, "theirs").expect("earlier run's token");
    let err = acquire(&file).expect_err("refused");
    assert!(err.contains("earlier run"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&file).expect("still there"),
        "theirs"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_failed_create_leaves_nothing_and_touches_nothing_else() {
    let state = scratch("create-fails");
    std::fs::create_dir_all(state.join("tokens")).expect("tokens");
    // The claim "dir" is a file, so neither directory can be made.
    std::fs::write(state.join("tokens/42"), "not a dir").expect("blocker");
    let err = acquire(&path(&state, "42", 3)).expect_err("refused");
    assert!(err.contains("tokens/42"), "{err}");
    assert_eq!(
        std::fs::read_to_string(state.join("tokens/42")).expect("kept"),
        "not a dir"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_failed_file_create_after_the_session_mkdir_removes_only_that_dir() {
    let state = scratch("file-create-fails");
    let file = path(&state, "42", 3);
    let dir = file.parent().expect("dir").to_owned();
    let sibling = state.join("tokens/42/2");
    std::fs::create_dir_all(&sibling).expect("another session's dir");
    std::fs::write(sibling.join("token"), "theirs").expect("another session's token");
    let err = acquire_with(&file, |p| {
        assert!(
            p.parent().expect("dir").is_dir(),
            "the session dir exists by now"
        );
        Err(std::io::Error::other("disk said no"))
    })
    .expect_err("refused");
    assert!(err.contains("disk said no"), "{err}");
    assert!(!dir.exists(), "the session dir this attempt made is gone");
    assert_eq!(
        std::fs::read_to_string(sibling.join("token")).expect("kept"),
        "theirs"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_failed_write_is_reported_and_the_guard_removes_its_file_and_dir() {
    let state = scratch("write-fails");
    let file = path(&state, "42", 3);
    let dir = file.parent().expect("dir").to_owned();
    let sibling = state.join("tokens/42/2");
    std::fs::create_dir_all(&sibling).expect("another session's dir");
    let mut held = acquire(&file).expect("acquires");
    // A read-only handle on the same inode: the write fails, deterministically.
    held.handle = std::fs::File::open(&file).expect("read-only handle");
    let err = held.write(&minted("secret")).expect_err("write fails");
    assert!(err.contains("token"), "{err}");
    drop(held);
    assert!(
        !file.exists() && !dir.exists(),
        "the guard removed its own file and dir"
    );
    assert!(sibling.is_dir(), "another session's dir survives");
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn the_write_goes_to_the_created_file_not_a_swapped_path() {
    let state = scratch("swap");
    let file = path(&state, "42", 3);
    let mut held = acquire(&file).expect("acquires");
    let moved = state.join("moved-token");
    std::fs::rename(&file, &moved).expect("move the created file");
    std::fs::write(&file, "planted").expect("plant a file at the path");
    held.write(&minted("secret")).expect("writes");
    assert_eq!(std::fs::read_to_string(&moved).expect("ours"), "secret");
    assert_eq!(std::fs::read_to_string(&file).expect("planted"), "planted");
    drop(held);
    assert_eq!(
        std::fs::read_to_string(&file).expect("not ours, so not removed"),
        "planted"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_guard_dropped_before_or_after_a_write_cleans_up() {
    let state = scratch("abort");
    let file = path(&state, "42", 3);
    let dir = file.parent().expect("dir").to_owned();
    drop(acquire(&file).expect("acquires"));
    assert!(!dir.exists(), "an aborted launch leaves nothing");
    let mut held = acquire(&file).expect("the session dir is free again");
    held.write(&minted("t")).expect("writes");
    drop(held);
    assert!(!dir.exists(), "a finished launch leaves nothing");
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn the_jail_file_with_the_slot_resolves_and_keeps_the_token_out_of_every_root() {
    let state = scratch("jail");
    let worktree = state.join("wt/42/3");
    let run = state.join("builders/42/3");
    std::fs::create_dir_all(&worktree).expect("wt");
    std::fs::create_dir_all(run.join("claude")).expect("run");
    std::fs::create_dir_all(run.join("tmp")).expect("tmp");
    let file = path(&state, "42", 3);
    let _held = acquire(&file).expect("acquires");
    let jail = jail_file(&JailInputs {
        cgroup: Path::new("/sys/fs/cgroup/lel-store-ab/builder-42-3-10"),
        status: &run.join("status"),
        worktree: &worktree,
        config: &run.join("claude"),
        tmp: &run.join("tmp"),
        extra: &[],
        cache: None,
        cpu_secs: 60,
        env: BTreeMap::new(),
        token: slot(&file),
        gateway: "127.0.0.1:18412".parse().expect("addr"),
        model: "opus".to_owned(),
    });
    let token = jail.token.clone().expect("slot filled");
    assert_eq!(token.var, VAR);
    assert_eq!(token.file, file.display().to_string());
    let spec = JailSpec::validate(jail).expect("lel-jail accepts it");
    spec.resolve(canonical)
        .expect("token file resolves outside every root");
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_read_root_over_the_state_dir_refuses_the_jail() {
    let state = scratch("reach");
    let worktree = state.join("wt/42/3");
    std::fs::create_dir_all(&worktree).expect("wt");
    let file = path(&state, "42", 3);
    let _held = acquire(&file).expect("acquires");
    let extra = [state.clone()];
    let jail = jail_file(&JailInputs {
        cgroup: Path::new("/sys/fs/cgroup/lel-store-ab/builder-42-3-10"),
        status: &state.join("status"),
        worktree: &worktree,
        config: &state.join("builders/42/3/claude"),
        tmp: &state.join("builders/42/3/tmp"),
        extra: &extra,
        cache: None,
        cpu_secs: 60,
        env: BTreeMap::new(),
        token: slot(&file),
        gateway: "127.0.0.1:18412".parse().expect("addr"),
        model: "opus".to_owned(),
    });
    assert!(
        JailSpec::validate(jail).is_err(),
        "a --read over the token is refused"
    );
    let _ = std::fs::remove_dir_all(&state);
}

fn revoked(state: &Path) -> String {
    std::fs::read_to_string(state.join("tokens").join(REVOKED)).expect("revoked list")
}

#[test]
fn acquire_creates_an_empty_0600_revoked_list() {
    let state = scratch("list");
    let _held = acquire(&path(&state, "42", 3)).expect("acquires");
    assert_eq!(revoked(&state), "");
    assert_eq!(mode(&state.join("tokens").join(REVOKED)), 0o600);
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn dropping_a_written_guard_revokes_its_token_in_one_line() {
    let state = scratch("revoke");
    let mut held = acquire(&path(&state, "42", 3)).expect("acquires");
    held.write(&minted("secret")).expect("writes");
    drop(held);
    let line = format!("{{\"jti\":\"{}\",\"exp\":4000}}\n", "ab".repeat(16));
    assert_eq!(revoked(&state), line);
    let parsed = Value::parse(line.trim_end()).expect("one JSON object");
    assert_eq!(text(&parsed, "jti"), "ab".repeat(16));
    assert!(
        !revoked(&state).contains("secret"),
        "never the token itself"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_guard_dropped_before_its_write_revokes_nothing() {
    let state = scratch("unwritten");
    drop(acquire(&path(&state, "42", 3)).expect("acquires"));
    assert_eq!(revoked(&state), "", "no token was handed out");
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_failed_write_is_still_revoked() {
    let state = scratch("write-fails-revoked");
    let file = path(&state, "42", 3);
    let mut held = acquire(&file).expect("acquires");
    held.handle = std::fs::File::open(&file).expect("read-only handle");
    held.write(&minted("secret")).expect_err("write fails");
    drop(held);
    assert!(
        revoked(&state).contains(&"ab".repeat(16)),
        "part of it may be out"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn every_session_s_revocation_is_appended() {
    let state = scratch("append");
    for n in [3, 4] {
        let mut held = acquire(&path(&state, "42", n)).expect("acquires");
        held.write(&minted("t")).expect("writes");
    }
    assert_eq!(revoked(&state).lines().count(), 2);
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_revoked_list_that_cannot_be_written_still_removes_the_token() {
    let state = scratch("revoke-fails");
    let file = path(&state, "42", 3);
    let dir = file.parent().expect("dir").to_owned();
    let mut held = acquire(&file).expect("acquires");
    held.write(&minted("secret")).expect("writes");
    let list = state.join("tokens").join(REVOKED);
    std::fs::remove_file(&list).expect("remove the list");
    std::fs::create_dir(&list).expect("a directory where the list was");
    assert!(held.release().is_err(), "the failed revocation is reported");
    assert!(
        !file.exists() && !dir.exists(),
        "the token is gone regardless"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn jti_is_random() {
    assert_ne!(jti().expect("jti"), jti().expect("jti"));
}

#[test]
fn finish_reports_a_failed_revocation_and_a_good_one_once() {
    let state = scratch("finish");
    let file = path(&state, "42", 4);
    let mut held = acquire(&file).expect("acquires");
    held.write(&minted("secret")).expect("writes");
    held.finish().expect("revoked and removed");
    let list = std::fs::read_to_string(state.join("tokens").join(REVOKED)).expect("list");
    assert_eq!(list.lines().count(), 1, "revoked once, not again on drop");
    assert!(!file.exists());

    let file = path(&state, "42", 5);
    let mut held = acquire(&file).expect("acquires");
    held.write(&minted("secret")).expect("writes");
    let list = state.join("tokens").join(REVOKED);
    std::fs::remove_file(&list).expect("remove the list");
    std::fs::create_dir(&list).expect("a directory where the list was");
    let err = held
        .finish()
        .expect_err("the failed revocation is reported");
    assert!(err.contains("not revoked"), "{err}");
    assert!(!file.exists(), "the token file is gone regardless");
    let _ = std::fs::remove_dir_all(&state);
}
