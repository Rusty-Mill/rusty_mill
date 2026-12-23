# Async runtime inventory

Inventory of which workspace crates use the tokio family and what keeps them
there. First written 2026-10-22 (base `53e472fd4`) for issue #686; sections 0, 1
and 4 were rewritten on 2026-12-20 against `main` at `1d3f3807` (card #1233).
Sections 2 and 3 are the original gap list and migration order, kept as history:
G1-G13 are closed unless section 0 says otherwise. Board: Mill Board project
`tokio_migration`, epics M1-M7.
## Ratchet

The `dependency policy` CI job enforces the tokio family (`tokio`, `futures`,
`futures-util`, `futures-core`, `async-stream`, `tokio-util`, `tokio-stream`,
`tokio-test`, `reqwest`, `axum`, `eventsource-stream`, `wiremock`) with
`TOKIO_FAMILY_ALLOWLIST` in `.github/scripts/check_workspace_deps.py`. A crate
may depend on one (any kind) only while it has an entry naming the reason and
the card that removes it. A new edge fails, and so does an entry whose edge is
gone: the PR that removes a dependency deletes its entry.

## 0. Verdict (2026-12-20)

- **`tokio` → `rusty_tokio`: done for shipped library code.** 39 workspace
  crates still name a tokio-family or tokio-bound dependency (section 4), down
  from 86 on 2026-10-22 and 41 on 2026-11-09. The three remaining reasons are:
  a third-party SDK that needs a tokio runtime (`aisdk`, `sqlx`,
  `tokio-postgres`; M4, ADR-0015), a server still on
  `axum` or a `TokioBridge` layer (M5), and dev-dependency test oracles
  (`tokio`, `rmcp`, `h2`, `tonic`, `wiremock`; M6).
- **`futures` / `async-stream`: G7 is closed.** `rusty_stream` has its own
  `Stream` trait, combinators, macros and SSE decoder. `futures`/`futures-util`
  remain only in `rk-app` (optional) and `rusty_a2a`'s optional
  `server`/`grpc` features (M2, M5).
- **`reqwest`: 2 crates left**, `rp-server` (dev, #1284 moved the JWKS
  fetch) and `rusty_a2a` (optional server, #1323). `rk-feed` left it for
  `rusty_request`.
- **Test oracles:** the policy is card #1239 (mem_6c0a157ce7df4aa482677f2af49948cb),
  not restated here. Section 4 lists each oracle with its M6 card.
- The `dependency policy` job (`TOKIO_FAMILY_ALLOWLIST`, see Ratchet) holds the
  edge list: 39 crates with `tokio`-family entries, each naming its card.

## 1. Totals (2026-12-20)

Counted with `cargo metadata --no-deps` on workspace packages whose direct
dependencies (normal, dev, build or optional) include one of `tokio`,
`futures`, `futures-util`, `futures-core`, `async-stream`, `tokio-util`,
`tokio-stream`, `tokio-test`, `reqwest`, `axum`, `hyper`, `h2`, `tower`,
`tonic`, `rmcp`, `sqlx`, `tokio-postgres`, `redis`, `meilisearch-sdk`,
`aisdk`, `eventsource-stream` or `wiremock`. Result: **39 crates**. Frozen
Nexus and out-of-workspace tauri shells are excluded. `axum`, `hyper`,
`tower`, `redis`, `tokio-test` and `eventsource-stream` have zero workspace
dependents on main. The 2026-11-09 count was 41.

| Dependency | Crates | Dev only | Optional | Replacement |
|---|---|---|---|---|
| `tokio` | 29 | 13 | 2 | `rusty_tokio` (oracle: stays in `rusty_tokio` only) |
| `wiremock` | 9 | 9 | 0 | in-house mock HTTP server (#1372) |
| `rmcp` | 5 | 5 | 0 | oracle removal (#1369) |
| `aisdk` | 0 | 0 | 0 | replaced by `rk-model` (#1312, ADR-0015) |
| `sqlx` | 4 | 1 | 0 | per SDK ADR (#413, #1387) |
| `reqwest` | 2 | 1 | 1 | `rusty_request` (#1312, #1323; dev client #1372) |
| `futures-core` | 3 | 1 | 2 | `rusty_stream` (#1323, #1370, #1201) |
| `futures` | 2 | 0 | 1 | `rusty_stream` (#1312, #1328) |
| `tonic`, `h2` | 2 each | 1 / 2 | 1 / 0 | oracle removal (#1370) |
| `tokio-postgres` | 1 | 0 | 0 | per SDK ADR (#1305); `meilisearch-sdk` removed by #1309 |
| `async-stream`, `futures-util`, `tokio-stream`, `tokio-util` | 1 each | 0 | 1 each | `rusty_stream`, `rusty_tokio` (#1323) |
| `tower` | 1 | 1 | 0 | oracle removal (#1370) |


## 2. Gaps

Each row is a difference between the external API in use and the in-house
crate. "Close" says whether to close it in-house. Crate counts for G1-G9
come from the Gaps column of section 4.

| # | Gap | Evidence | Crates | Close |
|---|---|---|---|---|
| G1 | Same items, different modules: `tokio::net::*` and `net::tcp::*` are `rusty_tokio::io::*`; `tokio::runtime::*` is at the crate root; `signal::unix::*` is `signal::*`; `io::unix::AsyncFd` is `io::AsyncFd`; `task::spawn_blocking` is `rusty_tokio::spawn_blocking` | probe (method); `rusty_tokio/src/lib.rs:324`, `src/io/mod.rs:72-107` | 39 | yes: add `net` and `runtime` re-export modules plus `task::spawn_blocking`, so a migration renames the crate and nothing else |
| G2 | `sync::Mutex::const_new` missing (static mutexes) | probe: E0599 | 1 | yes: closed in #997 (#898) |
| G3 | `time::Instant` is private; `rusty_tokio` uses `std::time::Instant`, so `pause`/`advance` cannot move a caller's `Instant::now()` | probe: E0603; `src/time/mod.rs:21` | 1 | yes: a public `Instant` read from the runtime clock; closed in #997 (#898) |
| G4 | `#[rusty_tokio::main/test]` rejects `flavor = "multi_thread"` and `"current_thread"` (185 attributes); it accepts only `worker_threads` and `flavor = "thread_per_core"`. Both runtimes exist (`Builder::new_multi_thread`, `new_current_thread`) | `rusty_tokio-macros/src/args.rs:30-49` | 16 | yes: map each flavor to its `Builder`; closed in #997 (#899) |
| G5 | `start_paused = true` rejected (20 attributes). `time::pause` exists. The macro docs still say "no pausable clock (issue #56)", which is out of date | `rusty_tokio-macros/src/lib.rs:34-38`; `src/time/mod.rs:300` | 1 | yes: closed in #997 (#899) |
| G6 | `select!` supports 2-5 arms, irrefutable patterns only, no `else`, no `, if` guard, no `biased;`. 9 of 25 sites exceed it: refutable pattern 6, `biased` 4, guard 2, `else` 1, more than 5 arms 1 | `src/macros.rs:8-29` | 8 | yes: rewrite as a proc macro in `rusty_tokio-macros`, which already depends on `syn`, so the module's "new dependency" reason no longer applies |
| G7 | No in-house `Stream` trait, combinators (`StreamExt::next/map/filter/then/boxed/buffered`, `TryStreamExt`), `BoxStream`/`BoxFuture`, `stream::iter/once/unfold/select_all`, `future::join_all/ready`, `channel::mpsc::unbounded` or `stream!`/`try_stream!` | `rusty_stream/Cargo.toml:5`, `src/lib.rs:18-36` | 24 | yes: a new `rusty_stream` with its own `Stream` trait, combinators and macros (#896). An optional `futures-core` interop feature adapts in both directions, the way `rusty_tokio` keeps `futures-io` and `bytes` (`rusty_tokio/Cargo.toml:30-48`), because axum SSE, reqwest `bytes_stream` and tonic all speak `futures_core::Stream` |
| G8 | `tokio_util::sync::CancellationToken` (20 uses) | per-crate table | 4 | yes: small, on `sync::Notify`; closed in #997 (#901) |
| G9 | Third-party dependencies that need a tokio runtime: `reqwest` 10, `axum` 9, `aisdk` 4, `sqlx` 4, `hyper` 3, `tower`/`tower-http`/`hyper-util`/`tonic` 2 each, `tokio-postgres`, `h2`, `redis`, `aws-sdk-s3`, `meilisearch-sdk` | `Cargo.lock`, direct normal dependencies only | 27 | no: these crates keep `tokio` until the framework is replaced (#687), following the precedent of D4 in `RUSTY-MCP-SOVEREIGNTY.md`. Two of them are softer, see below |
| G10 | `tokio_test::block_on` appears only in doctests (7 `rusty_adk` crates) | `adk-*/src/lib.rs` doc comments | 7 | yes: `rusty_tokio::Runtime::new()?.block_on` |
| G11 | Public API exposes `tokio` or `futures` types, so dependents migrate together: `rusty_lsp`, `rusty_request`, `rusty-db-core`, `rusty_term`, `rusty_homelab_mcp`, `rk-app` | single-line `pub` signatures | 6 | no gap: ordering only, see section 3. `rusty_http`, `rusty_request`, `rusty_tls` and `rusty_h2` already ship a `rusty-tokio` feature beside `tokio` |
| G13 | Channel endpoints (`mpsc`, `oneshot`, `broadcast`, `watch` senders and receivers) lacked `Debug`, which tokio implements; a struct deriving `Debug` over one failed to build. Found by the pilot | `rk-constrain` `ApprovalRequest` | 1 | yes: closed in the pilot PR |
| G12 | Method-level surface (builder methods, `*Ext` methods, `select!` arm bodies) is not probed | method | — | checked crate by crate by compiling; the pilot is the first check |

The two softer G9 cases are `sha256`, which reaches tokio only through its
async helper (`remind_me_core`, `remind_me_remote`), and `winit`/
`accesskit_winit`, which reach it through the platform accessibility bus
(`rusty_term`). Tokio runs inside those crates and no tokio type crosses into
workspace code. Replacing `sha256` with the in-house hash (#688) removes one
edge but does not by itself move either `remind_me` crate out of tier C:
`remind_me_remote` still depends on axum, and `remind_me_core` on the AWS SDK
(optional `cloud-backup`, `rt-tokio`).

## 3. Order

1. **Pilot `rk-constrain`** (tier A, #686 deliverable 3; done). It has no
   workspace async dependencies and no G1 paths, and its `spawn`,
   `sync::mpsc`, `sync::oneshot`, `JoinHandle` and 21 tests exercise the
   scheduler, the channels and the test macro. Its public API exposed tokio
   channel types to `rk-agui`, `rk-app` and the desktop shell. It now exports
   `approval_channel()` and the `ApprovalTx`/`ApprovalRx`/`ApprovalResponder`
   aliases, so callers never name a runtime crate. `rusty_tokio`'s channels
   need no `rusty_tokio` runtime, and those dependents still drain them from
   tokio. The pilot surfaced G13.
2. Gap tickets, independent of each other and of the pilot: #897 (G1, first:
   39 crates need it, and it turns the rest of tier A into a crate rename),
   #898 (G2, G3), #899 (G4, G5), #900 (G6), #901 (G8). #895 renames the log
   server to `rusty_journal`, then #896 builds `rusty_stream` (G7).
3. Providers: #903 moves `rusty_http`, `rusty_request`, `rusty_h2` and
   `rusty_hyper` (done). Their shipped builds already used `rusty_tokio` or
   no runtime, with `tokio` an opt-in feature. What remained were the
   `h2`-oracle interop tests in `rusty_h2` and `rusty_hyper`, which now run
   the oracle on `rusty_tokio` too, keeping `tokio` only for the `tokio::io`
   traits `h2` names. `tokio` stays a dev-dependency in two cases: those
   trait definitions, and the tests of `rusty_http`'s and `rusty_request`'s
   own opt-in `tokio` feature. Running the oracle on `rusty_tokio` found a
   parity bug: `TcpStream::poll_shutdown` failed with `NotConnected` where
   tokio succeeds.
4. Families, each blocked as its ticket says:

| Ticket | Family | Crates | After |
|---|---|---|---|
| #904 | rusty_search | 10 | #903 |
| #905 | homelab | 4 | #903, #897, #899 |
| #906 | rusty_mcp | 5 | #903, #897, #899 |
| #907 | rusty_tailscale | 9 | #903, #897, #899, #900 |
| #908 | rusty_adk (includes G10) | 12 | #896, #897, #900 |
| #909 | rusty_db (streams done; runtime contained in `rusty-db-bridge`, PR #2505, ADR-0015) | 2 | #896 |
| #910 | rusty_provider | 2 | #896, #897, #899 |
| #911 | small crates (rusty_key, skillopt, lsp, tonic, misc) | 10 | #903, #897, #899, #896 |
| #912 | tier C tracking | 27 | #687, #688 |

**#908 status (2026-10-25).** `adk-tools`, `adk-graph`, `adk-agents`,
`adk-runner`, `adk-macros`, `adk-sessions` and `rusty-adk` have no `tokio`,
`tokio-test`, `futures` or `async-stream` dependency left. G10 is closed.
`adk-a2a` moved completely in card #1325: its tests serve `rusty_a2a`
(on `rusty_axum` since #1323) with the in-house client on `#[rusty_tokio::test]`,
and the `a2a-agent-server` example runs on `#[rusty_tokio::main]`; neither
has `tokio` left. These libraries need no runtime of their own: the SQLite sessions
run each query on a thread and return the result on a `rusty_tokio`
oneshot. `adk-models` moved in card #1282: its live models use
`rusty_request` and its streams are `rusty_stream`, so `adk-agents` no
longer needs `rusty_stream::Compat`, and the streaming client of `rusty_a2a`
is a `rusty_stream` stream since #1285, so `adk-a2a` needs none either. The live models do not stream natively yet.
Three crates still run on tokio by choice, not because of `adk-models`:
- `adk-agui` and `agui-agent-server`: `AdkAgent::new` takes a tokio
  `Handle`, so moving them is a public API change (card #412). A loopback
  test covers a live model on tokio with the `rusty_tokio` fallback runtime.
- `weather-agent`: it installs the fallback runtime for the live models.

They move with #412. `adk-mcp` and `mcp-tool-server` moved to
`rusty_tokio` in card #719: tool calls now run on the caller's `rusty_tokio`
runtime, and `serve_stream` takes `rusty_tokio::io` readers and writers.

#911 tier A (2026-10-25): `skillopt-core`, `agentgateway-agui` and
`rusty_mill_board` are on `rusty_tokio`, and `rk-mcp`'s tests are. `rk-mcp`'s
connection lock, held across remote awaits, moved to `rusty_tokio::sync::Mutex`
once #1066 made it cancellation-safe (#1064); `rk-mcp` no longer depends on tokio. No tier A row stays on tokio: `agentgateway-tls` moved with the gateway in #885, `rusty-hister-model` in #1307 and `rk-compose` in card #1314
(`rusty_tokio`'s timers, I/O and processes need a `rusty_tokio` runtime or the fallback).
`rk-compose`, `rk-feed` and `rk-agui` (card #1314) are on `rusty_tokio` with their
tests. `rk-agui`'s `KeyAgent::new` takes a `rusty_tokio` `Handle`; `rk-feed`'s
`ToolExecutor::build` returns a `rusty_tokio` `Command` and `BashStream::set` takes a
`rusty_tokio` sender (so `Session::set_bash_sink` does too). `rk-app`'s own tokio
use (runtime, `acp`, gateway bridge, and the tests of those) stays for #1328; its
other tests moved. The tool code reaches `rusty_tokio` from a tokio runtime through
`install_fallback()` (called in `main` and the desktop shell).
`skillopt-model` and `skillopt-cli` (card #1283) left tokio and `reqwest`: HTTP
is `rusty_request` (body cap via `max_response_body_len`), subprocesses and timers
are `rusty_tokio`.
`rusty_tonic` (tier B) builds its tonic-oracle test streams with
`rusty_stream` through `Compat` instead of `futures-util`. `tokio` stays a
dev-dependency only to host the tonic oracle server.
`rusty_lsp` (tier B, owner-approved public API change): the `runtime` and
`tcp` features run on `rusty_tokio`, and their public signatures name
`rusty_tokio` types. The swap needed `watch::Receiver::wait_for`,
`AsyncBufRead for io::Take` and `Debug for Notify`, now in `rusty_tokio`.

#910 (in part): `rp-core`'s `ChatStream` is a `rusty_stream::BoxStream`, so
`rp-core` has no async dependency and `rp-router` drops `futures`. `rusty_axum`'s
streamed bodies and `Sse` take `rusty_stream::Stream` (#1253), so `rp-server` has no
`Compat` edge or `futures-util` (#1257). `rp-providers` decodes SSE with `rusty_stream::sse` (#1254,
G7) and has neither `eventsource-stream` nor `futures-util`; `rusty_a2a`'s `client`
feature does too (#1285: `rusty_request` and `rusty_stream::sse`, no reqwest, futures or
tokio); `adk-models` still uses `eventsource-stream` until M3 (`rusty-ibm-acp` was removed on 2026-12-05).
`rp-mcp` is off tokio (#910): its native tools and gateway block on a
`rusty_tokio` handle, the caller's runtime or the fallback.

#687 (rusty_provider, 2026-10-29): `rp-router` (moderation, web search,
webhooks) and `rp-providers` send on `rusty_request` instead of reqwest, so
they need `install_fallback()` under tokio, which `rp-server` calls. A
provider's timeout still bounds the whole exchange, streamed body included,
through a `rusty_tokio::time::timeout_at` deadline per chunk. Since #910
`rp-router`'s timers, spawns and `spawn_blocking` are `rusty_tokio` too; only
the `tokio-postgres` connection task runs on the tokio runtime that connects
it. `rp-server`'s JWKS fetch sends on `rusty_request` too (#1284); reqwest
remains only as its dev-dependency test client.

#906 (T7): the rusty_mcp library code is off tokio. `rusty_mcp_middleware`'s
JWKS fetch runs on the caller's `rusty_tokio` runtime, since all of its
consumers (`agentgateway`, `-auth`, `-mcp`) now run one, and its tests drop
tokio and reqwest. `rusty-mcp-client` runs only on `rusty_tokio`, and its
OAuth tests do too.

Runtime boundary, opt-in fallback (2026-10-29): `rusty_tokio::runtime::install_fallback()`
starts one process-wide `rusty_tokio` runtime. After it runs, I/O, timers,
`spawn` and `spawn_blocking` on a thread with no `rusty_tokio` runtime (a tokio
worker, say) use the fallback runtime instead of panicking. A tokio application
that calls it at startup can depend on crates that moved to `rusty_tokio`, so
the boundary above no longer forces a library to wait for its consumers.
`Handle::current`/`try_current` are unchanged. `rp-server` and `rk-app` (with
`mcp-server`) call it at startup, so `rusty_request`'s real-tokio backend,
`Body::streaming_tokio` and `rusty-mcp-client`'s `tokio` feature are gone
(#906). `adk-mcp`'s client is stdio-only and makes no HTTP call.

## 4. Crates still holding a runtime edge (2026-12-20)

Source: `cargo metadata --no-deps` on `main` at `1d3f3807`, 39 crates, grouped
by what blocks them. "Card" is a Mill Board card in `tokio_migration`; the
`TOKIO_FAMILY_ALLOWLIST` entry in `.github/scripts/check_workspace_deps.py`
names the same card. `rusty_mcp_proto` is the one row without an allowlist
entry, because `rmcp` is outside the ratchet's family. Dependencies marked
(dev) are dev-dependencies, (opt) optional features; unmarked are normal.

### Runtime (2)

| Crate | Direct deps | Blocker | Card |
|---|---|---|---|
| `rusty_tokio` | tokio (dev) | Own parity oracle; named exception in card #1239 | #1239 |
| `rusty_stream` | futures-core (opt) | Optional interop feature for third-party `futures_core::Stream` callers | #1201 |

### Servers (9)

| Crate | Direct deps | Blocker | Card |
|---|---|---|---|
| `rusty_axum_tokio` | tokio (`rt`, normal+dev) | Bridge crate to a foreign tokio `Handle`; deleted when its last consumers go | #1330 |
| `rusty_a2a` | futures-core, futures-util, tokio (optional `grpc`); reqwest, tokio, tonic (dev) | `server` feature is clean (#1323); the `grpc` client bridge and the tests still use tokio | #1370, #1372 |
| `rp-server` | tokio, reqwest, rmcp, wiremock (dev only) | none in production: #1326 dropped the `TokioBridge` layer, `rusty_axum_tokio` and `install_fallback()`; `main` is `#[rusty_tokio::main]`. Dev test client and mock stay on tokio | #1372 |
| `rk-app` | tokio; futures (opt) | `TokioBridge` layer and optional gateway bridge | #1328 |
| `a2a-agent-server` | tokio | Example server runtime on axum | #1325 |
| `adk-a2a` | tokio (dev) | Tests serve `rusty_a2a` over axum | #1325 |
| `adk-agui` | tokio (normal, dev) | `AdkAgent::new` takes a tokio `Handle` (public API change, needs Nano) | #412 |
| `agui-agent-server` | tokio | Takes `adk-agui`'s tokio `Handle` | #412 |
| `weather-agent` | tokio | Example: reqwest needs tokio; waits on `adk-agui` change | #412 |

### SDKs (tier C) (8)

| Crate | Direct deps | Blocker | Card |
|---|---|---|---|
| `rp-router` | tokio (normal, contained); tokio-postgres; tokio, wiremock (dev) | none for callers: the Postgres backend owns a private one-thread tokio runtime (#1305); wiremock tests stay on tokio | #1372 |
| `rusty-db-bridge` | tokio | Private runtime that contains sqlx (ADR-0015); ends when sqlx is replaced | #413 (done, PR #2505) |
| `rusty-db-mysql` | sqlx | sqlx needs tokio; runs on the `rusty-db-bridge` runtime | #413 (done) |
| `rusty-db-postgres` | sqlx | as above | #413 (done) |
| `rusty-db-sqlite` | sqlx | as above | #413 (done) |
| `rusty-hister-model` | none (tests on `rusty_tokio`) | Moved off tokio now that `rusty-db` owns its runtime (#413) | #1307 (done) |
| `rusty_sqlite` | none | sqlx/tokio compat test moved to `rusty-db` (`tests/sqlite_shared_wal.rs`) | #1307 (done) |
| `rusty-search-meilisearch` | wiremock (dev) | Test oracle only; meilisearch-sdk and tokio are gone (REST over `rusty_request`, #1309) | #1372 |

### Test oracles (M6) (15)

| Crate | Direct deps | Blocker | Card |
|---|---|---|---|
| `rp-providers` | tokio, wiremock (dev) | Test runtime and mock server | #1372 |
| `rusty-search-algolia` | wiremock (dev) | Mock server | #1372 |
| `rusty-search-azure-search` | wiremock (dev) | Mock server | #1372 |
| `rusty-search-elasticsearch` | wiremock (dev) | Mock server | #1372 |
| `rusty-search-opensearch` | wiremock (dev) | Mock server | #1372 |
| `rusty-search-solr` | wiremock (dev) | Mock server | #1372 |
| `rusty-mcp-demo` | rmcp, tokio (dev) | Test oracle | #1369 |
| `rusty_mcp_client_native` | rmcp, tokio (dev) | Test oracle | #1369 |
| `rusty_mcp_server` | rmcp, tokio (dev) | Test oracle | #1369 |
| `rusty_mcp_proto` | rmcp (dev) | Test oracle; not on the ratchet list (rmcp is not in its family) | #1369 |
| `rusty_h2` | h2, tokio (dev) | h2 oracle | #1370 |
| `rusty_hyper` | h2, tokio (dev) | hyper/h2 oracle | #1370 |
| `rusty_tonic` | tonic, tower, tokio, futures-core (dev; tonic also optional) | tonic oracle server | #1370 |
| `rusty_http` | tokio (optional feature, dev) | Opt-in foreign-executor feature and its tests | #1371 |
| `rusty_request` | tokio (dev) | `tests/foreign_executor.rs` oracle | #1371 |

### Done (no tokio-family edge on main)

Moved off the tokio family and checked against `cargo metadata`:
`agentgateway`, `agentgateway-agui`, `-auth`, `-llm`, `-mcp`, `-proxy`, `-tls`;
`rk-constrain`, `rk-kernel`, `rk-mcp`, `rk-model`, `rusty_mill_board`, `rp-core`, `rp-mcp`;
`remind_me_core`, `remind_me_remote`, `skillopt-core`, `-model`, `-cli`;
all `ts-*` Tailscale crates; `rusty_fedora`, `rusty_opnsense`, `rusty_proxmox`;
`rusty_lsp`, `rusty_mcp_middleware`, `rusty-mcp-client`, `rusty_mcp_axum`
(removed, #875); `adk-agents`, `-graph`, `-macros`, `-mcp`, `-models`,
`-runner`, `-sessions`, `-tools`, `rusty-adk`, `mcp-tool-server`;
`rusty-search` and every other `rusty-search-*` backend; `rusty_term`;
`rusty_term`. `rusty-acp` / `rusty-ibm-acp` is no longer in the workspace
(removed 2026-12-05); cards #1286 and #1324 name it and need closing as
superseded.

Rows of the earlier table that said A/B for these crates were stale. The
`rusty_term` row holds because winit and `accesskit_winit` are third-party
crates outside the tokio family.

### Open owner decisions

- None on the SDKs: ADR-0015 (`docs/adr/0015-keep-or-replace-tokio-bound-sdks.md`,
  D1098) is accepted; M4 cards (#414) wait on implementation, not approval.
- #412 changes `AdkAgent::new` public API; ask Nano before starting.
