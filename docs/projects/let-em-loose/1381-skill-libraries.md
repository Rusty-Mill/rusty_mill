# #1381 Gateway skill libraries: delta to 726 §8

Status: §8 of `726-sandbox-design.md` is approved (D180); its §10 makes that the design for #1381.
This note lists only what §8 left open. Implementation defaults are D230.

## What §8 already settles

- Skill packs are served by a gateway-local source as MCP **resources** `skill://<pack>/<path>`.
  No MCP prompts and no resource templates (the card's "prompts/resources" predates §8).
- A token sees and reads only the packs its verified lens policy lists in `[skills].packs`.
  Unknown lens, digest mismatch or no token: no skills. Upstream targets' prompts and resources
  stay denied on lens-policy routes, as `lens_policy.rs` (#1378) already does.
- Each listing carries the pack's digest.

## Slices

1. **Core (PR #1968, merged).** `agentgateway-mcp/src/skills.rs`: a checked, immutable catalog over
   `(pack, path, bytes)` triples, pack digests, filtered list and read. `[skills]` in a lens
   policy is validated strictly (`packs` only) and exposed as `LensPolicies::skill_packs`.
2. **Serving, loader and config (one PR).** `lelPolicy.factory` (D270) names a Factory checkout;
   the gateway reads its `domains.json` (D271) at startup and serves each token's files as
   `skill://<token>/<path>`, with `lel.pack_digest` in `_meta`, through `skill_packs`. Skill
   reads never go upstream; guardrails see them like any other. Slices 2 and 3 of the first plan
   were merged because serving can't be tested end to end without the loader. Test: a lens token
   lists only its allowed skills (the card's done line).

## Answered by Nano

- **A. What is a pack on disk? (a), D271.** A Factory `domains.json` token (#723, D207); its files
  are the knowledge and standards the map lists. This amends §8's `knowledge/<pack>/` line.
- **B. Where the gateway finds the catalog? (a), D270.** An optional `factory` key inside
  `lelPolicy`, a Factory checkout root. Absent, no skills are served.
