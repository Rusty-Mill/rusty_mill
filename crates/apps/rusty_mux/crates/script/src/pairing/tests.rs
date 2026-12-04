use super::*;

const A: [u8; LEN] = [1; LEN];
const B: [u8; LEN] = [2; LEN];
const ME: &str = "ts:me@example.com";
const NODE: &str = "ts-node:phone.tail.ts.net";

fn with(now: u64) -> State {
    let mut s = State::default();
    s.add("phone", &A, ME, now, 300).unwrap();
    s
}

#[test]
fn a_token_redeems_once_for_the_peer_it_names() {
    let mut s = with(100);
    assert_eq!(s.redeem(&A, ME, 150).as_deref(), Ok("phone"));
    assert_eq!(s.redeem(&A, ME, 151), Err(Refused::Unknown), "single use");
    let (who, paired) = s.paired().next().unwrap();
    assert_eq!(
        (who, paired.name.as_str(), paired.since),
        (ME, "phone", 150)
    );
    assert_eq!(s.pending().count(), 0);
}

#[test]
fn a_wrong_or_unknown_token_is_refused_and_changes_nothing() {
    let mut s = with(100);
    let before = s.clone();
    assert_eq!(s.redeem(&B, ME, 150), Err(Refused::Unknown));
    assert_eq!(s.redeem(b"", ME, 150), Err(Refused::Unknown));
    assert_eq!(s, before);
}

#[test]
fn a_token_expires_at_its_deadline() {
    let mut s = with(100);
    assert_eq!(s.redeem(&A, ME, 400), Err(Refused::Expired));
    assert_eq!(s.redeem(&A, ME, 399).as_deref(), Ok("phone"));
}

#[test]
fn another_peer_is_refused_without_spending_the_token() {
    let mut s = with(100);
    assert_eq!(s.redeem(&A, NODE, 150), Err(Refused::WrongPeer));
    assert_eq!(s.pending().count(), 1);
    assert_eq!(s.paired().count(), 0);
    assert_eq!(s.redeem(&A, ME, 151).as_deref(), Ok("phone"));
}

#[test]
fn the_file_round_trips_and_keeps_only_hashes() {
    let mut s = with(100);
    s.add("node", &B, NODE, 100, 60).unwrap();
    s.redeem(&B, NODE, 110).unwrap();
    let text = s.text();
    assert!(!text.contains(&rusty_hex::encode(&A)));
    assert!(text.contains("paired ts-node:phone.tail.ts.net node 110"));
    assert_eq!(State::parse(&text).unwrap(), s);
}

#[test]
fn a_bad_file_is_refused_whole() {
    let good = with(100).text();
    let digest = rusty_hex::encode(&hash(&A));
    for bad in [
        "pending phone".to_string(),
        format!("pending phone zz {ME} 5"),
        format!("pending phone {digest} nobody 5"),
        format!("pending phone {digest} {ME} soon"),
        format!("pending bad/name {digest} {ME} 5"),
        format!("{good}{good}"),
        "paired ts:a x 1\npaired ts:a y 2".to_string(),
        "paired ts:a x".to_string(),
        "other ts:a x 1".to_string(),
    ] {
        assert!(State::parse(&bad).is_err(), "{bad:?}");
    }
    assert_eq!(State::parse("\n\n").unwrap(), State::default());
}

#[test]
fn add_checks_name_principal_lifetime_and_repeats() {
    let mut s = with(100);
    assert!(s.add("phone", &B, NODE, 100, 60).is_err(), "name pending");
    assert!(s.add("", &B, NODE, 100, 60).is_err());
    for bad in [
        "me",
        "ts:",
        "ts-node:",
        "ts:a b",
        "tag:x",
        &format!("ts:{}", "x".repeat(300)),
    ] {
        assert!(s.add("n", &B, bad, 100, 60).is_err(), "{bad:?}");
    }
    assert!(s.add("n", &B, NODE, 100, 0).is_err());
    assert!(s.add("n", &B, NODE, 100, MAX_TTL + 1).is_err());
    assert_eq!(s.add("n", &B, NODE, 100, MAX_TTL), Ok(100 + MAX_TTL));
    s.redeem(&A, ME, 101).unwrap();
    assert!(
        s.add("again", &[3; LEN], ME, 102, 60).is_err(),
        "already paired"
    );
}

#[test]
fn purge_drops_only_the_expired() {
    let mut s = with(100);
    s.add("short", &B, NODE, 100, 10).unwrap();
    assert_eq!(s.purge(110), 1);
    assert_eq!(s.pending().map(|(n, _)| n).collect::<Vec<_>>(), ["phone"]);
    assert_eq!(s.purge(110), 0);
}

#[test]
fn revoke_removes_pending_and_paired_and_refuses_a_missing_one() {
    let mut s = with(100);
    s.revoke_pending("phone").unwrap();
    assert!(s.revoke_pending("phone").is_err());
    assert_eq!(
        s.redeem(&A, ME, 101),
        Err(Refused::Unknown),
        "a revoked token is dead"
    );
    s.add("phone", &A, ME, 100, 60).unwrap();
    s.redeem(&A, ME, 101).unwrap();
    s.revoke_paired(ME).unwrap();
    assert!(s.revoke_paired(ME).is_err());
    assert_eq!(s, State::default());
}
