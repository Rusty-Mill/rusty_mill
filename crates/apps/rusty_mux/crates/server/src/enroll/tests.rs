use std::rc::Rc;
use std::sync::atomic::Ordering;

use rusty_tokio::runtime::{Builder, LocalOptions};

use super::*;

const SOURCE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(100, 64, 0, 7));
const CAROL: &str = "ts:carol@example.com";

fn token(n: u8) -> [u8; 32] {
    [n; 32]
}

/// A scratch directory with a pairing file holding pending tokens 1..=`n`
/// for carol, all live for an hour from now.
fn scratch(n: u8) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rusty-mux-enroll-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).expect("scratch");
    let file = dir.join("pairing");
    let mut state = State::default();
    let now = super::now();
    for i in 1..=n {
        state
            .add(&format!("tok{i}"), &token(i), CAROL, now, 3600)
            .expect("add");
    }
    pairing::save(&file, &state.text()).expect("save");
    file
}

fn run<F: std::future::Future>(f: F) -> F::Output {
    Builder::new_current_thread()
        .build_local(&LocalOptions::default())
        .expect("runtime")
        .block_on(f)
}

async fn open(file: &Path) -> Pairing {
    Pairing::open(file.to_owned()).await.expect("open").0
}

fn on_disk(file: &Path) -> State {
    State::parse(&std::fs::read_to_string(file).expect("read")).expect("parse")
}

#[test]
fn a_token_redeems_once_and_the_peer_is_kept() {
    let file = scratch(1);
    run(async {
        let p = open(&file).await;
        assert_eq!(p.redeem(SOURCE, token(1), CAROL.into()).await, Ok(()));
        assert_eq!(p.paired(), vec![CAROL.to_owned()]);
        assert_eq!(
            p.redeem(SOURCE, token(1), CAROL.into()).await,
            Err(Denied::Token(Refused::Unknown))
        );
    });
    let state = on_disk(&file);
    assert_eq!(state.pending().count(), 0);
    assert_eq!(state.paired().count(), 1);
    // A restart still knows the peer.
    run(async { assert_eq!(open(&file).await.paired(), vec![CAROL.to_owned()]) });
}

#[test]
fn a_wrong_peer_does_not_spend_the_token() {
    let file = scratch(1);
    run(async {
        let p = open(&file).await;
        assert_eq!(
            p.redeem(SOURCE, token(1), "ts:mallory@example.com".into())
                .await,
            Err(Denied::Token(Refused::WrongPeer))
        );
        assert_eq!(p.redeem(SOURCE, token(1), CAROL.into()).await, Ok(()));
    });
}

#[test]
fn an_expired_token_is_purged_and_refused() {
    let file = scratch(0);
    let mut state = State::default();
    state.add("old", &token(9), CAROL, 1, 10).expect("add");
    pairing::save(&file, &state.text()).expect("save");
    run(async {
        let p = open(&file).await;
        assert_eq!(
            p.redeem(SOURCE, token(9), CAROL.into()).await,
            Err(Denied::Token(Refused::Unknown))
        );
    });
}

#[test]
fn concurrent_redemptions_of_one_token_admit_exactly_one() {
    let file = scratch(1);
    let wins = run(async {
        let p = Rc::new(open(&file).await);
        let tasks: Vec<_> = (0..4)
            .map(|_| {
                let p = p.clone();
                rusty_tokio::task::spawn_local(async move {
                    p.redeem(SOURCE, token(1), CAROL.into()).await
                })
            })
            .collect();
        let mut wins = 0;
        for task in tasks {
            wins += usize::from(task.await.expect("task").is_ok());
        }
        wins
    });
    assert_eq!(wins, 1);
    assert_eq!(on_disk(&file).paired().count(), 1);
}

#[test]
fn a_source_is_held_after_three_bad_tokens_and_forgiven_by_a_good_one() {
    let file = scratch(1);
    run(async {
        let p = open(&file).await;
        for _ in 0..2 {
            assert!(p.redeem(SOURCE, token(7), CAROL.into()).await.is_err());
        }
        // A good token clears the count.
        assert_eq!(p.redeem(SOURCE, token(1), CAROL.into()).await, Ok(()));
        for _ in 0..3 {
            assert_eq!(
                p.redeem(SOURCE, token(7), CAROL.into()).await,
                Err(Denied::Token(Refused::Unknown))
            );
        }
        assert_eq!(
            p.redeem(SOURCE, token(7), CAROL.into()).await,
            Err(Denied::Held)
        );
        let other = IpAddr::V4(std::net::Ipv4Addr::new(100, 64, 0, 8));
        assert_eq!(
            p.redeem(other, token(7), CAROL.into()).await,
            Err(Denied::Token(Refused::Unknown))
        );
    });
}

#[test]
fn holds_expire_and_the_table_is_bounded() {
    let mut holds = Holds::default();
    let t0 = Instant::now();
    for _ in 0..BAD_TOKENS {
        holds.bad(SOURCE, t0);
    }
    assert!(holds.held(SOURCE, t0));
    assert!(!holds.held(SOURCE, t0 + HOLD));
    let mut full = Holds::default();
    for i in 0..MAX_SOURCES as u32 {
        full.bad(IpAddr::V4(std::net::Ipv4Addr::from(i + 1)), t0);
    }
    assert!(full.held(SOURCE, t0), "fails closed when full");
}

#[test]
fn a_failed_write_admits_nobody_and_leaves_the_state_unconfirmed() {
    let file = scratch(2);
    run(async {
        let p = open(&file).await;
        p.inject.store(1, Ordering::SeqCst);
        assert_eq!(
            p.redeem(SOURCE, token(1), CAROL.into()).await,
            Err(Denied::Unconfirmed)
        );
        assert!(p.paired().is_empty());
        // The next try syncs, adopts the file and redeems.
        assert_eq!(p.redeem(SOURCE, token(1), CAROL.into()).await, Ok(()));
        assert_eq!(p.paired(), vec![CAROL.to_owned()]);
    });
}

#[test]
fn a_file_replaced_but_not_synced_is_adopted_not_redeemed_twice() {
    let file = scratch(1);
    run(async {
        let p = open(&file).await;
        p.inject.store(2, Ordering::SeqCst);
        assert_eq!(
            p.redeem(SOURCE, token(1), CAROL.into()).await,
            Err(Denied::Unconfirmed)
        );
        assert!(p.paired().is_empty(), "the peer is not admitted");
        // Once synced, the file is the truth: the token is spent.
        assert_eq!(
            p.redeem(SOURCE, token(1), CAROL.into()).await,
            Err(Denied::Token(Refused::Unknown))
        );
        assert_eq!(p.paired(), vec![CAROL.to_owned()], "adopted from the file");
    });
}

#[test]
fn a_lock_held_by_ctl_refuses_without_spending_the_token() {
    let file = scratch(1);
    run(async {
        let p = open(&file).await;
        let lock = Lock::take(&file).expect("lock");
        assert_eq!(
            p.redeem(SOURCE, token(1), CAROL.into()).await,
            Err(Denied::Busy)
        );
        drop(lock);
        assert_eq!(p.redeem(SOURCE, token(1), CAROL.into()).await, Ok(()));
    });
}

#[test]
fn reload_adopts_a_revocation() {
    let file = scratch(1);
    run(async {
        let p = open(&file).await;
        assert_eq!(p.redeem(SOURCE, token(1), CAROL.into()).await, Ok(()));
        let mut state = on_disk(&file);
        state.revoke_paired(CAROL).expect("revoke");
        pairing::save(&file, &state.text()).expect("save");
        p.reload().await.expect("reload");
        assert!(p.paired().is_empty());
    });
}

#[test]
fn a_missing_file_is_empty_and_a_bad_one_is_an_error() {
    let file = scratch(0);
    std::fs::remove_file(&file).expect("remove");
    run(async {
        let p = open(&file).await;
        assert!(p.paired().is_empty());
        assert_eq!(
            p.redeem(SOURCE, token(1), CAROL.into()).await,
            Err(Denied::Token(Refused::Unknown))
        );
    });
    let bad = scratch(0);
    std::fs::write(&bad, "garbage\n").expect("write");
    run(async { assert!(Pairing::open(bad.clone()).await.is_err()) });
}

#[test]
fn a_redemption_keeps_what_ctl_wrote_since_the_last_step() {
    let file = scratch(1);
    run(async {
        let p = open(&file).await;
        // `ctl pair` makes a second token after the server read the file.
        let mut state = on_disk(&file);
        state
            .add("late", &token(5), CAROL, super::now(), 3600)
            .expect("add");
        pairing::save(&file, &state.text()).expect("save");
        assert_eq!(p.redeem(SOURCE, token(1), CAROL.into()).await, Ok(()));
    });
    let state = on_disk(&file);
    assert_eq!(
        state.pending().map(|(n, _)| n).collect::<Vec<_>>(),
        ["late"]
    );
    assert_eq!(state.paired().count(), 1);
}
