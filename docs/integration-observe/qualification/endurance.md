# Offline ledger endurance

Home: this path on main after integration. Follow-up to draft #2419. No producer,
observation, polling cadence, queue or production caller is enabled.

The existing adapter/checkpoint/SQLite ledger now retains up to **512** distinct
capture tickets per continuously tracked PR, enough for 504 fresh samples at a
hypothetical 20-minute cadence over seven days. Only the bounded ticket capacity
changes. There is no eviction, compaction, new storage service or ledger, schema
migration, deduplication reset, authority-floor reset or scheduler change. Existing
128-entry checkpoints can continue in place. Capture 513 still fails closed before
source reads or retained-file changes. Duplicate tickets remain historical and
never refresh revocation coverage or observation time.

The actual qualification entry-point endurance control performs 504 distinct
captures with explicit timestamps 20 minutes apart and nonempty fresh source
receipts, using disposable private stores and fake read ports only. It restarts
before commit and after lost acknowledgement, then reconciles the exact pending
delivery with no second read. Selected duplicates produce the identical report.
After the first synthetic positive, revoked/expired authority stays blocked while
new captures continue to be retained. The test preserves Board/owner floors,
refuses a final clock rollback without file changes and refuses a changed-profile
cached delivery. The separate 512-ticket boundary control fills the entire limit,
refuses ticket 513 and demonstrates an expired duplicate at capacity is not fresh.

```sh
PYTHONPATH=.github/scripts python3 -m unittest \
  test_integration_qualification.QualificationTests.test_504_fresh_captures_across_seven_day_sampling_window \
  test_integration_qualification.QualificationTests.test_checkpoint_capture_boundary_and_duplicate_is_not_fresh -v
```

This proves local ledger capacity/recovery, including denied captures; it does not
prove 504 admissible operations or real seven-day operation. Authenticated Board,
owner and producer transport, canonical authority journal capacity/lifetimes,
independently retained floors, current revocation freshness, retention backups and
production isolation still need their own qualification. The existing owner
model's bounds are not increased or bypassed. There is no live cohort or clock
service, no store deletion to evade retention and no change to any actual cadence.
