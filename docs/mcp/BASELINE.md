# Rusty MCP baseline

One record of what the MCP crates were last brought to, so later drift from the
spec is visible (Mill Board #1751). Consumers are in [mcp-consumers.md](../mcp-consumers.md).

<!-- baseline:start -->
| Field | Value |
|---|---|
| MCP spec revision | `2026-07-28` (`ProtocolVersion::V_2026_07_28`, the newest the crates know) |
| Extension | Skills, `io.modelcontextprotocol/skills`, SEP-2640 (`rusty_mcp_proto::skill::EXTENSION_ID`) |
| Spec-driven SEPs in tree | SEP-2164 (resource-not-found `-32602`), SEP-2243 (`x-mcp-header`) |
| Baseline git head | `cfcee4801408cc3608fe88d412556a1a19db2438` (`main` when recorded) |
| Work merged | #2079 and #2081 (conformance, merge `72e1b4ef`), #2082 (Skills, merge `1bd5266e`) |
| Recorded | 2026-12-13 |

| Crate | Version |
|---|---|
| `rusty_mcp_proto` | 0.1.0 |
| `rusty_mcp_server` | 0.1.0 |
| `rusty_mcp_client_native` | 0.1.0 |
| `rusty_mcp_middleware` | 0.13.0 |
| `rusty-mcp-client` | 0.1.0 |
<!-- baseline:end -->

## Check and refresh

`crates/libs/protocol/rusty_mcp/scripts/check-baseline.sh` fails if the spec revision, extension id
or a crate version above no longer matches the source. It does not check the git
head, which moves with every merge; the head is the point the table was last
verified at.

When the spec revision, an extension or a crate version changes, the PR that
changes it updates the table and the head in the same diff. Compare drift with
`git log <baseline head>..main -- crates/libs/protocol/rusty_mcp_proto crates/libs/protocol/rusty_mcp_server crates/libs/protocol/rusty_mcp_client_native crates/libs/protocol/rusty_mcp_middleware`.
