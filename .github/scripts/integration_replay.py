"""Phase 1 deterministic, file-only integration simulation; never contacts a forge.

Inputs are attributed assertions, not authenticated permissions. The policy and
all snapshots must be supplied locally. No live adapter or retry scheduler exists.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sqlite3
from dataclasses import asdict, dataclass, fields
from pathlib import Path
from typing import Any

VERSION = 4
SHA = re.compile(r"[0-9a-f]{40}")
ORIGINS = {"public", "owner_supplied", "synthetic", "inferred", "unknown"}


def canonical(value: Any) -> str:
    """Stable JSON used for input fingerprints and immutable operation identity."""
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False)


def digest(value: Any) -> str:
    return hashlib.sha256(canonical(value).encode()).hexdigest()


def record(cls: type, raw: Any) -> Any:
    """Reject missing and extra fields at the file boundary."""
    if not isinstance(raw, dict) or set(raw) != {f.name for f in fields(cls)}:
        raise ValueError(f"invalid {cls.__name__} fields")
    return cls(**raw)


def integer(value: Any) -> bool:
    return type(value) is int and value >= 0


@dataclass(frozen=True)
class Identity:
    """Immutable operation target. Mutable queue refs and run attempts are not keys."""
    stage: str
    repo: str
    pr: int
    head: str
    base: str
    group: str
    group_base: str
    parents: list[str]

    def valid(self) -> bool:
        source_valid = (isinstance(self.repo, str) and bool(re.fullmatch(r"[\w.-]+/[\w.-]+", self.repo))
                        and integer(self.pr) and self.pr > 0
                        and all(isinstance(x, str) and SHA.fullmatch(x) for x in [self.head, self.base])
                        and self.head != self.base)
        if not source_valid:
            return False
        if self.stage == "pre_enqueue":
            return self.group == "" and self.group_base == "" and self.parents == []
        return (self.stage == "queued_finality" and isinstance(self.group, str)
                and bool(SHA.fullmatch(self.group)) and isinstance(self.group_base, str)
                and bool(SHA.fullmatch(self.group_base)) and self.parents == [self.group_base, self.head]
                and len({self.head, self.group_base, self.group}) == 3)

    @property
    def pre_enqueue_key(self) -> str:
        """Link a group incarnation to its distinct source-head enqueue intent."""
        return Identity("pre_enqueue", self.repo, self.pr, self.head, self.base, "", "", []).key

    @property
    def key(self) -> str:
        return digest(asdict(self))


@dataclass(frozen=True)
class Evidence:
    """Origin and scope stay separate from the asserted value."""
    origin: str
    source: str
    observed_at: int
    expires_at: int
    scope: dict[str, Any]

    def current(self, identity: Identity, now: int, synthetic: bool) -> bool:
        origins = {"public", "owner_supplied"} | ({"synthetic"} if synthetic else set())
        return (self.origin in origins and isinstance(self.source, str) and bool(self.source.strip())
                and integer(self.observed_at) and integer(self.expires_at)
                and self.observed_at <= now < self.expires_at
                and self.scope == asdict(identity))


@dataclass(frozen=True)
class Attestation:
    actor: str | None
    approved: bool | None
    evidence: Evidence


@dataclass(frozen=True)
class Check:
    repo: str | None
    workflow: str | None
    name: str | None
    app: str | None
    event: str | None
    head: str | None
    base: str | None
    run_id: int | None
    attempt: int | None
    conclusion: str | None
    evidence: Evidence

    @property
    def run_binding(self) -> tuple[str | None, ...]:
        """A GitHub run keeps this identity across attempts and stages."""
        return (self.repo, self.workflow, self.event, self.head, self.base, self.app)


@dataclass(frozen=True)
class Dependency:
    pr: int
    required_head: str
    merged_head: str | None
    evidence: Evidence


@dataclass(frozen=True)
class Snapshot:
    identity: Identity
    revision: int
    open: bool | None
    draft: bool | None
    conflicted: bool | None
    author: str | None
    controller: str | None
    holds: list[str] | None
    blockers: list[str] | None
    state_evidence: Evidence
    review: Attestation
    authorization: Attestation
    checks: list[Check]
    dependencies: list[Dependency] | None
    intent_link: IntentLink | None


@dataclass(frozen=True)
class IntentLink:
    """Attributable receipt linking finality to the original fully evidenced intent."""
    key: str
    decided_at: int
    intent: Snapshot
    evidence: Evidence
    base_advance: Attestation


@dataclass(frozen=True)
class Policy:
    repo: str
    reviewers: list[str]
    authorizers: list[str]
    synthetic: bool


@dataclass(frozen=True)
class Decision:
    eligible: bool
    reasons: tuple[str, ...]


def review_authoritative(s: Snapshot, policy: Policy, now: int) -> bool:
    """Authority predicate shared by approval eligibility and denial classification."""
    r = s.review
    return (isinstance(r.actor, str) and r.actor in policy.reviewers
            and r.actor not in [s.author, s.controller]
            and r.evidence.current(s.identity, now, policy.synthetic))


def authorization_authoritative(s: Snapshot, policy: Policy, now: int) -> bool:
    """Trusted issuer/origin/scope/time, shared by approval and denial handling."""
    return attestation_authoritative(s.authorization, s.identity, policy, now)


def attestation_authoritative(a: Attestation, identity: Identity, policy: Policy, now: int) -> bool:
    """Explicit owner/policy authority for exactly this immutable scope."""
    return (isinstance(a.actor, str) and a.actor in policy.authorizers
            and a.evidence.origin != "public"
            and a.evidence.current(identity, now, policy.synthetic))


def check_matches(c: Check, target: Identity, policy: Policy, now: int, green: bool = True) -> bool:
    """Validate immutable required-check provenance; status is optional for run binding."""
    expected = {"pull_request": target.head}
    if target.stage == "queued_finality":
        expected["merge_group"] = target.group
    return (c.event in expected and c.repo == target.repo
            and c.workflow == ".github/workflows/ci.yml" and c.name == "required-gate"
            and c.app == "github-actions" and c.head == expected[c.event]
            and c.base == (target.group_base if c.event == "merge_group" else target.base)
            and integer(c.run_id) and c.run_id > 0 and integer(c.attempt) and c.attempt > 0
            and (not green or c.conclusion == "success")
            and c.evidence.current(target, now, policy.synthetic))


def intent_link_bound(s: Snapshot, policy: Policy, now: int) -> bool:
    """Check attributable original scope and receipt time before using embedded facts."""
    link = s.intent_link
    if s.identity.stage != "queued_finality" or link is None:
        return False
    original = link.intent
    return (original.identity.stage == "pre_enqueue" and original.intent_link is None
            and original.identity.valid() and original.identity.repo == policy.repo
            and link.key == original.identity.key == s.identity.pre_enqueue_key
            and integer(link.decided_at) and integer(link.evidence.observed_at)
            and link.decided_at <= link.evidence.observed_at <= now
            and link.evidence.current(s.identity, now, policy.synthetic))


def verified_checks(s: Snapshot, policy: Policy, now: int) -> list[Check]:
    """One provenance path for direct and verified original-intent check bindings.

    Original checks are evaluated at their original decision time, never refreshed
    to the finality time. Unbound or ineligible receipts contribute no authority.
    This accepts local attributed assertions; it is not a live authenticator.
    """
    if not s.identity.valid() or s.identity.repo != policy.repo:
        return []
    checks = [c for c in s.checks if check_matches(c, s.identity, policy, now, green=False)]
    if intent_link_bound(s, policy, now):
        link = s.intent_link
        if evaluate(link.intent, policy, link.decided_at).eligible:
            checks.extend(verified_checks(link.intent, policy, link.decided_at))
    return checks


def evaluate(s: Snapshot, policy: Policy, now: int,
             known_runs: dict[int, tuple[str | None, ...]] | None = None) -> Decision:
    """One pure fail-closed policy evaluator, shared by every replay path."""
    reasons: list[str] = []
    target = s.identity
    current = lambda e: e.current(target, now, policy.synthetic)
    if not target.valid() or target.repo != policy.repo:
        reasons.append("identity_or_parent_provenance")
    if not integer(s.revision) or s.revision < 1:
        reasons.append("unknown_revision")
    if not current(s.state_evidence):
        reasons.append("state_provenance")
    if s.open is not True or s.draft is not False or s.conflicted is not False:
        reasons.append("closed_draft_conflicted_or_unknown")
    if not isinstance(s.author, str) or not s.author or not isinstance(s.controller, str) or not s.controller:
        reasons.append("unknown_principals")
    if s.holds != [] or s.blockers != []:
        reasons.append("hold_blocker_or_unknown")
    if s.review.approved is not True or not review_authoritative(s, policy, now):
        reasons.append("independent_current_head_review")
    if s.authorization.approved is not True or not authorization_authoritative(s, policy, now):
        reasons.append("current_trusted_authorization")
    if s.dependencies is None or any(
            not integer(d.pr) or d.pr < 1 or d.pr == target.pr
            or not isinstance(d.required_head, str) or not SHA.fullmatch(d.required_head)
            or d.required_head != d.merged_head or not current(d.evidence)
            for d in s.dependencies):
        reasons.append("dependency_unsatisfied_or_unknown")
    if target.stage == "pre_enqueue" and s.intent_link is not None:
        reasons.append("pre_enqueue_link_unexpected")
    if target.stage == "queued_finality":
        link = s.intent_link
        if link is None:
            reasons.append("original_intent_link_missing")
        else:
            original = link.intent
            bound = intent_link_bound(s, policy, now)
            if not bound:
                reasons.append("original_intent_link_mismatch_or_provenance")
            elif not evaluate(original, policy, link.decided_at, known_runs).eligible:
                reasons.append("original_intent_not_eligible")
        if target.group_base != target.base and (link is None or link.base_advance.approved is not True
                or not attestation_authoritative(link.base_advance, target, policy, now)):
            reasons.append("base_advance_authorization_required")
    # Pre-enqueue cannot depend on a group that does not exist yet. Finality
    # independently requires the exact protected group; PR CI cannot stand in.
    required_events = {"pull_request"}
    if target.stage == "queued_finality":
        required_events.add("merge_group")
    for event in sorted(required_events):
        checks = [c for c in s.checks if c.event == event]
        if len(checks) != 1 or not all(check_matches(c, target, policy, now) for c in checks):
            reasons.append(f"{event}_required_ci_provenance")
    if any(c.event not in required_events for c in s.checks):
        reasons.append("stage_incompatible_ci_event")
    runs = dict(known_runs or {})
    for c in verified_checks(s, policy, now):
        if c.run_id in runs and runs[c.run_id] != c.run_binding:
            if "ci_run_identity_reuse" not in reasons:
                reasons.append("ci_run_identity_reuse")
        runs[c.run_id] = c.run_binding
    return Decision(not reasons, tuple(reasons))


def evidence(raw: Any) -> Evidence:
    e = record(Evidence, raw)
    if not isinstance(e.origin, str) or e.origin not in ORIGINS or not isinstance(e.scope, dict):
        raise ValueError("invalid evidence origin/scope")
    return e


def snapshot(raw: Any) -> Snapshot:
    s = record(Snapshot, raw)
    def attestation(a: Any) -> Attestation:
        a = record(Attestation, a)
        return Attestation(a.actor, a.approved, evidence(a.evidence))
    if not isinstance(s.checks, list) or (s.dependencies is not None and not isinstance(s.dependencies, list)):
        raise ValueError("invalid checks/dependencies")
    checks = [record(Check, c) for c in s.checks]
    deps = None if s.dependencies is None else [record(Dependency, d) for d in s.dependencies]
    link = None
    if s.intent_link is not None:
        raw_link = record(IntentLink, s.intent_link)
        if not isinstance(raw_link.intent, dict) or raw_link.intent.get("intent_link") is not None:
            raise ValueError("original intent receipt must be flat")
        link = IntentLink(raw_link.key, raw_link.decided_at, snapshot(raw_link.intent),
                          evidence(raw_link.evidence), attestation(raw_link.base_advance))
    return Snapshot(record(Identity, s.identity), s.revision, s.open, s.draft, s.conflicted,
                    s.author, s.controller, s.holds, s.blockers, evidence(s.state_evidence),
                    attestation(s.review), attestation(s.authorization),
                    [Check(**{**asdict(c), "evidence": evidence(c.evidence)}) for c in checks],
                    None if deps is None else [Dependency(d.pr, d.required_head, d.merged_head,
                                                         evidence(d.evidence)) for d in deps], link)


class Ledger:
    """Disposable SQLite adapter: inbox, snapshot, decision and intent commit together.

    Based on Mill Board's BEGIN IMMEDIATE + revision-guarded event/state commit.
    A lost acknowledgement leaves the SAME intent unknown until a receipt arrives.
    """
    def __init__(self, path: Path, policy: Policy, now: int):
        self.db = sqlite3.connect(path, isolation_level=None)
        self.policy, self.now = policy, now
        existing = self.db.execute("SELECT name FROM sqlite_master WHERE type='table'").fetchall()
        if existing and ("replay_meta",) not in existing:
            self.db.close()
            raise ValueError("refusing non-replay database")
        binding = canonical({"version": VERSION, "policy": asdict(policy), "now": now})
        if existing:
            if {name for (name,) in existing} != {"replay_meta", "inbox", "snapshots", "operations", "receipts", "ci_runs"}:
                self.db.close()
                raise ValueError("refusing unexpected replay schema")
            stored = self.db.execute("SELECT binding FROM replay_meta").fetchall()
            if stored != [(binding,)]:
                self.db.close()
                raise ValueError("database policy/time/version mismatch")
        self.db.executescript("""
            BEGIN IMMEDIATE;
            CREATE TABLE IF NOT EXISTS replay_meta (binding TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS inbox (id TEXT PRIMARY KEY, payload TEXT NOT NULL, result TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS snapshots (repo TEXT, pr INTEGER, revision INTEGER, payload TEXT,
                PRIMARY KEY(repo, pr));
            CREATE TABLE IF NOT EXISTS ci_runs (run_id INTEGER PRIMARY KEY, binding TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS receipts (key TEXT PRIMARY KEY, state TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS operations (key TEXT PRIMARY KEY, identity TEXT NOT NULL,
                state TEXT NOT NULL, decision TEXT NOT NULL, eligible INTEGER NOT NULL);
        """)
        stored = self.db.execute("SELECT binding FROM replay_meta").fetchall()
        if not stored:
            self.db.execute("INSERT INTO replay_meta VALUES (?)", (binding,))
        elif stored != [(binding,)]:
            self.db.close()
            raise ValueError("database policy/time/version mismatch")
        self.db.execute("COMMIT")

    def apply(self, event: dict[str, Any], crash: str | None = None) -> dict[str, Any]:
        """Atomically apply a normalized event; conflicting duplicate IDs are errors."""
        if set(event) != {"id", "kind", "data"} or not isinstance(event["id"], str) or not event["id"]:
            raise ValueError("invalid event envelope")
        payload = canonical(event)
        self.db.execute("BEGIN IMMEDIATE")
        try:
            previous = self.db.execute("SELECT payload,result FROM inbox WHERE id=?", (event["id"],)).fetchone()
            if previous:
                if previous[0] != payload:
                    raise ValueError("event id reused with different payload")
                self.db.execute("ROLLBACK")
                return json.loads(previous[1])
            result = self._transition(event)
            self.db.execute("INSERT INTO inbox VALUES (?,?,?)", (event["id"], payload, canonical(result)))
            if crash == "before_commit":
                os._exit(71)
            self.db.execute("COMMIT")
        except BaseException:
            self.db.execute("ROLLBACK")
            raise
        if crash == "after_commit":
            os._exit(72)
        return result

    def _transition(self, event: dict[str, Any]) -> dict[str, Any]:
        kind, data = event["kind"], event["data"]
        if kind == "snapshot":
            s = snapshot(data)
            if not s.identity.valid() or not integer(s.revision) or s.revision < 1:
                raise ValueError("invalid snapshot identity/revision")
            previous = self.db.execute("SELECT revision,payload FROM snapshots WHERE repo=? AND pr=?",
                                       (s.identity.repo, s.identity.pr)).fetchone()
            if previous and s.revision <= previous[0]:
                if s.revision == previous[0] and canonical(data) != previous[1]:
                    raise ValueError("conflicting snapshot revision")
                return {"status": "stale_or_duplicate", "eligible": False}
            known_runs = {run_id: tuple(json.loads(binding)) for run_id, binding in
                          self.db.execute("SELECT run_id,binding FROM ci_runs")}
            decision = evaluate(s, self.policy, self.now, known_runs)
            # Never overwrite a known run's immutable provenance. Even a failed
            # but attributable check binds its run; unknown claims do not bind.
            if "ci_run_identity_reuse" not in decision.reasons:
                for check in verified_checks(s, self.policy, self.now):
                    self.db.execute("INSERT OR IGNORE INTO ci_runs VALUES (?,?)",
                                    (check.run_id, canonical(check.run_binding)))
            self.db.execute("INSERT OR REPLACE INTO snapshots VALUES (?,?,?,?)",
                            (s.identity.repo, s.identity.pr, s.revision, canonical(data)))
            # Re-check current intent eligibility without rewriting its durable outcome.
            for key, raw_identity in self.db.execute("SELECT key,identity FROM operations").fetchall():
                old_identity = json.loads(raw_identity)
                if (old_identity["repo"], old_identity["pr"]) == (s.identity.repo, s.identity.pr):
                    self.db.execute("UPDATE operations SET eligible=0 WHERE key=?", (key,))
            if decision.eligible:
                receipt = self.db.execute("SELECT state FROM receipts WHERE key=?", (s.identity.key,)).fetchone()
                state = receipt[0] if receipt else "pending"
                self.db.execute("INSERT OR IGNORE INTO operations VALUES (?,?,?,?,?)",
                                (s.identity.key, canonical(asdict(s.identity)), state, canonical(asdict(decision)), 1))
                self.db.execute("UPDATE operations SET eligible=1 WHERE key=?", (s.identity.key,))
            return {"status": "evaluated", "eligible": decision.eligible,
                    "reasons": list(decision.reasons), "key": s.identity.key}
        if kind == "receipt":
            if not isinstance(data, dict) or set(data) != {"identity", "outcome"}:
                raise ValueError("invalid receipt")
            target = record(Identity, data["identity"])
            outcome = data["outcome"]
            if not target.valid() or outcome not in {"unknown", "acknowledged", "failed", "removed"}:
                raise ValueError("invalid receipt target/outcome")
            old = self.db.execute("SELECT state FROM receipts WHERE key=?", (target.key,)).fetchone()
            # Retain an early receipt for reconciliation when its snapshot arrives.
            # Terminal evidence cannot be undone by a late acknowledgement.
            state = old[0] if old and (old[0] in {"failed", "removed"} or (outcome == "unknown" and old[0] != "pending")) else outcome
            self.db.execute("INSERT OR REPLACE INTO receipts VALUES (?,?)", (target.key, state))
            operation = self.db.execute("SELECT state FROM operations WHERE key=?", (target.key,)).fetchone()
            if not operation:
                return {"status": "unmatched_receipt", "eligible": False, "key": target.key}
            self.db.execute("UPDATE operations SET state=? WHERE key=?", (state, target.key))
            return {"status": state, "eligible": False, "key": target.key}
        raise ValueError("unknown event kind")

    def operations(self) -> list[dict[str, Any]]:
        return [{"key": k, "identity": json.loads(i), "pre_enqueue_key": record(Identity, json.loads(i)).pre_enqueue_key, "state": s, "currently_eligible": bool(e), "simulated_actionable": bool(e) and s == "pending"} for k, i, s, e in
                self.db.execute("SELECT key,identity,state,eligible FROM operations ORDER BY key")]


def replay(document: dict[str, Any], db: Path, crash: str | None = None) -> dict[str, Any]:
    """Replay a file. Historical rows are reported separately and never become permissions."""
    if set(document) != {"version", "now", "policy", "events", "historical"} or document["version"] != VERSION:
        raise ValueError("unsupported replay document")
    policy = record(Policy, document["policy"])
    if (not integer(document["now"]) or type(policy.synthetic) is not bool
            or not isinstance(policy.repo, str) or not isinstance(policy.reviewers, list)
            or not isinstance(policy.authorizers, list)
            or not all(isinstance(a, str) and a for a in policy.reviewers + policy.authorizers)
            or not isinstance(document["events"], list) or not isinstance(document["historical"], list)):
        raise ValueError("invalid policy/time/events/history")
    # Contradictory attributable historical run bindings invalidate every
    # affected row, independent of the row order in the replay file.
    runs: dict[int, tuple[str | None, ...]] = {}
    historic_policy = Policy(policy.repo, policy.reviewers, policy.authorizers, False)
    for row in document["historical"]:
        if row.get("snapshot") is None:
            continue
        supplied = snapshot(row["snapshot"])
        for check in verified_checks(supplied, historic_policy, row["at"]):
            old = runs.get(check.run_id)
            runs[check.run_id] = check.run_binding if old is None or old == check.run_binding else ()
    history = [historical(row, policy, runs) for row in document["historical"]]
    ledger = Ledger(db, policy, document["now"])
    try:
        results = [ledger.apply(e, crash) for e in document["events"]]
        return {"version": VERSION, "simulated_only": True, "input_sha256": digest(document),
                "results": results, "operations": ledger.operations(),
                "historical": history}
    finally:
        ledger.db.close()


def unknown_snapshot(repo: str, pr: int, stage: str = "queued_finality") -> Snapshot:
    """Missing facts stay missing; observed historical operations supply no permissions."""
    identity = Identity(stage, repo, pr, "", "", "", "", [])
    e = Evidence("unknown", "missing", 0, 0, asdict(identity))
    a = Attestation(None, None, e)
    return Snapshot(identity, 1, None, None, None, None, None, None, None, e, a, a, [], None, None)


def historical(row: dict[str, Any], policy: Policy,
               known_runs: dict[int, tuple[str | None, ...]] | None = None) -> dict[str, Any]:
    """Classify every historical operation against the same evaluator, with gaps explicit."""
    if (set(row) != {"repo", "pr", "at", "operation", "source", "snapshot"}
            or row["repo"] != policy.repo or not integer(row["pr"]) or row["pr"] < 1
            or not integer(row["at"]) or row["operation"] not in {"enqueue", "remove", "merge", "close", "create"}
            or not isinstance(row["source"], str) or not row["source"]):
        raise ValueError("invalid historical row")
    stage = "pre_enqueue" if row["operation"] in {"enqueue", "create"} else "queued_finality"
    s = unknown_snapshot(row["repo"], row["pr"], stage) if row["snapshot"] is None else snapshot(row["snapshot"])
    if s.identity.stage != stage:
        raise ValueError("historical snapshot stage mismatch")
    if (s.identity.repo, s.identity.pr) != (row["repo"], row["pr"]):
        raise ValueError("historical snapshot target mismatch")
    # Synthetic assertions cannot supply historical owner permissions.
    historic_policy = Policy(policy.repo, policy.reviewers, policy.authorizers, False)
    d = evaluate(s, historic_policy, row["at"], known_runs)
    observed_admission = row["operation"] in {"enqueue", "merge"}
    current = lambda e: e.current(s.identity, row["at"], False)
    # Only explicit, attributable denials establish a policy difference. Missing
    # or mis-scoped evidence is not an established historical policy violation.
    known_denial = (
        current(s.state_evidence) and (s.open is False or s.draft is True or s.conflicted is True
                                      or bool(s.holds) or bool(s.blockers))
        or review_authoritative(s, historic_policy, row["at"]) and s.review.approved is False
        or authorization_authoritative(s, historic_policy, row["at"]) and s.authorization.approved is False
        or s.intent_link is not None and s.identity.group_base != s.identity.base
        and s.intent_link.base_advance.approved is False
        and attestation_authoritative(s.intent_link.base_advance, s.identity, historic_policy, row["at"])
    )
    discrepancy = None
    if observed_admission and not d.eligible:
        discrepancy = "expected_policy_difference" if known_denial else "missing_provenance"
    return {**row, "stage": stage, "simulated_eligible": d.eligible, "reasons": list(d.reasons),
            "discrepancy": discrepancy}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    parser.add_argument("--db", required=True, type=Path, help="disposable replay database")
    parser.add_argument("--crash-at", choices=["before_commit", "after_commit"], help=argparse.SUPPRESS)
    parser.add_argument("--owner-observations", type=Path, help="local-only unbound owner observation file")
    parser.add_argument("--public-joins", type=Path, help="normalized read-only public join evidence file")
    args = parser.parse_args()
    try:
        document = json.loads(args.input.read_text())
        if bool(args.owner_observations) != bool(args.public_joins):
            raise ValueError("owner observations and public joins must be supplied together")
        if args.owner_observations:
            from integration_replay_join import join_owner_observations
            import tempfile

            with tempfile.TemporaryDirectory() as temp:
                before = replay(document, Path(temp) / "public-only.db")
            joined, reports = join_owner_observations(document, json.loads(args.owner_observations.read_text()),
                                                       json.loads(args.public_joins.read_text()))
            result = replay(joined, args.db, args.crash_at)
            result["supplement"] = {
                "public_only_input_sha256": before["input_sha256"], "rows": reports,
                "admissions_before": sum(r["simulated_eligible"] for r in before["historical"]),
                "admissions_after": sum(r["simulated_eligible"] for r in result["historical"]),
                "owner_observation_presence_before": 0, "owner_observation_presence_after": len(reports),
                "owner_immutable_scope_joins": sum(r["owner_immutable_scope_joined"] for r in reports),
            }
        else:
            result = replay(document, args.db, args.crash_at)
        print(canonical(result))
    except (ValueError, TypeError, KeyError, sqlite3.Error) as exc:
        parser.exit(2, f"replay rejected: {exc}\n")


if __name__ == "__main__":
    main()
