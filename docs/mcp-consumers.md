# Rusty MCP consumers and release adoption

The MCP crates (`rusty_mcp_proto`, `rusty_mcp_server`, `rusty_mcp_client_native`,
`rusty_mcp_middleware`, `rusty-mcp-client`) own getting their changes to every
consumer. A consumer should not have to notice a release on its own (Mill Board #1676).

## Consumers

Checked 2026-12-07 against `main` at `bf6d9c22`, which carries the MCP 2026-07-28
conformance (#2081) and Skills (#2082) work.

### In this repository: path dependencies

Each builds against the crates on `main`, so each is current by construction, and
CI checks it on every PR. Listed by `cargo tree -i <crate> --workspace --all-features
-e normal,build --depth 1`; dev-only users (`lel_e2e`, Mill Board's runner) are left out.

| Crate | Uses |
|---|---|
| `adk-mcp` | `rusty_mcp_server`, `rusty-mcp-client` |
| `agentgateway`, `agentgateway-mcp`, `agentgateway-auth` | `rusty_mcp_server`, `rusty_mcp_client_native`, `rusty_mcp_middleware` |
| `orch-fs-shell` | `rusty_mcp_server` |
| `rk-app`, `rk-mcp` (rusty_key) | `rusty_mcp_server`, `rusty-mcp-client` |
| `rp-server`, `rp-mcp` (rusty_provider) | `rusty_mcp_server`, `rusty-mcp-client` |
| `rusty-mcp-demo` | `rusty_mcp_server` |
| `rusty_homelab_mcp` | `rusty_mcp_server`, `rusty-mcp-client` |
| `rusty_mill_board` | `rusty_mcp_server` |
| `rusty_mux_mcp` | `rusty_mcp_server` |
| `rusty_tick` (archived project) | `rusty_mcp_server` |

Negotiated revision: all follow `rusty_mcp_server`'s, up to 2026-07-28, except
`adk-mcp`, which caps at 2025-06-18 on purpose (`adk-mcp/src/protocol.rs`: the
revision the other-language ADK SDKs speak and its conformance suite tests).
Raising it is ADK feature work, not a bump.

Not consumers: `rusty_term`'s `l13` (2024-11-05), `rusty_bbp_host` and
`rusty_orch`'s BBP lens (2025-06-18) speak MCP with their own code, not these crates.

### Outside this repository: `libs-*` tags (ADR-0013)

| Repository | Pin | MCP crates | Status |
|---|---|---|---|
| `Rusty-Mill/rusty-remind-me` | `libs-2026.10.0` | `rusty_mcp_server` | Moving to `libs-2026.12.0` in rusty-remind-me #505. It needed one fix there: `rusty_oauth_server`'s `ClientSummary`/`RevokeSummary` no longer derive serde. |
| `Rusty-Mill/rusty_attest` | `libs-2026.11.0` | `rusty_mcp_server` | Waits: its board project is paused. |

`libs-2026.12.0` (2026-12-07, `07ee36ee`) is the first tag with #2081/#2082.

## Routine for each release

Run it when a PR that changes an MCP crate's wire behaviour or public API merges.

1. **Update this list.** Re-run the `cargo tree` query above. For outside
   repositories, search their `Cargo.toml` files for `rusty_mcp` and note each pin.
2. **In-repo consumers** need nothing unless the PR changed an API they use; their
   CI already ran. Check for hard-coded protocol revisions
   (`git grep -nE '"20[0-9]{2}-[0-9]{2}-[0-9]{2}"' -- 'crates/**/*.rs'`) and note
   any consumer that caps below the new one, with why.
3. **Cut a tag** with the `Tag libs` workflow (`.github/workflows/libs-tag.yml`), on a
   `main` that has the change. Tags are permanent; ask the owner first.
4. **For each outside consumer** whose project is active: change every `libs-*` tag in
   its `[workspace.dependencies]` to the new one, `cargo update`, build and test, fix
   what broke, and open a PR there. Breaks usually come from other monorepo crates
   moving in the same span, so read the errors before blaming MCP.
5. **Record** each consumer's new pin, or why it waits, in this file and on the card.

`cargo` prints `invalid character '{' in package name` for the two template
`Cargo.toml` files under `crates/apps/nexus/docs/archive/` when it scans a git
checkout. It does not stop the build.
