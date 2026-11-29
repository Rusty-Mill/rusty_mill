# #1646 Paste-ready prompt for Nano: the end-to-end approval

Status: 2026-11-29, ready once this PR is merged and `1645-expose-inbox.sh` has passed. Authority: D253 (a separate $0 seeded run in `/srv/lel/bbp`), D269 (reuse of the #1092 fixture flow and `1166-seed-inbox.sh`, unchanged), D35 (Approve on an irreversible claim accepts it and adds no budget). No model is called ($0). Nothing acts on the accepted claim: A2 says "Proposed action, not run", and no agent works `lel-1646-e2e`.

## Before you start (Nano)
- `1645-expose-inbox.sh` passed and the **LEL inbox** connector is added in claude.ai.
- `/opt/lel/current` is built from this checkout, and the toy tree from `1166-smoke-run.sh` is in `/srv/lel/toy`.
- The script uses the connector's own `lel-inbox` credential from #1645, never the bootstrap admin token: start each command below with `MB_TOKEN=$(sudo cat /var/lib/mill-board/settings/lel-inbox.token)`.

## Run (on BaileyAi as baileyrd)
1. **Seed:** `MB_TOKEN=$(sudo cat /var/lib/mill-board/settings/lel-inbox.token) bash docs/projects/let-em-loose/1646-e2e-run.sh`
   It opens task `lel-1646-e2e` from the toy intent, assigns the toy roster, seeds A2 (it escalates "Irreversible"), adds a card on the inbox board and links it, and prints the inbox row. A rerun picks up where it stopped (`/var/lib/lel-deploy/1646-e2e.json`).
2. **Approve, from claude.ai** (phone or desktop, no SSH): ask Claude to run `inbox_list` on the LEL inbox connector, then `inbox_act` on the `lel-1646-e2e` row with action `approve`: first with `dry_run: true`, then the same `rev` for real. If it answers `stale_rev`, re-read the list and start again; never resend.
3. **Check:** `MB_TOKEN=$(sudo cat /var/lib/mill-board/settings/lel-inbox.token) bash docs/projects/let-em-loose/1646-e2e-run.sh --check`
   Read-only, it writes nothing (not even its marker): the board and `bbp inbox` show nothing open for the task, and `bbp why --claim` shows A2's last step as a BBP Human accept with its budget unchanged. It prints `READ-BACK OK` and says what it cannot see: BBP records only that the task's human principal accepted, not who or through which client.
4. **Evidence of the path:** add the link to the claude.ai conversation from step 2 (the `inbox_act` dry run and the approve at the same `rev`) to the card `--check` names.

## Done when
Both halves together meet #1642's acceptance (one run from intent through BBP claims and the board to a decision in the inbox that you approved, reachable without SSH): `--check` prints `READ-BACK OK` (the decision landed as a human accept, nothing left open), and the card holds the claude.ai conversation link (you approved it there, without SSH). Neither alone is enough.
