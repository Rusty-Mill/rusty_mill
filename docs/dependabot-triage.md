# Dependabot alert triage

Snapshot of the open Dependabot alerts on `main`, taken 2026-12-07 for Mill
Board card #23. Read-only: nothing here changes a dependency. Every bump in the
plan below waits for the owner's approval (working agreement).

## Summary

89 alerts are open (39 high, 38 medium, 12 low, no critical). The card's 105
included the seroval critical that Dependabot PR #680 fixed; the rest have
since moved through Dependabot PRs and new advisories.

| Group | Alerts | Where |
|---|---|---|
| Shipped and reachable | **0** | none |
| Shipped, not reachable | 4 | `rsa` (root `Cargo.lock`), `glib` x2 (root and Ai Env Manager GUI), `cookie` (Ai Env Manager GUI) |
| Not shipped: frozen Nexus | 82 | `crates/apps/nexus/` pnpm tree: 81 dev-only, 1 runtime (`katex` via mermaid) |
| Not shipped: CopilotKit demo | 3 | `crates/apps/rusty_tick/copilotkit-demo/` |

Nexus has been frozen since 2026-10-07 (`FROZEN.md`); it moved to `Rusty-Mill/rusty_nexus` on 2026-12-15, so these paths now live there: its
crates are outside the workspace, CI does not build it and nothing depends on
it. Nexus is 92% of the alert count and none of its alerts can reach a user.

## How each column was decided

- **Source.** `GET /repos/Rusty-Mill/rusty_mill/dependabot/alerts?state=open`.
- **Direct / transitive.** Dependabot leaves Cargo alerts as `unknown` and
  marks every pnpm alert `runtime`. So the chains were read from the
  lockfiles instead: the pnpm v9 `importers` and `snapshots` graph for Nexus,
  `package-lock.json` for the demo, and reverse edges in `Cargo.lock`.
- **Shipped / dev.** Shipped means built from a workspace or CI path into
  something we run or release. Frozen Nexus and the local demo are not
  shipped, whatever scope the lockfile gives them.
- **Reachable.** `yes` needs a call path from our code to the vulnerable
  function. `no` is stated with the reason. `unknown` means our code does not
  call it, but a dependency's internals were not audited.
- **In-range fix.** `yes` when the first patched version keeps the installed
  major (the minor for 0.x), so a lockfile refresh can reach it under caret
  ranges. `major` when it does not. This is a heuristic: a parent that pins an
  exact version still blocks a refresh. `no fix` when the advisory has no
  patched version.

## Bump plan (proposed, not applied)

Each item is one PR, needs owner approval first, and lists what it clears.

| # | Change | Clears | Kind | Recommendation |
|---|---|---|---|---|
| 1 | `cargo update -p cookie` in `crates/apps/ai_env_manager/gui` (0.18.2 to 0.18.3) | 1 (#313) | lockfile-only patch | **Do it.** Smallest, safest change in this list. |
| 2 | Drop the vendored `jsonwebtoken` 11 patch for upstream `jsonwebtoken` 12 (depends on `rsa ^0.10`), and move the three `rsa = "0.9"` dev-dependencies to 0.10 | 1 (#335), plus the `RUSTSEC-2023-0071` ignore in `deny.toml` | major | **Do it, as its own reviewed change.** First confirm 12 carries the `RUSTSEC-2026-0387` fix the vendor patch exists for (`vendor/README.md`). It also moves jsonwebtoken off `curve25519-dalek` 4.x (the `RUSTSEC-2026-0620` ignore). |
| 3 | `glib` 0.18 to 0.20 | 2 (#5, #299) | major, upstream-blocked | **Wait.** The Tauri in both lockfiles (2.11.5 root, 2.12.5 GUI) pulls gtk-rs 0.18 through wry and webkit2gtk; no in-range bump on our side moves it. Dismiss as tolerable risk, or leave open and re-check on each Tauri minor. |
| 4 | Frozen Nexus pnpm tree | 82 | 64 refresh, 15 major, 2 no fix, 1 template major | **Do not bump.** Dismiss the 82 as "not used" with a link to `FROZEN.md`, and re-open the question only on unfreeze. Retiring Nexus removes them for good, but that is a separate approved change (`FROZEN.md`, Retire). |
| 5 | CopilotKit demo | 3 | all need upstream CopilotKit releases | **Wait.** `zod` 3 to 4, `katex` 0.16 to 0.18 and `@hono/node-server` 1 to 2 are all pinned by `@copilotkit/*`; an `overrides` entry would fork their dependency graph for a local demo. Dismiss as tolerable risk, or pick them up with the next CopilotKit bump. |

What the Nexus refresh would and would not clear, should Nexus unfreeze:

- **A `pnpm update` inside caret ranges clears 64:** every `brace-expansion`
  (1.1.x, 2.1.x, 5.0.x) and `undici` (6.x, 7.x) alert.
- **15 need majors** along the wdio, eslint and test chain: `basic-ftp` 5 to
  6, `deepmerge-ts` 7 to 8, `glob` 8 and 10 to 14, `minimatch` 9 and 10 to 11,
  `serialize-javascript` 6 to 7, `happy-dom` 20 to 21, `esbuild` 0.27 to 0.28
  and `katex` 0.16 to 0.18. The template's `happy-dom ^20.9.0` (#234) is the
  same major.
- **2 have no fix:** `extract-zip` 2.0.1 (#85, #93), pulled by
  `@wdio/*` for browser-driver downloads.

### Not done here, on purpose

- No alert was dismissed. Dismissing changes GitHub state, so it waits for the
  owner, like a bump.
- No `.github/dependabot.yml` change. Nexus and the demo are not in its npm
  `directories`, so they get only security alerts, not update PRs. Leaving that
  as is keeps the alerts visible until they are dismissed.

### Drift found

- `deny.toml`'s `RUSTSEC-2023-0071` reason says "no patched release exists".
  `rsa` 0.10.0 is now the stable release and the advisory lists
  `patched = [">= 0.10.0"]`. Item 2 removes the ignore; until then the reason
  is stale.

## Per-alert table

Grouped as the card asks. Within each group, sorted by package, then severity.
Shipped and reachable is empty, so it has no table.

### Shipped, not reachable (4)

| # | Eco | Package | Sev | Direct / transitive | Shipped / dev | Reachable | Installed | Patched | In-range fix | Advisory |
|---|---|---|---|---|---|---|---|---|---|---|
| 313 | rust | `cookie` | medium | transitive (tauri-runtime) | shipped: ai-env-gui | no: needs private (encrypted) cookies in a process that forks; Tauri uses neither | 0.18.2 | 0.18.3 | yes | [GHSA-8wcq-xq25-7fhm](https://github.com/advisories/GHSA-8wcq-xq25-7fhm) |
| 299 | rust | `glib` | medium | transitive (tauri, gtk 0.18) | shipped, Linux builds: ai-env-gui | unknown: as #5 | 0.18.5 | 0.20.0 | major | [GHSA-wrw7-89jp-8q8g](https://github.com/advisories/GHSA-wrw7-89jp-8q8g) |
| 5 | rust | `glib` | medium | transitive (tauri, webkit2gtk, gtk 0.18) | shipped, Linux builds: sessionmgr-desktop, inventory-tauri | unknown: our code never calls glib `VariantStrIter`; GTK internals not audited | 0.18.5 | 0.20.0 | major | [GHSA-wrw7-89jp-8q8g](https://github.com/advisories/GHSA-wrw7-89jp-8q8g) |
| 335 | rust | `rsa` | medium | transitive (vendored jsonwebtoken); direct dev-dep in 3 crates | shipped: agentgateway, orch-token, rp-server, rusty_mcp_middleware | no: production code only verifies RS256 with public keys; private-key operations run only in tests | 0.9.10 | 0.10.0 | major | [GHSA-c38w-74pg-36hr](https://github.com/advisories/GHSA-c38w-74pg-36hr) |

### Not shipped: frozen Nexus (82)

All from `crates/apps/nexus/pnpm-lock.yaml` except #234, which is the plugin
scaffold template `crates/apps/nexus/crates/nexus-plugins/templates/script/package.json`.

| # | Eco | Package | Sev | Direct / transitive | Shipped / dev | Reachable | Installed | Patched | In-range fix | Advisory |
|---|---|---|---|---|---|---|---|---|---|---|
| 144 | npm | `basic-ftp` | high | transitive | dev: wdio e2e | no: frozen | 5.3.1 | 6.2.1 | major | [GHSA-c475-qrg2-pj4r](https://github.com/advisories/GHSA-c475-qrg2-pj4r) |
| 290 | npm | `basic-ftp` | medium | transitive | dev: wdio e2e | no: frozen | 5.3.1 | 6.2.3 | major | [GHSA-r4jh-29pc-gfqr](https://github.com/advisories/GHSA-r4jh-29pc-gfqr) |
| 289 | npm | `basic-ftp` | medium | transitive | dev: wdio e2e | no: frozen | 5.3.1 | 6.2.4 | major | [GHSA-5pm8-86m8-9m6r](https://github.com/advisories/GHSA-5pm8-86m8-9m6r) |
| 139 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 1.1.14 | 1.1.20 | yes | [GHSA-qhr7-859c-m2p7](https://github.com/advisories/GHSA-qhr7-859c-m2p7) |
| 138 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 2.1.0 | 2.1.6 | yes | [GHSA-qhr7-859c-m2p7](https://github.com/advisories/GHSA-qhr7-859c-m2p7) |
| 137 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 5.0.5 | 5.0.11 | yes | [GHSA-qhr7-859c-m2p7](https://github.com/advisories/GHSA-qhr7-859c-m2p7) |
| 136 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 1.1.14 | 1.1.19 | yes | [GHSA-6j4f-fj2g-mc7p](https://github.com/advisories/GHSA-6j4f-fj2g-mc7p) |
| 135 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 2.1.0 | 2.1.5 | yes | [GHSA-6j4f-fj2g-mc7p](https://github.com/advisories/GHSA-6j4f-fj2g-mc7p) |
| 134 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 5.0.5 | 5.0.10 | yes | [GHSA-6j4f-fj2g-mc7p](https://github.com/advisories/GHSA-6j4f-fj2g-mc7p) |
| 66 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 5.0.5 | 5.0.9 | yes | [GHSA-rgw5-rvv9-x895](https://github.com/advisories/GHSA-rgw5-rvv9-x895) |
| 65 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 2.1.0 | 2.1.4 | yes | [GHSA-rgw5-rvv9-x895](https://github.com/advisories/GHSA-rgw5-rvv9-x895) |
| 64 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 1.1.14 | 1.1.18 | yes | [GHSA-rgw5-rvv9-x895](https://github.com/advisories/GHSA-rgw5-rvv9-x895) |
| 63 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 1.1.14 | 1.1.17 | yes | [GHSA-mh99-v99m-4gvg](https://github.com/advisories/GHSA-mh99-v99m-4gvg) |
| 62 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 2.1.0 | 2.1.3 | yes | [GHSA-mh99-v99m-4gvg](https://github.com/advisories/GHSA-mh99-v99m-4gvg) |
| 61 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 5.0.5 | 5.0.8 | yes | [GHSA-mh99-v99m-4gvg](https://github.com/advisories/GHSA-mh99-v99m-4gvg) |
| 56 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 2.1.0 | 2.1.2 | yes | [GHSA-3jxr-9vmj-r5cp](https://github.com/advisories/GHSA-3jxr-9vmj-r5cp) |
| 55 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 1.1.14 | 1.1.16 | yes | [GHSA-3jxr-9vmj-r5cp](https://github.com/advisories/GHSA-3jxr-9vmj-r5cp) |
| 54 | npm | `brace-expansion` | high | transitive | dev: eslint, wdio | no: frozen | 5.0.5 | 5.0.7 | yes | [GHSA-3jxr-9vmj-r5cp](https://github.com/advisories/GHSA-3jxr-9vmj-r5cp) |
| 142 | npm | `brace-expansion` | medium | transitive | dev: eslint, wdio | no: frozen | 1.1.14 | 1.1.21 | yes | [GHSA-q2hr-2g5m-vwhr](https://github.com/advisories/GHSA-q2hr-2g5m-vwhr) |
| 141 | npm | `brace-expansion` | medium | transitive | dev: eslint, wdio | no: frozen | 2.1.0 | 2.1.7 | yes | [GHSA-q2hr-2g5m-vwhr](https://github.com/advisories/GHSA-q2hr-2g5m-vwhr) |
| 140 | npm | `brace-expansion` | medium | transitive | dev: eslint, wdio | no: frozen | 5.0.5 | 5.0.12 | yes | [GHSA-q2hr-2g5m-vwhr](https://github.com/advisories/GHSA-q2hr-2g5m-vwhr) |
| 25 | npm | `brace-expansion` | medium | transitive | dev: eslint, wdio | no: frozen | 5.0.5 | 5.0.6 | yes | [GHSA-jxxr-4gwj-5jf2](https://github.com/advisories/GHSA-jxxr-4gwj-5jf2) |
| 87 | npm | `deepmerge-ts` | high | transitive | dev: wdio e2e | no: frozen | 7.1.5 | 8.0.0 | major | [GHSA-ggr8-5vv4-36mx](https://github.com/advisories/GHSA-ggr8-5vv4-36mx) |
| 29 | npm | `esbuild` | low | transitive | dev: vite, tsx | no: frozen | 0.27.7 | 0.28.1 | major | [GHSA-g7r4-m6w7-qqqr](https://github.com/advisories/GHSA-g7r4-m6w7-qqqr) |
| 93 | npm | `extract-zip` | high | transitive | dev: wdio e2e | no: frozen | 2.0.1 | - | no fix | [GHSA-7pqw-9j4j-h8q3](https://github.com/advisories/GHSA-7pqw-9j4j-h8q3) |
| 85 | npm | `extract-zip` | high | transitive | dev: wdio e2e | no: frozen | 2.0.1 | - | no fix | [GHSA-jmr9-qjv8-65gv](https://github.com/advisories/GHSA-jmr9-qjv8-65gv) |
| 338 | npm | `glob` | medium | transitive | dev: wdio e2e | no: frozen | 8.1.0,10.5.0 | 14.0.6 | major | [GHSA-c6wh-w8c3-cv3g](https://github.com/advisories/GHSA-c6wh-w8c3-cv3g) |
| 312 | npm | `glob` | medium | transitive | dev: wdio e2e | no: frozen | 10.5.0 | 13.0.7 | major | [GHSA-3g3m-2fjr-6pw4](https://github.com/advisories/GHSA-3g3m-2fjr-6pw4) |
| 268 | npm | `happy-dom` | high | transitive | dev: tests (happy-dom) | no: frozen | 20.9.0 | 21.0.0 | major | [GHSA-c8p4-j97h-3vg8](https://github.com/advisories/GHSA-c8p4-j97h-3vg8) |
| 235 | npm | `happy-dom` | high | transitive | dev: tests (happy-dom) | no: frozen | 20.9.0 | 21.0.4 | major | [GHSA-834v-8h66-3h79](https://github.com/advisories/GHSA-834v-8h66-3h79) |
| 234 | npm | `happy-dom` | high | direct | dev: plugin template | no: frozen | ^20.9.0 (template) | 21.0.4 | major | [GHSA-834v-8h66-3h79](https://github.com/advisories/GHSA-834v-8h66-3h79) |
| 267 | npm | `happy-dom` | medium | transitive | dev: tests (happy-dom) | no: frozen | 20.9.0 | 20.14.6 | yes | [GHSA-5fpq-26gf-qwcr](https://github.com/advisories/GHSA-5fpq-26gf-qwcr) |
| 156 | npm | `katex` | low | transitive (mermaid) | runtime dep of the frozen shell, never built | no: frozen | 0.16.45 | 0.18.2 | major | [GHSA-238p-pmpm-9mq7](https://github.com/advisories/GHSA-238p-pmpm-9mq7) |
| 315 | npm | `minimatch` | medium | transitive | dev: eslint, wdio | no: frozen | 9.0.9,10.2.5 | 11.0.8 | major | [GHSA-c859-jr93-m5j4](https://github.com/advisories/GHSA-c859-jr93-m5j4) |
| 287 | npm | `minimatch` | medium | transitive | dev: eslint, wdio | no: frozen | 9.0.9,10.2.5 | 11.0.1 | major | [GHSA-g3hv-75wg-m249](https://github.com/advisories/GHSA-g3hv-75wg-m249) |
| 15 | npm | `serialize-javascript` | high | transitive | dev: wdio e2e | no: frozen | 6.0.2 | 7.0.3 | major | [GHSA-5c6j-r48x-rmvq](https://github.com/advisories/GHSA-5c6j-r48x-rmvq) |
| 28 | npm | `serialize-javascript` | medium | transitive | dev: wdio e2e | no: frozen | 6.0.2 | 7.0.5 | major | [GHSA-qj8w-gfj5-8c6v](https://github.com/advisories/GHSA-qj8w-gfj5-8c6v) |
| 236 | npm | `serialize-javascript` | low | transitive | dev: wdio e2e | no: frozen | 6.0.2 | 7.1.3 | major | [GHSA-m5mm-p8h7-m29v](https://github.com/advisories/GHSA-m5mm-p8h7-m29v) |
| 262 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.30.1 | yes | [GHSA-4w7w-5xrc-9h26](https://github.com/advisories/GHSA-4w7w-5xrc-9h26) |
| 261 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.30.1 | yes | [GHSA-2m5v-pch6-74hx](https://github.com/advisories/GHSA-2m5v-pch6-74hx) |
| 260 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.29.1 | yes | [GHSA-2m5v-pch6-74hx](https://github.com/advisories/GHSA-2m5v-pch6-74hx) |
| 259 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.30.1 | yes | [GHSA-qrxm-fqhp-jwvm](https://github.com/advisories/GHSA-qrxm-fqhp-jwvm) |
| 258 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.29.1 | yes | [GHSA-qrxm-fqhp-jwvm](https://github.com/advisories/GHSA-qrxm-fqhp-jwvm) |
| 241 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.30.1 | yes | [GHSA-xjj6-f33q-929c](https://github.com/advisories/GHSA-xjj6-f33q-929c) |
| 240 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.29.1 | yes | [GHSA-xjj6-f33q-929c](https://github.com/advisories/GHSA-xjj6-f33q-929c) |
| 126 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-rfgv-xxqx-mfg5](https://github.com/advisories/GHSA-rfgv-xxqx-mfg5) |
| 125 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.28.1 | yes | [GHSA-rfgv-xxqx-mfg5](https://github.com/advisories/GHSA-rfgv-xxqx-mfg5) |
| 121 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-w293-vg96-wgc3](https://github.com/advisories/GHSA-w293-vg96-wgc3) |
| 68 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.0 | yes | [GHSA-4cwx-7wf7-3272](https://github.com/advisories/GHSA-4cwx-7wf7-3272) |
| 48 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.28.0 | yes | [GHSA-vxpw-j846-p89q](https://github.com/advisories/GHSA-vxpw-j846-p89q) |
| 47 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.27.0 | yes | [GHSA-vxpw-j846-p89q](https://github.com/advisories/GHSA-vxpw-j846-p89q) |
| 46 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.28.0 | yes | [GHSA-hm92-r4w5-c3mj](https://github.com/advisories/GHSA-hm92-r4w5-c3mj) |
| 43 | npm | `undici` | high | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.28.0 | yes | [GHSA-vmh5-mc38-953g](https://github.com/advisories/GHSA-vmh5-mc38-953g) |
| 257 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.30.1 | yes | [GHSA-9fm3-97px-rjf6](https://github.com/advisories/GHSA-9fm3-97px-rjf6) |
| 256 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.29.1 | yes | [GHSA-9fm3-97px-rjf6](https://github.com/advisories/GHSA-9fm3-97px-rjf6) |
| 255 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.30.1 | yes | [GHSA-55wc-3pg8-jfw6](https://github.com/advisories/GHSA-55wc-3pg8-jfw6) |
| 239 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.30.1 | yes | [GHSA-4qv8-2p9j-2685](https://github.com/advisories/GHSA-4qv8-2p9j-2685) |
| 238 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.29.1 | yes | [GHSA-4qv8-2p9j-2685](https://github.com/advisories/GHSA-4qv8-2p9j-2685) |
| 237 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.30.1 | yes | [GHSA-f72v-6w45-q472](https://github.com/advisories/GHSA-f72v-6w45-q472) |
| 129 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-pmjh-fq2x-6v4x](https://github.com/advisories/GHSA-pmjh-fq2x-6v4x) |
| 124 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-3xpg-4rpp-hhhm](https://github.com/advisories/GHSA-3xpg-4rpp-hhhm) |
| 123 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-2jfj-6hjv-fm6j](https://github.com/advisories/GHSA-2jfj-6hjv-fm6j) |
| 119 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-rx4f-c7p8-82vq](https://github.com/advisories/GHSA-rx4f-c7p8-82vq) |
| 118 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.28.1 | yes | [GHSA-3wwx-pv8p-q78v](https://github.com/advisories/GHSA-3wwx-pv8p-q78v) |
| 75 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.0 | yes | [GHSA-m8rv-5g2x-5cg5](https://github.com/advisories/GHSA-m8rv-5g2x-5cg5) |
| 74 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.28.0 | yes | [GHSA-m8rv-5g2x-5cg5](https://github.com/advisories/GHSA-m8rv-5g2x-5cg5) |
| 73 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.0 | yes | [GHSA-jr45-8vmc-qm54](https://github.com/advisories/GHSA-jr45-8vmc-qm54) |
| 72 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.0 | yes | [GHSA-v3r7-h72x-cjcm](https://github.com/advisories/GHSA-v3r7-h72x-cjcm) |
| 71 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.28.0 | yes | [GHSA-v3r7-h72x-cjcm](https://github.com/advisories/GHSA-v3r7-h72x-cjcm) |
| 70 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.0 | yes | [GHSA-8xcm-r25x-g524](https://github.com/advisories/GHSA-8xcm-r25x-g524) |
| 69 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.28.0 | yes | [GHSA-8xcm-r25x-g524](https://github.com/advisories/GHSA-8xcm-r25x-g524) |
| 50 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.28.0 | yes | [GHSA-p88m-4jfj-68fv](https://github.com/advisories/GHSA-p88m-4jfj-68fv) |
| 49 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.27.0 | yes | [GHSA-p88m-4jfj-68fv](https://github.com/advisories/GHSA-p88m-4jfj-68fv) |
| 42 | npm | `undici` | medium | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.28.0 | yes | [GHSA-pr7r-676h-xcf6](https://github.com/advisories/GHSA-pr7r-676h-xcf6) |
| 128 | npm | `undici` | low | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-r53p-7pc4-xj5r](https://github.com/advisories/GHSA-r53p-7pc4-xj5r) |
| 127 | npm | `undici` | low | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.28.1 | yes | [GHSA-r53p-7pc4-xj5r](https://github.com/advisories/GHSA-r53p-7pc4-xj5r) |
| 122 | npm | `undici` | low | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-2gqq-gqf2-x968](https://github.com/advisories/GHSA-2gqq-gqf2-x968) |
| 120 | npm | `undici` | low | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.29.1 | yes | [GHSA-8436-99hf-9mmv](https://github.com/advisories/GHSA-8436-99hf-9mmv) |
| 52 | npm | `undici` | low | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.28.0 | yes | [GHSA-g8m3-5g58-fq7m](https://github.com/advisories/GHSA-g8m3-5g58-fq7m) |
| 51 | npm | `undici` | low | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.27.0 | yes | [GHSA-g8m3-5g58-fq7m](https://github.com/advisories/GHSA-g8m3-5g58-fq7m) |
| 45 | npm | `undici` | low | transitive | dev: wdio e2e | no: frozen | 7.25.0 | 7.28.0 | yes | [GHSA-35p6-xmwp-9g52](https://github.com/advisories/GHSA-35p6-xmwp-9g52) |
| 44 | npm | `undici` | low | transitive | dev: wdio e2e | no: frozen | 6.25.0 | 6.27.0 | yes | [GHSA-35p6-xmwp-9g52](https://github.com/advisories/GHSA-35p6-xmwp-9g52) |

### Not shipped: CopilotKit demo (3)

`crates/apps/rusty_tick/copilotkit-demo/package-lock.json`: a local demo client of rusty_tick, not part of it.

| # | Eco | Package | Sev | Direct / transitive | Shipped / dev | Reachable | Installed | Patched | In-range fix | Advisory |
|---|---|---|---|---|---|---|---|---|---|---|
| 273 | npm | `@hono/node-server` | medium | transitive (@copilotkit/runtime, MCP SDK) | demo, run locally | no: `runtime.mjs` never calls `serveStatic` | 1.19.19 | 2.1.3 | major | [GHSA-rmxm-3fg6-px4f](https://github.com/advisories/GHSA-rmxm-3fg6-px4f) |
| 182 | npm | `katex` | low | transitive (@copilotkit/react-core, mermaid, streamdown) | demo, run locally | no: needs existing prototype pollution first | 0.16.47 | 0.18.2 | major | [GHSA-238p-pmpm-9mq7](https://github.com/advisories/GHSA-238p-pmpm-9mq7) |
| 227 | npm | `zod` | high | transitive (14 nested zod 3 copies under @copilotkit and @ag-ui) | demo, run locally | unknown: schemas are CopilotKit's; local only | 3.25.76 | 4.6.6 | major | [GHSA-mrhx-c7xc-m3w5](https://github.com/advisories/GHSA-mrhx-c7xc-m3w5) |
