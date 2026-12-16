//! Private exact-operation owner lifecycle (card #1821). No registered API.
//!
//! Reuses transport-bound Board Identity, the existing Ed25519 primitive and
//! private atomic-file persistence. BBP receipts, Board declarations and UI
//! approvals do not enter this journal. Wiring any caller is a separate change.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

use rusty_pk::ed25519::{SigningKey, verify};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::api::Identity;

const VERSION: &str = "mill-owner-exact-op-v1";
const MAX_RECORDS: usize = 128;
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_AGE: u64 = 60;
const MAX_LIFETIME: u64 = 3600;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    revision: u64,
    owner: Identity,
    audience: String,
    repository: String,
    repository_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    stage: String,
    repo: String,
    pr: u64,
    head: String,
    base: String,
    group: String,
    group_base: String,
    parents: Vec<String>,
}

impl Operation {
    fn check(&self, policy: &Policy) -> Result<()> {
        let sha = |s: &str| {
            s.len() == 40
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        };
        if self.repo != policy.repository
            || self.pr == 0
            || !sha(&self.head)
            || !sha(&self.base)
            || self.head == self.base
        {
            return Err("operation_scope");
        }
        match self.stage.as_str() {
            "pre_enqueue"
                if self.group.is_empty()
                    && self.group_base.is_empty()
                    && self.parents.is_empty() =>
            {
                Ok(())
            }
            "queued_finality"
                if sha(&self.group)
                    && sha(&self.group_base)
                    && self.parents == [self.group_base.clone(), self.head.clone()]
                    && self.group != self.group_base
                    && self.group != self.head
                    && self.group_base != self.head =>
            {
                Ok(())
            }
            _ => Err("operation_stage_or_parents"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Coverage {
    card_id: Uuid,
    card_revision: u64,
    timeline: String,
    reviews: String,
    threads: String,
}

impl Coverage {
    fn check(&self) -> Result<()> {
        let digest = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        };
        if self.card_id.is_nil()
            || !digest(&self.timeline)
            || !digest(&self.reviews)
            || !digest(&self.threads)
        {
            return Err("coverage_invalid");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Allow,
    Revoke,
    Regrant,
}

/// Complete readback and gesture, bound to the displayed journal revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Gesture {
    id: Uuid,
    owner: String,
    audience: String,
    policy_revision: u64,
    epoch: Uuid,
    if_sequence: u64,
    operation: Operation,
    coverage: Coverage,
    change: Change,
    /// Exact prior allow/revoke incarnation; None for the initial allow.
    replaces: Option<u64>,
    displayed_at: u64,
    expires_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: String,
    policy: Policy,
    sequence: u64,
    issued_at: u64,
    previous: Vec<u8>,
    gesture: Gesture,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed<T> {
    body: T,
    signature: Vec<u8>,
}

fn sign<T: Serialize>(key: &SigningKey, body: T) -> Result<Signed<T>> {
    let bytes = serde_json::to_vec(&body).map_err(|_| "serialization_failed")?;
    let signature = key.sign(&bytes).map_err(|_| "signing_failed")?.to_vec();
    Ok(Signed { body, signature })
}

fn authenticate<T: Serialize>(key: &SigningKey, signed: &Signed<T>) -> Result<()> {
    let bytes = serde_json::to_vec(&signed.body).map_err(|_| "serialization_failed")?;
    verify(key.public_key(), &bytes, &signed.signature).map_err(|_| "authentication_failed")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    version: String,
    policy: Policy,
    epoch: Uuid,
    records: Vec<Signed<Receipt>>,
}

/// Retain outside the journal for restart/restore detection. Losing the journal
/// and every independent floor cannot be detected by a new process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Floor {
    epoch: Uuid,
    sequence: u64,
    signature: Vec<u8>,
    observed_at: u64,
}

/// A verified integration may convey one gesture; it has no signing/store API.
/// The implementation is privileged trust setup, never supplied in JSON.
trait TrustedIntegration {
    fn verify_gesture(&self, input: &[u8]) -> Result<(Identity, Gesture)>;
}

/// Exclusive private journal. A leftover crash lock fails closed; it is never
/// removed automatically. There is no key loading, generation or rotation here.
struct Lifecycle<'a> {
    path: PathBuf,
    lock: PathBuf,
    key: &'a SigningKey,
    policy: Policy,
    floor: Floor,
    poisoned: bool,
}

/// A separately retained rollback anchor, never another authorization journal.
/// Unregistered source-only read: no key discovery, initialization or route.
fn read_with_durable_floor(
    journal: &Path,
    key: &SigningKey,
    policy: Policy,
    floor_path: &Path,
    operation: &Operation,
    coverage: &Coverage,
    now: u64,
) -> Result<Value> {
    read_with_floor_commit(
        journal,
        key,
        policy,
        floor_path,
        operation,
        coverage,
        now,
        rusty_atomic_file::write_private,
    )
}

struct FloorReadLock(PathBuf);
impl Drop for FloorReadLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn read_with_floor_commit(
    journal: &Path,
    key: &SigningKey,
    policy: Policy,
    floor_path: &Path,
    operation: &Operation,
    coverage: &Coverage,
    now: u64,
    commit: impl FnOnce(&Path, &[u8]) -> std::io::Result<()>,
) -> Result<Value> {
    let journal_name = fs::canonicalize(journal).map_err(|_| "journal_missing")?;
    let floor_name = fs::canonicalize(floor_path).map_err(|_| "durable_floor_missing")?;
    let metadata = fs::symlink_metadata(floor_path).map_err(|_| "durable_floor_missing")?;
    if journal_name == floor_name || !metadata.is_file() || metadata.len() > 4096 {
        return Err("durable_floor_invalid_path_or_size");
    }
    // Serialize floor read/verification/publication across processes. A crash
    // lock is never removed automatically. Acquire this before the journal lock.
    let lock_path = floor_name.with_extension("floor-lock");
    if lock_path == journal_name || lock_path == journal_name.with_extension("owner-lock") {
        return Err("durable_floor_invalid_path_or_size");
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(&lock_path)
        .map_err(|_| "durable_floor_locked")?;
    let _lock = FloorReadLock(lock_path);
    let text = crate::identities::read_private(floor_path)
        .map_err(|_| "durable_floor_not_private_or_unreadable")?;
    let floor: Floor = serde_json::from_str(&text).map_err(|_| "durable_floor_invalid")?;
    let mut lifecycle = Lifecycle::open(journal, key, policy, floor.clone(), false)?;
    let result = lifecycle.snapshot(operation, coverage, now);
    // Retain revocation/high-sequence observations even when no grant is effective.
    // A visible equal floor may follow a rename whose parent sync failed. Every
    // successful read must confirm durability, even on a same-clock retry.
    // Failure returns no projection; reopening must re-verify both retained stores.
    if result.is_ok() || lifecycle.floor != floor {
        let updated = serde_json::to_vec(&lifecycle.floor).map_err(|_| "durable_floor_invalid")?;
        commit(floor_path, &updated).map_err(|_| "durable_floor_commit_uncertain")?;
    }
    result
}

impl Drop for Lifecycle<'_> {
    fn drop(&mut self) {
        // A failed lock cleanup only leaves the journal unavailable.
        let _ = fs::remove_file(&self.lock);
    }
}

impl<'a> Lifecycle<'a> {
    fn open(
        path: &Path,
        key: &'a SigningKey,
        policy: Policy,
        floor: Floor,
        create: bool,
    ) -> Result<Self> {
        if policy.revision == 0
            || policy.repository_id == 0
            || policy.audience.is_empty()
            || policy.owner.actor.is_empty()
            || policy.owner.connector
            || policy.owner.provider.as_deref() != Some("human")
            || floor.epoch.is_nil()
            || floor.sequence > MAX_RECORDS as u64
            || (floor.sequence == 0 && !floor.signature.is_empty())
        {
            return Err("policy_invalid");
        }
        let lock = path.with_extension("owner-lock");
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&lock).map_err(|_| "journal_locked")?;
        let mut model = Self {
            path: path.into(),
            lock,
            key,
            policy,
            floor,
            poisoned: false,
        };
        if create {
            if model.floor.sequence != 0 || !model.floor.signature.is_empty() {
                return Err("initial_floor_invalid");
            }
            options
                .open(path)
                .map_err(|_| "journal_already_exists_or_unwritable")?;
            let state = State {
                version: VERSION.into(),
                policy: model.policy.clone(),
                epoch: model.floor.epoch,
                records: vec![],
            };
            model.persist(&state, rusty_atomic_file::write_private)?;
        }
        model.read()?;
        Ok(model)
    }

    fn read(&mut self) -> Result<State> {
        if self.poisoned {
            return Err("journal_commit_uncertain_reopen_required");
        }
        if fs::metadata(&self.path)
            .map_err(|_| "journal_missing")?
            .len()
            > MAX_BYTES
        {
            return Err("journal_capacity");
        }
        let text = crate::identities::read_private(&self.path)
            .map_err(|_| "journal_not_private_or_unreadable")?;
        let signed: Signed<State> = serde_json::from_str(&text).map_err(|_| "journal_invalid")?;
        authenticate(self.key, &signed)?;
        let state = signed.body;
        if state.version != VERSION
            || state.policy != self.policy
            || state.epoch != self.floor.epoch
        {
            return Err("journal_policy_or_epoch_changed");
        }
        if state.records.len() > MAX_RECORDS || state.records.len() < self.floor.sequence as usize {
            return Err("journal_rollback_or_capacity");
        }
        let mut previous = vec![];
        let mut last_time = 0;
        let mut ids = std::collections::HashSet::new();
        for (index, record) in state.records.iter().enumerate() {
            authenticate(self.key, record)?;
            let r = &record.body;
            if r.version != VERSION
                || r.policy != self.policy
                || r.sequence != index as u64 + 1
                || r.previous != previous
                || r.issued_at < last_time
                || !ids.insert(r.gesture.id)
            {
                return Err("journal_history_invalid");
            }
            self.check_gesture(&r.gesture, r.issued_at)?;
            Self::transition(&state.records[..index], &r.gesture)?;
            previous.clone_from(&record.signature);
            last_time = r.issued_at;
        }
        if self.floor.sequence > 0
            && state.records[self.floor.sequence as usize - 1].signature != self.floor.signature
        {
            return Err("journal_floor_conflict");
        }
        self.floor = Floor {
            epoch: state.epoch,
            sequence: state.records.len() as u64,
            signature: previous,
            observed_at: self.floor.observed_at.max(last_time),
        };
        Ok(state)
    }

    fn check_gesture(&self, gesture: &Gesture, now: u64) -> Result<()> {
        if gesture.id.is_nil()
            || gesture.owner != self.policy.owner.actor
            || gesture.audience != self.policy.audience
            || gesture.policy_revision != self.policy.revision
            || gesture.epoch != self.floor.epoch
        {
            return Err("gesture_principal_audience_policy_or_epoch");
        }
        if gesture.displayed_at > now
            || now - gesture.displayed_at > MAX_AGE
            || gesture.expires_at <= now
            || gesture.expires_at - gesture.displayed_at > MAX_LIFETIME
        {
            return Err("gesture_stale_or_expired");
        }
        gesture.operation.check(&self.policy)?;
        gesture.coverage.check()
    }

    fn transition(records: &[Signed<Receipt>], gesture: &Gesture) -> Result<()> {
        if gesture.if_sequence != records.len() as u64 {
            return Err("stale_display_sequence");
        }
        let prior = records
            .iter()
            .rev()
            .find(|r| r.body.gesture.operation == gesture.operation);
        match (gesture.change, prior) {
            (Change::Allow, None) if gesture.replaces.is_none() => Ok(()),
            (Change::Revoke, Some(r))
                if r.body.gesture.change != Change::Revoke
                    && gesture.replaces == Some(r.body.sequence) =>
            {
                Ok(())
            }
            (Change::Regrant, Some(r))
                if r.body.gesture.change == Change::Revoke
                    && gesture.replaces == Some(r.body.sequence) =>
            {
                Ok(())
            }
            _ => Err("invalid_lifecycle_transition"),
        }
    }

    /// `current` and `coverage` must come from the trusted readback, not from the
    /// submitted gesture. No actor/role fields in the payload establish identity.
    fn direct(
        &mut self,
        identity: &Identity,
        gesture: Gesture,
        current: &Operation,
        coverage: &Coverage,
        now: u64,
    ) -> Result<Signed<Receipt>> {
        self.apply(
            identity,
            gesture,
            current,
            coverage,
            now,
            rusty_atomic_file::write_private,
        )
    }

    fn integration(
        &mut self,
        seam: &dyn TrustedIntegration,
        input: &[u8],
        current: &Operation,
        coverage: &Coverage,
        now: u64,
    ) -> Result<Signed<Receipt>> {
        if input.len() as u64 > MAX_BYTES {
            return Err("integration_input_capacity");
        }
        let (identity, gesture) = seam.verify_gesture(input)?;
        self.direct(&identity, gesture, current, coverage, now)
    }

    fn apply<F>(
        &mut self,
        identity: &Identity,
        gesture: Gesture,
        current: &Operation,
        coverage: &Coverage,
        now: u64,
        commit: F,
    ) -> Result<Signed<Receipt>>
    where
        F: FnOnce(&Path, &[u8]) -> std::io::Result<()>,
    {
        if identity != &self.policy.owner {
            return Err("verified_owner_required");
        }
        self.check_gesture(&gesture, now)?;
        if &gesture.operation != current || &gesture.coverage != coverage {
            return Err("stale_readback_scope_or_coverage");
        }
        let mut state = self.read()?;
        if now < self.floor.observed_at {
            return Err("clock_rollback");
        }
        self.floor.observed_at = now;
        if let Some(record) = state
            .records
            .iter()
            .find(|r| r.body.gesture.id == gesture.id)
        {
            if record.body.gesture == gesture && record.body.sequence == self.floor.sequence {
                return Ok(record.clone());
            }
            return Err("gesture_duplicate_conflict_or_replay");
        }
        if state.records.len() >= MAX_RECORDS {
            return Err("journal_capacity");
        }
        Self::transition(&state.records, &gesture)?;
        let record = sign(
            self.key,
            Receipt {
                version: VERSION.into(),
                policy: self.policy.clone(),
                sequence: self.floor.sequence + 1,
                issued_at: now,
                previous: self.floor.signature.clone(),
                gesture,
            },
        )?;
        state.records.push(record.clone());
        self.persist(&state, commit)?;
        self.floor = Floor {
            epoch: state.epoch,
            sequence: record.body.sequence,
            signature: record.signature.clone(),
            observed_at: now,
        };
        Ok(record)
    }

    fn persist<F>(&mut self, state: &State, commit: F) -> Result<()>
    where
        F: FnOnce(&Path, &[u8]) -> std::io::Result<()>,
    {
        let bytes =
            serde_json::to_vec(&sign(self.key, state)?).map_err(|_| "serialization_failed")?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("journal_capacity");
        }
        // Atomic replacement may have succeeded before directory fsync failed.
        // Do not hand out a receipt or use cached authority after any error.
        if commit(&self.path, &bytes).is_err() {
            self.poisoned = true;
            return Err("journal_commit_uncertain_reopen_required");
        }
        Ok(())
    }

    /// Authenticated *current* coverage, not standalone bearer authority. The
    /// privileged in-process port must read this again for every boundary fence.
    fn snapshot(&mut self, operation: &Operation, coverage: &Coverage, now: u64) -> Result<Value> {
        operation.check(&self.policy)?;
        coverage.check()?;
        let state = self.read()?;
        if state.records.len() >= MAX_RECORDS {
            return Err("journal_coverage_incomplete_at_capacity");
        }
        if now < self.floor.observed_at {
            return Err("clock_rollback");
        }
        self.floor.observed_at = now;
        let record = state
            .records
            .iter()
            .rev()
            .find(|r| &r.body.gesture.operation == operation)
            .ok_or("authority_missing")?;
        let r = &record.body;
        if r.gesture.change == Change::Revoke {
            return Err("authority_revoked");
        }
        if &r.gesture.coverage != coverage {
            return Err("authority_coverage_changed");
        }
        if now < r.issued_at || now >= r.gesture.expires_at {
            return Err("authority_expired");
        }
        let reference = format!("{}:{}:{}", VERSION, state.epoch, r.sequence);
        Ok(json!({
            "source": VERSION, "owner": self.policy.owner.actor, "audience": self.policy.audience,
            "policy_revision": self.policy.revision, "epoch": state.epoch,
            "repository_id": self.policy.repository_id, "sequence": self.floor.sequence,
            "effective_version": r.sequence, "revocations_complete": true, "holds_complete": true,
            "hold_coverage": coverage, "holds": [], "core_version": 4,
            "authorization": {"issuer": self.policy.owner.actor, "approved": true, "revoked": false,
                "action": if operation.stage == "pre_enqueue" { "enqueue" } else { "finalize" },
                "reference": reference, "issued_at": r.issued_at, "expires_at": r.gesture.expires_at, "operation": operation},
            "review_receipt": null, "original_intent": null, "base_advance": null
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::api::ViewProfile;

    struct Fixture {
        dir: PathBuf,
        key: SigningKey,
        snapshot: Value,
    }
    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("p1b-owner-{}", Uuid::new_v4()));
            fs::create_dir(&dir).unwrap();
            Self {
                dir,
                key: SigningKey::from_seed(&[5; 32]).unwrap(),
                snapshot: serde_json::from_str(include_str!(
                    "../../../../docs/integration-observe/p1b/snapshot.json"
                ))
                .unwrap(),
            }
        }
        fn path(&self) -> PathBuf {
            self.dir.join("owner.json")
        }
        fn policy(&self) -> Policy {
            Policy {
                revision: 1,
                owner: Identity {
                    actor: "owner".into(),
                    role: "admin".into(),
                    projects: None,
                    connector: false,
                    provider: Some("human".into()),
                    view: ViewProfile::Full,
                },
                audience: "integration-observe".into(),
                repository: "Rusty-Mill/rusty_mill".into(),
                repository_id: 1000,
            }
        }
        fn floor(&self) -> Floor {
            Floor {
                epoch: Uuid::from_u128(2),
                sequence: 0,
                signature: vec![],
                observed_at: 0,
            }
        }
        fn open(&self, floor: Floor, create: bool) -> Result<Lifecycle<'_>> {
            Lifecycle::open(&self.path(), &self.key, self.policy(), floor, create)
        }
        fn operation(&self) -> Operation {
            serde_json::from_value(self.snapshot["authorization"]["operation"].clone()).unwrap()
        }
        fn coverage(&self) -> Coverage {
            serde_json::from_value(self.snapshot["hold_coverage"].clone()).unwrap()
        }
        fn gesture(&self) -> Gesture {
            Gesture {
                id: Uuid::from_u128(3),
                owner: "owner".into(),
                audience: "integration-observe".into(),
                policy_revision: 1,
                epoch: self.floor().epoch,
                if_sequence: 0,
                operation: self.operation(),
                coverage: self.coverage(),
                change: Change::Allow,
                replaces: None,
                displayed_at: 190,
                expires_at: 300,
            }
        }
        fn apply(&self, model: &mut Lifecycle<'_>, gesture: Gesture) -> Result<Signed<Receipt>> {
            model.direct(
                &self.policy().owner,
                gesture,
                &self.operation(),
                &self.coverage(),
                model.floor.observed_at.max(190),
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn exact_owner_signed_allow_revoke_regrant_and_duplicate_delivery() {
        let f = Fixture::new();
        let mut m = f.open(f.floor(), true).unwrap();
        let allow = f.gesture();
        let first = f.apply(&mut m, allow.clone()).unwrap();
        authenticate(&f.key, &first).unwrap();
        assert_eq!(f.apply(&mut m, allow.clone()).unwrap(), first);
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200).unwrap(),
            f.snapshot
        );
        let mut revoke = allow.clone();
        revoke.id = Uuid::from_u128(4);
        revoke.if_sequence = 1;
        revoke.change = Change::Revoke;
        revoke.replaces = Some(1);
        let second = f.apply(&mut m, revoke.clone()).unwrap();
        assert_eq!(second.body.sequence, 2);
        assert_eq!(second.body.previous, first.signature);
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200),
            Err("authority_revoked")
        );
        assert_eq!(
            f.apply(&mut m, allow),
            Err("gesture_duplicate_conflict_or_replay")
        );
        let mut regrant = revoke.clone();
        regrant.id = Uuid::from_u128(5);
        regrant.if_sequence = 2;
        regrant.change = Change::Regrant;
        regrant.replaces = Some(2);
        let third = f.apply(&mut m, regrant).unwrap();
        assert_eq!(third.body.sequence, 3);
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200).unwrap()["effective_version"],
            3
        );
        assert_eq!(
            f.apply(&mut m, revoke),
            Err("gesture_duplicate_conflict_or_replay")
        );
        let mut old_revoke = f.gesture();
        old_revoke.id = Uuid::from_u128(6);
        old_revoke.if_sequence = 3;
        old_revoke.change = Change::Revoke;
        old_revoke.replaces = Some(1);
        assert_eq!(
            f.apply(&mut m, old_revoke),
            Err("invalid_lifecycle_transition")
        );
    }

    #[test]
    fn integration_conveys_one_gesture_into_the_same_owner_path() {
        struct Seam(Identity, Gesture);
        impl TrustedIntegration for Seam {
            fn verify_gesture(&self, input: &[u8]) -> Result<(Identity, Gesture)> {
                if input != b"verified-test-gesture" {
                    return Err("integration_unverified");
                }
                Ok((self.0.clone(), self.1.clone()))
            }
        }
        let f = Fixture::new();
        let mut m = f.open(f.floor(), true).unwrap();
        let seam = Seam(f.policy().owner, f.gesture());
        assert_eq!(
            m.integration(&seam, b"raw assertion", &f.operation(), &f.coverage(), 190),
            Err("integration_unverified")
        );
        let r = m
            .integration(
                &seam,
                b"verified-test-gesture",
                &f.operation(),
                &f.coverage(),
                190,
            )
            .unwrap();
        assert_eq!(f.apply(&mut m, f.gesture()).unwrap(), r);
        let mut wrong = f.policy().owner;
        wrong.actor = "generic-admin".into();
        let seam = Seam(wrong, f.gesture());
        assert_eq!(
            m.integration(
                &seam,
                b"verified-test-gesture",
                &f.operation(),
                &f.coverage(),
                190
            ),
            Err("verified_owner_required")
        );
        assert_eq!(m.read().unwrap().records.len(), 1);
    }

    #[test]
    fn generic_admin_agent_connector_and_wrong_principal_are_not_owner() {
        let f = Fixture::new();
        let mut m = f.open(f.floor(), true).unwrap();
        for edit in [
            |i: &mut Identity| i.actor = "other-admin".into(),
            |i: &mut Identity| i.connector = true,
            |i: &mut Identity| i.provider = Some("openai".into()),
            |i: &mut Identity| i.role = "builder".into(),
            |i: &mut Identity| i.projects = Some(vec!["other".into()]),
        ] {
            let mut identity = f.policy().owner;
            edit(&mut identity);
            assert_eq!(
                m.direct(&identity, f.gesture(), &f.operation(), &f.coverage(), 190),
                Err("verified_owner_required")
            );
        }
        assert_eq!(m.read().unwrap().records.len(), 0);
    }

    #[test]
    fn wrong_audience_policy_epoch_stale_display_head_base_and_coverage_deny() {
        let f = Fixture::new();
        let mut m = f.open(f.floor(), true).unwrap();
        for edit in [
            |g: &mut Gesture| g.audience = "other".into(),
            |g: &mut Gesture| g.owner = "admin".into(),
            |g: &mut Gesture| g.policy_revision = 2,
            |g: &mut Gesture| g.epoch = Uuid::from_u128(99),
            |g: &mut Gesture| g.displayed_at = 1,
            |g: &mut Gesture| g.displayed_at = 191,
            |g: &mut Gesture| g.expires_at = 190,
            |g: &mut Gesture| g.expires_at = 4000,
            |g: &mut Gesture| g.if_sequence = 1,
            |g: &mut Gesture| g.id = Uuid::nil(),
            |g: &mut Gesture| g.operation.head = "c".repeat(40),
            |g: &mut Gesture| g.operation.base = "d".repeat(40),
            |g: &mut Gesture| g.operation.pr = 2,
            |g: &mut Gesture| g.operation.repo = "other/repo".into(),
            |g: &mut Gesture| g.coverage.card_revision += 1,
            |g: &mut Gesture| g.coverage.threads = "a".repeat(64),
            |g: &mut Gesture| g.change = Change::Regrant,
        ] {
            let mut g = f.gesture();
            edit(&mut g);
            assert!(f.apply(&mut m, g).is_err());
        }
        assert_eq!(m.read().unwrap().records.len(), 0);
        f.apply(&mut m, f.gesture()).unwrap();
        let mut conflict = f.gesture();
        conflict.expires_at += 1;
        assert_eq!(
            f.apply(&mut m, conflict),
            Err("gesture_duplicate_conflict_or_replay")
        );
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 189),
            Err("clock_rollback")
        );
        let mut coverage = f.coverage();
        coverage.card_revision += 1;
        assert_eq!(
            m.snapshot(&f.operation(), &coverage, 200),
            Err("authority_coverage_changed")
        );
        let mut operation = f.operation();
        operation.head = "c".repeat(40);
        assert_eq!(
            m.snapshot(&operation, &f.coverage(), 200),
            Err("authority_missing")
        );
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 300),
            Err("authority_expired")
        );
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200),
            Err("clock_rollback")
        );
        let floor = m.floor.clone();
        drop(m);
        let mut m = f.open(floor, false).unwrap();
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200),
            Err("clock_rollback")
        );
    }

    #[test]
    fn finality_and_new_base_are_independent_exact_operations() {
        let f = Fixture::new();
        let mut m = f.open(f.floor(), true).unwrap();
        f.apply(&mut m, f.gesture()).unwrap();
        let mut op = f.operation();
        op.stage = "queued_finality".into();
        op.group = "1".repeat(40);
        op.group_base.clone_from(&op.base);
        op.parents = vec![op.base.clone(), op.head.clone()];
        assert_eq!(
            m.snapshot(&op, &f.coverage(), 200),
            Err("authority_missing")
        );
        let mut g = f.gesture();
        g.id = Uuid::from_u128(4);
        g.if_sequence = 1;
        g.operation = op.clone();
        m.direct(&f.policy().owner, g, &op, &f.coverage(), 200)
            .unwrap();
        assert_eq!(
            m.snapshot(&op, &f.coverage(), 200).unwrap()["authorization"]["action"],
            "finalize"
        );
        op.group_base = "2".repeat(40);
        op.parents[0].clone_from(&op.group_base);
        assert_eq!(
            m.snapshot(&op, &f.coverage(), 200),
            Err("authority_missing")
        );
        op.parents.reverse();
        assert_eq!(op.check(&f.policy()), Err("operation_stage_or_parents"));
    }

    #[test]
    fn restart_retains_receipts_and_refuses_restore_epoch_policy_and_signature_changes() {
        let f = Fixture::new();
        let mut m = f.open(f.floor(), true).unwrap();
        let old = fs::read(f.path()).unwrap();
        f.apply(&mut m, f.gesture()).unwrap();
        let floor = m.floor.clone();
        let current = fs::read(f.path()).unwrap();
        drop(m);
        let mut m = f.open(floor.clone(), false).unwrap();
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200).unwrap(),
            f.snapshot
        );
        drop(m);
        rusty_atomic_file::write_private(&f.path(), &old).unwrap();
        assert!(matches!(
            f.open(floor.clone(), false),
            Err("journal_rollback_or_capacity")
        ));
        rusty_atomic_file::write_private(&f.path(), &current).unwrap();
        let mut other_epoch = floor.clone();
        other_epoch.epoch = Uuid::from_u128(99);
        assert!(matches!(
            f.open(other_epoch, false),
            Err("journal_policy_or_epoch_changed")
        ));
        let mut policy = f.policy();
        policy.revision += 1;
        assert!(matches!(
            Lifecycle::open(&f.path(), &f.key, policy, floor.clone(), false),
            Err("journal_policy_or_epoch_changed")
        ));
        let wrong = SigningKey::from_seed(&[6; 32]).unwrap();
        assert!(matches!(
            Lifecycle::open(&f.path(), &wrong, f.policy(), floor.clone(), false),
            Err("authentication_failed")
        ));
        let mut conflicting = floor.clone();
        conflicting.signature[0] ^= 1;
        assert!(matches!(
            f.open(conflicting, false),
            Err("journal_floor_conflict")
        ));
        let mut body: Signed<State> = serde_json::from_slice(&current).unwrap();
        body.body.records[0].body.gesture.expires_at += 1;
        rusty_atomic_file::write_private(&f.path(), &serde_json::to_vec(&body).unwrap()).unwrap();
        assert!(matches!(f.open(floor, false), Err("authentication_failed")));
    }

    #[test]
    fn failed_and_uncertain_commit_never_return_receipt_and_reconcile_on_restart() {
        for after_write in [false, true] {
            let f = Fixture::new();
            let mut m = f.open(f.floor(), true).unwrap();
            let floor = m.floor.clone();
            let result = m.apply(
                &f.policy().owner,
                f.gesture(),
                &f.operation(),
                &f.coverage(),
                190,
                |path, bytes| {
                    if after_write {
                        rusty_atomic_file::write_private(path, bytes)?;
                    }
                    Err(std::io::Error::other("injected commit failure"))
                },
            );
            assert_eq!(result, Err("journal_commit_uncertain_reopen_required"));
            assert_eq!(
                m.snapshot(&f.operation(), &f.coverage(), 200),
                Err("journal_commit_uncertain_reopen_required")
            );
            drop(m);
            let mut m = f.open(floor, false).unwrap();
            assert_eq!(m.read().unwrap().records.len(), usize::from(after_write));
            let r = f.apply(&mut m, f.gesture()).unwrap();
            assert_eq!(r.body.sequence, 1);
            assert_eq!(m.read().unwrap().records.len(), 1);
        }
    }

    #[test]
    fn missing_or_competing_journal_never_bootstraps_authority() {
        let f = Fixture::new();
        assert!(matches!(f.open(f.floor(), false), Err("journal_missing")));
        let mut m = f.open(f.floor(), true).unwrap();
        assert!(matches!(f.open(f.floor(), false), Err("journal_locked")));
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200),
            Err("authority_missing")
        );
        f.apply(&mut m, f.gesture()).unwrap();
        fs::remove_file(f.path()).unwrap();
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200),
            Err("journal_missing")
        );
    }

    #[test]
    fn valid_full_history_cannot_claim_complete_effective_coverage() {
        let f = Fixture::new();
        let mut m = f.open(f.floor(), true).unwrap();
        for seq in 0..MAX_RECORDS {
            let mut g = f.gesture();
            g.id = Uuid::from_u128(seq as u128 + 10);
            g.if_sequence = seq as u64;
            g.change = if seq == 0 {
                Change::Allow
            } else if seq % 2 == 1 {
                Change::Revoke
            } else {
                Change::Regrant
            };
            g.replaces = if seq == 0 { None } else { Some(seq as u64) };
            f.apply(&mut m, g).unwrap();
        }
        assert_eq!(m.read().unwrap().records.len(), MAX_RECORDS);
        assert_eq!(
            m.snapshot(&f.operation(), &f.coverage(), 200),
            Err("journal_coverage_incomplete_at_capacity")
        );
        let before = fs::read(f.path()).unwrap();
        let mut g = f.gesture();
        g.id = Uuid::from_u128(999);
        g.if_sequence = 128;
        g.change = Change::Regrant;
        g.replaces = Some(128);
        assert_eq!(f.apply(&mut m, g), Err("journal_capacity"));
        assert_eq!(fs::read(f.path()).unwrap(), before);
    }

    #[test]
    fn actual_model_projection_matches_python_boundary_fixture() {
        let f = Fixture::new();
        let mut m = f.open(f.floor(), true).unwrap();
        f.apply(&mut m, f.gesture()).unwrap();
        drop(m);
        let floor_path = f.dir.join("retained-floor.json");
        rusty_atomic_file::write_private(&floor_path, &serde_json::to_vec(&f.floor()).unwrap())
            .unwrap();
        let projection = read_with_durable_floor(
            &f.path(),
            &f.key,
            f.policy(),
            &floor_path,
            &f.operation(),
            &f.coverage(),
            200,
        )
        .unwrap();
        assert_eq!(projection, f.snapshot);
        let retained: Floor =
            serde_json::from_str(&crate::identities::read_private(&floor_path).unwrap()).unwrap();
        assert_eq!(retained.sequence, 1);
        assert_eq!(retained.observed_at, 200);
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::process::{Command, Stdio};
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
            let mut child = Command::new("python3")
                .current_dir(&root)
                .args([
                    ".github/scripts/test_integration_owner_authority.py",
                    "--model-projection",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(&serde_json::to_vec(&projection).unwrap())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn durable_read_retains_revocation_and_refuses_replica_or_backup_rollback() {
        let f = Fixture::new();
        let mut model = f.open(f.floor(), true).unwrap();
        f.apply(&mut model, f.gesture()).unwrap();
        let old_journal = fs::read(f.path()).unwrap();
        drop(model);
        let floor_path = f.dir.join("retained-floor.json");
        rusty_atomic_file::write_private(&floor_path, &serde_json::to_vec(&f.floor()).unwrap())
            .unwrap();
        let read = |path: &Path, at| {
            read_with_durable_floor(
                path,
                &f.key,
                f.policy(),
                &floor_path,
                &f.operation(),
                &f.coverage(),
                at,
            )
        };
        assert_eq!(read(&f.path(), 200).unwrap(), f.snapshot);
        assert_eq!(
            fs::read(f.path()).unwrap(),
            old_journal,
            "read never rewrites authority"
        );
        assert_eq!(read(&f.path(), 199), Err("clock_rollback"));
        let retained: Floor =
            serde_json::from_str(&crate::identities::read_private(&floor_path).unwrap()).unwrap();
        let mut model = f.open(retained, false).unwrap();
        let mut revoke = f.gesture();
        revoke.id = Uuid::new_v4();
        revoke.if_sequence = 1;
        revoke.change = Change::Revoke;
        revoke.replaces = Some(1);
        f.apply(&mut model, revoke).unwrap();
        drop(model);
        assert_eq!(read(&f.path(), 210), Err("authority_revoked"));
        let floor_bytes = fs::read(&floor_path).unwrap();
        let retained: Floor = serde_json::from_slice(&floor_bytes).unwrap();
        assert_eq!(retained.sequence, 2);
        assert_eq!(retained.observed_at, 210);
        let replica = f.dir.join("stale-replica.json");
        rusty_atomic_file::write_private(&replica, &old_journal).unwrap();
        assert!(
            read(&replica, 220).is_err(),
            "old replica cannot revive a grant"
        );
        rusty_atomic_file::write_private(&f.path(), &old_journal).unwrap();
        assert!(
            read(&f.path(), 220).is_err(),
            "old backup cannot revive a grant"
        );
        assert_eq!(fs::read(&floor_path).unwrap(), floor_bytes);
    }

    #[test]
    fn durable_read_never_initializes_floor_or_returns_before_floor_commit() {
        let f = Fixture::new();
        let mut model = f.open(f.floor(), true).unwrap();
        f.apply(&mut model, f.gesture()).unwrap();
        drop(model);
        let floor_path = f.dir.join("retained-floor.json");
        assert_eq!(
            read_with_durable_floor(
                &f.path(),
                &f.key,
                f.policy(),
                &floor_path,
                &f.operation(),
                &f.coverage(),
                200
            ),
            Err("durable_floor_missing")
        );
        assert!(!floor_path.exists());
        rusty_atomic_file::write_private(&floor_path, &serde_json::to_vec(&f.floor()).unwrap())
            .unwrap();
        let before = fs::read(&floor_path).unwrap();
        assert_eq!(
            read_with_floor_commit(
                &f.path(),
                &f.key,
                f.policy(),
                &floor_path,
                &f.operation(),
                &f.coverage(),
                200,
                |_, _| Err(std::io::Error::other("disposable failed fsync"))
            ),
            Err("durable_floor_commit_uncertain")
        );
        assert_eq!(fs::read(&floor_path).unwrap(), before);
        assert!(
            read_with_durable_floor(
                &f.path(),
                &f.key,
                f.policy(),
                &floor_path,
                &f.operation(),
                &f.coverage(),
                200
            )
            .is_ok()
        );
        fs::write(
            floor_path.with_extension("floor-lock"),
            b"retained crash lock",
        )
        .unwrap();
        assert_eq!(
            read_with_durable_floor(
                &f.path(),
                &f.key,
                f.policy(),
                &floor_path,
                &f.operation(),
                &f.coverage(),
                201
            ),
            Err("durable_floor_locked")
        );
    }

    #[test]
    fn durable_floor_same_clock_retry_must_reconfirm_visible_replacement() {
        let f = Fixture::new();
        let mut model = f.open(f.floor(), true).unwrap();
        f.apply(&mut model, f.gesture()).unwrap();
        let journal = fs::read(f.path()).unwrap();
        drop(model);
        let floor_path = f.dir.join("retained-floor.json");
        rusty_atomic_file::write_private(&floor_path, &serde_json::to_vec(&f.floor()).unwrap())
            .unwrap();
        let read = |commit| {
            read_with_floor_commit(
                &f.path(),
                &f.key,
                f.policy(),
                &floor_path,
                &f.operation(),
                &f.coverage(),
                200,
                commit,
            )
        };
        // Model the atomic writer's documented uncertain outcome: the private
        // file is synced and renamed, but parent-directory sync never succeeds.
        let uncertain: fn(&Path, &[u8]) -> std::io::Result<()> = |path, bytes| {
            let temporary = path.with_extension("unsynced-replacement");
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&temporary)?;
            std::io::Write::write_all(&mut file, bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(temporary, path)?;
            Err(std::io::Error::other("injected parent sync failure"))
        };
        for _ in 0..3 {
            assert_eq!(read(uncertain), Err("durable_floor_commit_uncertain"));
            let visible: Floor = serde_json::from_slice(&fs::read(&floor_path).unwrap()).unwrap();
            assert_eq!(visible.sequence, 1);
            assert_eq!(visible.observed_at, 200);
            assert_eq!(fs::read(f.path()).unwrap(), journal);
        }
        // Only a confirmed replacement permits evidence at the same clock and
        // equal floor. Even a subsequent equal-floor read must call the writer.
        assert_eq!(
            read(rusty_atomic_file::write_private),
            Ok(f.snapshot.clone())
        );
        assert_eq!(read(uncertain), Err("durable_floor_commit_uncertain"));
        assert_eq!(
            read(rusty_atomic_file::write_private),
            Ok(f.snapshot.clone())
        );
    }

    #[test]
    fn durable_floor_lost_ack_preserves_prefix_and_epoch_across_restart() {
        let f = Fixture::new();
        let mut model = f.open(f.floor(), true).unwrap();
        let empty_backup = fs::read(f.path()).unwrap();
        f.apply(&mut model, f.gesture()).unwrap();
        let current = fs::read(f.path()).unwrap();
        drop(model);
        let floor_path = f.dir.join("retained-floor.json");
        rusty_atomic_file::write_private(&floor_path, &serde_json::to_vec(&f.floor()).unwrap())
            .unwrap();
        assert_eq!(
            read_with_floor_commit(
                &f.path(),
                &f.key,
                f.policy(),
                &floor_path,
                &f.operation(),
                &f.coverage(),
                200,
                |path, bytes| {
                    rusty_atomic_file::write_private(path, bytes)?;
                    Err(std::io::Error::other("disposable lost acknowledgement"))
                }
            ),
            Err("durable_floor_commit_uncertain")
        );
        let committed = fs::read(&floor_path).unwrap();
        let floor: Floor = serde_json::from_slice(&committed).unwrap();
        assert_eq!(floor.sequence, 1);
        assert_eq!(floor.epoch, f.floor().epoch);
        let read = || {
            read_with_durable_floor(
                &f.path(),
                &f.key,
                f.policy(),
                &floor_path,
                &f.operation(),
                &f.coverage(),
                201,
            )
        };
        rusty_atomic_file::write_private(&f.path(), &empty_backup).unwrap();
        assert!(
            read().is_err(),
            "older backup remains below the acknowledged-or-not floor"
        );
        assert_eq!(fs::read(&floor_path).unwrap(), committed);
        let mut old_epoch: Signed<State> = serde_json::from_slice(&current).unwrap();
        old_epoch.body.epoch = Uuid::from_u128(1);
        rusty_atomic_file::write_private(
            &f.path(),
            &serde_json::to_vec(&sign(&f.key, old_epoch.body).unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(read(), Err("journal_policy_or_epoch_changed"));
        assert_eq!(fs::read(&floor_path).unwrap(), committed);
        rusty_atomic_file::write_private(&f.path(), &current).unwrap();
        assert_eq!(read().unwrap(), f.snapshot);
    }
}
