# P4 offline advisory composition

Home: `docs/integration-observe/p4/README.md` on main after integration.
Tracking: Mill Board #1824. P4 implementation was approved in the card's existing
December 15, 2026 approval comment. P3 remains blocked.

The branch starts at `5388f8b85dd73d398734b2f927419729d9cb942d`.
Prerequisites are merged and are ancestors of that base:
[P1A #2407](https://github.com/Rusty-Mill/rusty_mill/pull/2407),
[P1B #2414](https://github.com/Rusty-Mill/rusty_mill/pull/2414), and
[P2 #2413](https://github.com/Rusty-Mill/rusty_mill/pull/2413).
Their source-only activation limits still apply.

## What the report means

`integration_advisory.py` is an offline entry point with fake exchanges only.
It composes the existing #2318 service adapter, #2281 evaluator, #2295 durable
shadow ledger, and existing material-evidence/report projections. There is no
second admission policy, separate database schema or replacement ledger. P1A
Board projection validation, P1B canonical lifecycle verification and P2
tested-checkout verification are reused without changing their contracts.

Each row identifies the PR, exact source head, tested base, stage and any scoped
group SHA. It includes the immutable receipt/snapshot/observation/policy/context
hashes, original evidence with its observation/expiry times, the existing material
projection's currency, review, CI run/attempt, authorization reference, holds,
blockers and dependency required/merged heads. Evaluator reasons, adapter gaps
and ledger integrity holds retain their original wording.

The single `next_action` translates an existing receipt for human consumption:

- A positive existing ledger receipt becomes `evidence supports human review`.
- A failed receipt with adapter gaps or noncurrent evidence in the existing
  material projection becomes `evidence missing/stale`.
- Other failed receipts become `blocked`.

These labels do not authorize any operation or claim automated queue eligibility.
Missing/stale can coexist with known blocking facts; all reasons remain visible.
No reason is removed or converted into another policy decision.

`owner_declaration: captured` and revocation coverage refer to the original
successful adapter capture. They are historical descriptions, not renewed grants;
the authorization's scope, expiry and material currency remain explicit. Revoked,
partial or unavailable lifecycle evidence is rejected by the existing P1B
boundary and becomes UNKNOWN with source gaps. The adapter intentionally erases
partially collected facts after a failed capture; the report preserves those
unknowns rather than upgrading unchecked raw JSON into evidence. It cannot
distinguish a revoked grant from an unavailable canonical lifecycle read when
that boundary exposes only an unavailable error.

Queue-entry attribution and protected-group attribution are separate UNKNOWN
fields. The existing persisted snapshot has no native queue-entry id or protected
group attribution record. Even a scoped group SHA cannot supply either join.
The runner follows the existing one-PR/configuration-per-disposable-ledger scope;
there is no new cross-PR dependency graph or aggregation authority.

## Reproduce offline

From the repository root with Python's standard library on Linux:

```sh
python3 .github/scripts/integration_advisory.py \
  --sealed-fixture docs/integration-observe/p4 \
  --db /tmp/p4-example.db --at 200 --output /tmp/p4-example.json
python3 docs/integration-observe/p4/reproduce.py --output /tmp/p4-results.json
cmp docs/integration-observe/p4/results.json /tmp/p4-results.json
python3 -m unittest discover -s .github/scripts -p 'test_integration_advisory.py' -v
python3 -m unittest discover -s .github/scripts -p 'test_*.py' -q
sha256sum -c docs/integration-observe/p4/SHA256SUMS
python3 .github/scripts/changes.py check
```

Use a fresh `/tmp/p4-example.db` path for an independent run; repeating the same
command exercises cached duplicate delivery. At `--at 300`, the persisted facts
are re-evaluated as stale without refreshing evidence. An existing ledger needs
its matching `.observer.json` checkpoint. These are disposable fixture stores,
not a production data recovery procedure.

`capture.json` contains raw synthetic provider replies, the actual P1A model's
shared synthetic projection and a P2 fake tested-checkout archive. `owner.json`
is the unchanged P1B shared synthetic projection. The fixed fake-only wiring
injects P1B's existing verifier with a synthetic current-read port. No JSON field
can select a live port, principal, callable or verifier implementation. The input
seal detects altered/missing files and duplicate JSON keys; it supplies no
authentication. Its digest binds the existing adapter's capture fingerprint,
so changed same-id delivery is reconciled by the existing ledger's conflict path.

Each input is opened once as a regular file and read with a hard byte limit;
the exact bytes hashed are decoded with the existing duplicate-key/nonfinite
JSON checks. Before any local store write, the runner rejects output paths that
collide with the seal, either input, database, checkpoint, lock, checkpoint
temporary file or SQLite journal/WAL/SHM sidecars. The database and its derived
paths cannot alias a sealed input. Preflight checks resolved paths and existing
inode identity, including hard links, symlinks and linked parent directories;
SQLite sidecars at a symlinked database's resolved name are also covered. It
does not lock the filesystem namespace against concurrent external renames.
Ordinary output files and their aliases retain the previous overwrite behavior.
Disposable CLI regressions compare file inventories, bytes, inode identity and
modification times before/after refusal, for fresh and populated ledgers.

`results.json` includes one full readout and 16 reproduction cases: complete
evidence; draft; revoked grant; missing revocation coverage; partial Board;
wrong head; wrong tested parents; unmerged/wrong-head dependency; partial threads;
wrong base; author review; hold; stale restart; crash before commit; and committed
delivery with lost acknowledgment. Each case uses the actual CLI and compares
duplicate output. Independent fresh-ledger output and both crash recoveries must
match the complete report exactly. Case hashes bind the complete reports even
when the summary omits repeated evidence. These are deterministic controls, not
blind labels or a live observation cohort.

## Limits and review

No workflow, queue automation, CI gate, Rust public API, source contract or
dependency changes. The only new entry point is the local offline Python CLI.
There are no network clients, credentials, action/dispatch ports, controller
writes, production verifier wiring, deployment, permission changes, webhook
activation, polling, enqueueing or writer qualification. Existing ledger writes
are confined to the explicitly supplied disposable local database/checkpoint.

No live observation was performed. A later owner decision must specify exact
evidence, independent blind labels, pause/stop controls and at least 30 materially
distinct live cases. Native correlation, live private authentication, artifact
producer execution, retention, Windows execution and operational benefit remain
unverified here. This draft requires independent review of its exact head,
required CI and normal protected integration review; it must not be merged,
enqueued or have checks waived by this task.
