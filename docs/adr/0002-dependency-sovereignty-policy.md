# ADR-0002: Dependency sovereignty policy

Status: Accepted
Date: 2026-09-03

## Context

`rusty_mill`'s stated purpose leans toward a handrolled, dependency-minimizing
Rust ecosystem, and the README documents many from-scratch implementations
(regex, JSON, HTTP/2, UUID, SIMD, and more). At the same time, an external
review of the workspace (199 manifests, 183 workspace members) found that
"no external dependencies" is not an accurate description of the monorepo as
a whole: 114 manifests declare at least one direct external normal
dependency, the resolved lockfile carries over a thousand registry package
instances, and several components -- `rusty_tls`'s rustls default path,
`rusty_sqlite`'s bundled SQLite, SQLx-based database adapters, Tauri desktop
shells, `rmcp`-based MCP crates -- are deliberate, documented, external-backed
decisions rather than accidents.

That gap is not itself a problem. It becomes one when "sovereignty" is used
as an inventory label rather than a mechanically checked classification:
without an explicit rule, a genuinely zero-dependency core crate, a crate
mid-migration off an external dependency, and a crate that will always need
an external adapter (a GUI toolkit, a database driver) all get described the
same way. The same review also found a concrete instance of the failure mode
this ambiguity enables: three manifests (`crates/rusty_term/l13`,
`crates/rusty_font`, `crates/rusty_gpu`) depended on `rusty_lsp` and
`rusty_simd` via a pinned git URL even though both are workspace members
with their own `crates/<name>` directory -- letting the git copy and the
workspace copy silently diverge, contrary to Atlas's same-workspace-source
requirement (`ATLAS-RWC-0050`). Those three were corrected to plain path
dependencies alongside this ADR.

## Decision

Adopt three dependency tiers, and require every crate to be classifiable
into exactly one:

| Tier | Rule | Examples in this workspace |
| --- | --- | --- |
| **S -- Sovereign** | No external normal or build dependencies. Dev-only external dependencies are allowed as independent test oracles and must not ship. | `rusty_std`, `rusty_libc`, `rusty_wire`, `rusty_json`, `rusty_regx` |
| **T -- Transitional** | External dependencies are present but are meant to be replaced or narrowed; each one needs an owner, a rationale, a first-party seam consumers code against, and a tracked replacement/parity milestone. | `rusty_request`'s pluggable async backend, crates mid-migration off `thiserror`/`uuid`/`base64`/`url` per issues #119-#121, the `rmcp`-based MCP crates (see Amendment 1) |
| **A -- Adapter/application** | External integration is allowed behind a first-party boundary and is not expected to ever reach zero dependencies; it must not be marketed as dependency-free. | `rusty_tls` (rustls default path), `rusty_sqlite` (bundled SQLite), SQLx-based database adapters, Tauri desktop shells |

A crate's tier is a claim about its own manifest, not a judgment on the
crates it depends on within the workspace -- a Tier A crate may depend on
Tier S crates without pulling them into Tier A.

"External" for this ADR means: any dependency resolved from crates.io or a
git remote, in `[dependencies]` or `[build-dependencies]` (`[dev-
dependencies]` are exempt when they do not ship, per the S-tier rule above).
It does not cover Rust `std`, OS APIs called directly (`libc`-free syscalls,
Win32 FFI), or a proc-macro workspace member. Whether the Rust standard
library itself counts as an "external dependency" for a stricter future
tier is explicitly out of scope for this ADR; today's tiers are defined
relative to the Cargo dependency graph, not `#![no_std]` status.

Regardless of tier, every same-workspace first-party crate must resolve via
a local path (or `{ workspace = true }` against a `[workspace.dependencies]`
entry that itself uses `path`), never via a git or registry source, per
`ATLAS-RWC-0050`. This is checked in CI (`.github/workflows/ci.yml`'s
`dependency-policy` job, backed by `.github/scripts/
check_workspace_deps.py`): it fails a PR that resolves any workspace
member's name from a git source anywhere in the graph, which is exactly the
`rusty_lsp`/`rusty_simd` failure mode this ADR was written in response to.

## Alternatives considered

**A single "no external dependencies" rule, enforced everywhere.** This
matches the README's aspirational language most literally, but it is not
what the workspace does today (TLS, SQL, desktop shells, and MCP tooling all
have deliberate external-backed designs recorded in their own ADRs), and
forcing it now would mean either rewriting cryptography, database engines,
and GUI/windowing stacks under time pressure -- exactly the kind of
handrolling-for-its-own-sake this workspace's own README warns is not the
goal for security-sensitive code -- or quietly ignoring the rule for entire
subsystems, which is the ambiguity this ADR exists to remove.

**No tiers; keep relying on narrative documentation (READMEs, per-crate
ADRs) to describe each crate's external-dependency posture.** This is
closer to the status quo the review assessed. It does not scale past a
handful of crates: with 183 workspace members and 162 unique external
dependency names, a reader cannot tell from the aggregate inventory alone
which external dependencies are permanent, which are scheduled for
replacement, and which indicate an unreviewed regression, and nothing
prevents a new manifest from adding an external dependency without anyone
deciding which tier it belongs to.

## Consequences

- Every crate's tier should be recorded where its own dependency decisions
  already live (its README or `docs/adr/`, per this ADR's own
  same-workspace-source and external-dependency definitions) rather than
  only in a root-level table that inevitably drifts as the workspace grows;
  a generated, CI-validated ledger cross-referencing manifests to tiers is
  tracked as follow-up work rather than introduced by this ADR.
- The `dependency-policy` CI job makes the `ATLAS-RWC-0050` same-workspace-
  source rule a merge-time check instead of a narrative claim: a future PR
  that reintroduces a git dependency shadowing a workspace member fails CI
  immediately instead of surfacing only in a future audit.
- This ADR does not itself resolve any Tier T crate to Tier S. Bounded
  replacement work (base64, URL, UUID, `libc`, narrow `thiserror` swaps)
  stays scoped to the issues already tracking it (#118-#121); high-cost
  replacements (async runtime, TLS/crypto, database engines, MCP SDKs,
  GUI/windowing/GPU stacks) are explicitly out of scope for any single PR
  and need their own forcing function and evidence program before being
  attempted.
- "Sovereign" is no longer a claim about the workspace as a whole. A crate,
  or an explicitly scoped shipping profile of one, can be described as
  sovereign; the workspace overall remains, and is expected to remain, a
  sovereign core surrounded by transitional and adapter-layer crates.

## Amendment 1 (2026-10-09): the MCP crates move from Tier A to Tier T

Status: Accepted (owner decision).

The original table listed "`rmcp`-based MCP crates" as Tier A, permanent. That is withdrawn. The MCP crates (`rusty-mcp`, `rusty-mcp-client`, `rusty-mcp-demo` and their consumers: `rk-app`, `rk-mcp`, `adk-mcp`, `remind_me_remote`, `rp-mcp`, `agentgateway-mcp`, `rusty_homelab_mcp`) are **Tier T**, with these terms:

- **Owner:** the repository owner.
- **Seam:** consumers code against first-party crates only (`rusty_mcp_proto`, `rusty-mcp`, `rusty-mcp-client`); no new direct `rmcp` use outside those crates.
- **What is replaced, not only `rmcp`:** the stack under it as well: `axum`, `tokio`, `reqwest`, `clap`, `tracing-subscriber`, `jsonwebtoken`, replaced by `rusty_json`, `rusty_tokio`, `rusty_http`/`rusty_serve`, `rusty_request`, `rusty_oauth` (ES256 to be added) and `rusty_tls`.
- **Milestones:** the steps A2 to A6 in `docs/research/MCP-NATIVE-PLAN.md`: native protocol crate with `rmcp` kept only as a dev-dependency wire-format oracle (permitted by the S-tier rule); server on `rusty_serve` (blocking, thread per connection; stateless Streamable HTTP and stdio); client on `rusty_request`/`rusty_tls`; consumers moved one at a time; `rmcp` removed.
- **Tool schemas:** a small first-party schema builder first; a derive macro is deferred until there is a second real call site.
- **TLS:** MCP crates depend on `rusty_tls`, never on `rustls`, `reqwest` or `native-tls`. `rusty_tls` itself stays Tier A until its separate track decides otherwise (its own ADR-0002 keeps the native engine permanently non-default today).
- **Done when:** `rmcp` appears only in `[dev-dependencies]` of the workspace crates, and each MCP crate is Tier S or states why not. Nexus is frozen and outside the workspace; its `nexus-mcp` keeps its own `rmcp` dependency and is not part of this criterion.
- **Status (2026-10-10):** the `rmcp` part is met: no workspace crate depends on `rmcp` outside `[dev-dependencies]`. The rest of the stack (`axum`, `jsonwebtoken`, `reqwest`, `tracing-subscriber`, OpenTelemetry in `rusty-mcp`) is still open.
- **Status (2026-10-18):** `rusty-mcp` has four direct external dependencies left, all in `[dependencies]` and all named with a reason: `http`, `tower-layer`, `tower-service` and `tokio` (the tower adapter's timeout). It reaches `tracing` and `tracing-subscriber` only through the first-party `rusty_log` facade (2026-10-19; `docs/research/TRACING-FACADE-PLAN.md`), so they are no longer its direct dependencies. `reqwest`, `jsonwebtoken`, `serde`, `serde_json`, `thiserror`, `percent-encoding` and the four OpenTelemetry crates are removed from its direct production dependencies (`reqwest` and `jsonwebtoken` remain dev-only, as test clients and signers, and `axum` is dev-only too, for the tests that mount the layers on a router; some of the rest may still arrive transitively, so this is a statement about the manifest, not a transitive audit); spans and metrics are exported by first-party OTLP/HTTP code on `rusty_request` and `rusty_tokio`. The list is mechanical: `.github/scripts/check_workspace_deps.py` fails the `dependency policy` job when `rusty-mcp`'s direct external dependencies differ from it, in either direction, so it can only shrink. `axum` left on 2026-10-18 (sovereignty list item 6): the layers are generic over the response body. Still open: the tower pair leaves with the gateway's move off axum, and `tracing` is confined to `rusty_log` (item 12, done 2026-10-19): `.github/scripts/check_workspace_deps.py` fails the `dependency policy` job when any other workspace crate depends on `tracing` or a `tracing-*` crate directly. Third-party crates in the graph still depend on it. The other MCP crates are not covered by this list.
- **Status (2026-10-27):** `rusty-mcp` 0.12.0 has no direct external dependencies left (#886). The tower adapters went once the gateway served on `rusty_axum`, and with them `http`, `tower-layer`, `tower-service` and `tokio`; its entry in `check_workspace_deps.py` is empty, so any new one fails the `dependency policy` job. `tokio` still reaches it transitively through `rusty_request`'s `tokio` feature, which the `jwt` and `otel` features enable so the JWKS fetch can run on a caller's tokio runtime.
- **Status (2026-10-27, later):** owner decision on #876: `rusty-mcp` is renamed `rusty_mcp_middleware` (0.13.0) and moves to `crates/libs/protocol/rusty_mcp_middleware`, beside `rusty_mcp_proto`, `rusty_mcp_server` and `rusty_mcp_client_native`. Its contents and API are unchanged; where this ADR says `rusty-mcp` for the middleware crate, read `rusty_mcp_middleware`.
- **Status (2026-10-22):** owner decision: the workspace rolls its own `rusty_axum` (`docs/research/RUSTY-AXUM-SCOPE.md`; issue #875). `rusty_mcp_axum`, the bridge that lets `rp-server`, `remind_me_remote`, `adk-mcp` and `agentgateway` keep axum while the MCP crates stay axum-free, is therefore Tier T: owner is the repository owner, the seam is `rusty_mcp_axum` itself, and the milestone is each of those apps moving onto `rusty_axum` (`agentgateway` last), after which the crate is deleted. It cannot go earlier: `rusty_serve` is a blocking single-handler server with no router, nesting or middleware, so the apps cannot move onto it as it stands. The target is the full async framework on `rusty_tokio` and `rusty_tls` (scope option C), not a thin blocking router; whether `rusty_tokio` can drive the server loop is the first thing #879 checks. This does not change the exit criterion above for the MCP crates themselves.
- **Status (2026-10-22, later):** owner decision in the #879 thread: "drop `axum`" includes `[dev-dependencies]`, and `rmcp` is to be replaced as well, including its use as a dev-only wire-format oracle. The milestone and exit criterion above that keep `rmcp` in `[dev-dependencies]` are therefore an intermediate state, not the end state: the track ends with no `rmcp` (or `axum`) in any workspace manifest. How conformance is tested once the oracle is gone is not decided here. `rusty_axum` runs on `rusty_tokio` only (`docs/research/RUSTY-AXUM-SCOPE.md` §6.5).
- **Status (2026-10-25):** the bridge is retired: `rusty_mcp_axum` has no dependents and is deleted (#875). `rp-server`, `remind_me_remote` and `adk-mcp` have moved onto `rusty_axum` (with `rusty_mcp_server`'s `Mount`); `rusty-mcp`'s tests use a test-only adapter. The rest of the milestone is still open: `agentgateway` dropped the bridge for its own tower service (`McpService`) but has not moved onto `rusty_axum` and still runs on hyper and tower (#885, #886), and `rusty-mcp` keeps its `tower-*` and `http` dependencies until then (#875, #886).
- **Status (2026-12-07):** `axum` and `hyper` are gone from the root `[workspace.dependencies]`, and no workspace crate depends on either directly (#35, #1389). `deny.toml` now bans `axum`, `hyper` and `tower` as direct dependencies, so the `cargo-deny` job fails if one comes back. Each ban lists, as `wrappers`, the only crates still allowed to pull it in: third-party HTTP stacks (`reqwest`, `tonic`, `wiremock`, the `hyper-*` adapters, `tower-http`) and, for `tower`, `rusty_tonic` (#34). Today `rusty_tonic` uses `tower` only in `[dev-dependencies]`, for its tonic oracle, and `tower` stays in the root table for that oracle. The gate is wider than that use: a cargo-deny wrapper is package-scoped, so it would also accept `tower` in `rusty_tonic`'s `[dependencies]`. Keeping it dev-only is left to review, not enforced. An entry is deleted when its last wrapper leaves the graph.
- **Status (2026-12-14):** owner decision (Nano, voice call; card #1239; remind-me mem_6c0a157ce7df4aa482677f2af49948cb): dev-only dependencies are no longer an allowed home for third-party async or HTTP stacks. Test code may not keep `tokio`, `axum`, `rmcp`, `h2`, `tonic`, `hyper`, `wiremock` or similar; each test oracle, stand-in server and mock is replaced with a first-party equivalent (recorded wire fixtures, a peer built from our own crates, or an in-house mock). This settles the open question in the 2026-10-22 (later) entry on how conformance is tested once the oracle is gone: first-party fixtures and peers, not a pinned third-party crate. It narrows the S-tier allowance for dev-only independent test oracles for the async and HTTP stacks listed here. Exception, named and final: `rusty_tokio`'s own parity tests may keep real `tokio` as a dev-only oracle, because parity with tokio is what they measure ("keep that one exception"). That exception must be pinned in the dependency-policy allowlist with this entry as its reason, and must stay out of `[dependencies]`. Work lands under M6 (#1212): #1369 (rmcp, axum and tokio oracles in the MCP crates), #1370 (h2, tonic, hyper; `rusty_tonic` keeps its features and drops `tonic` and `tokio` through in-house Rust equivalents), #1371 (`rusty_http`'s `tokio` feature tests and `rusty_request`'s foreign-executor test) and #1372 (wiremock).
