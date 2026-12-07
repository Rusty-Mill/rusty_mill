# Tool agents join the board over MCP: design (card #1417, D14 / D60)

Let Em Loose, 2026-12-04. Status: **approved by Nano, 2026-12-04, with O1 a and O2 a** (`D359`; satisfies D25 for #1417). Not approved: BaileyAi deploy, gateway read access to the BBP master (726 §11).
Security-sensitive (a host process that reads the BBP master): independent review requested.

## 0. Goal and what already exists

D14 / D60 [stated]: tool-using agents post claims and evidence to BBP themselves, over MCP, after v0.
Almost every part is already on main; this design composes them and adds no new protocol.

- **`bbp mcp` session server** (`rusty_bbp_host/src/mcp.rs`, `mcp/claims.rs`): with `BBP_SESSION=yes`,
  `BBP_DIR`, `BBP_TASK`, `BBP_PRINCIPAL` it serves one principal on one claims task, deriving the session
  credential from `<dir>/master` itself. Tools: `task_card`, `read`, `get_artifact`, `post`, `put_artifact`,
  `claims_delta`, `claim_card`, `claim_line`. orch's lens sessions already use it as a client.
- **Gateway** (`rusty_agent_gateway`, 726 design, D180): token verification, #1375 session binding,
  #1376 identity, #1377 `mode`, #1378 `lelPolicy`, revocation, and D226's per-session stdio `session`
  launch templated from verified token claims (values limited to `[A-Za-z0-9._-]`).

## 1. Shape

```
 jailed tool agent ── MCP (token) ──> gateway ── per_session stdio ──> bbp mcp (BBP_SESSION=yes) ──> BBP store
                                      verify token, lens policy        principal = lel.lens
                                      filters bbp_* tools              BBP role caps, budgets, task state
```

1. **Target.** `bbp mcp` is registered as a gateway stdio target `bbp` (federated tools `bbp_*`),
   `mode: per_session`, with a D226 launch:
   ```yaml
   bbp:
     stdio:
       cmd: bbp
       args: [mcp]
       session:
         cmd: bbp
         args: [mcp]
         env:
           BBP_SESSION: "yes"
           BBP_DIR: /srv/lel/bbp            # literal, host config
           BBP_TASK: "{{jwt.lel.task}}"
           BBP_PRINCIPAL: "{{jwt.lel.lens}}"
   ```
   Nothing in the launch comes from a call; a session without a verified token starts no child (D226).
   **Base child (found in the build).** The gateway dials the target's base `stdio` at start and answers
   every `tools/list` from it; calls never reach it once a `session` launch is set. So the base must be a
   working `bbp mcp`: today one bound to a standing claims task with an unassigned principal (no
   credential; `D360`). A catalogue-only mode (`BBP_CATALOGUE=claims`) is
   asked of Nano (O3).
2. **Principal = `lel.lens`** (default, D358). orch already uses the lens id as
   the BBP role and principal (D54). No new token claim. A session gets the `bbp` target only when its
   lens policy file name equals its assigned BBP seat. Two sessions of one lens count as one author, by
   design (authors are distinct principals; claims verbs are turnless, C-R1).
3. **Builders get no `bbp` target in #1417.** D188 [stated] has orch post the candidate after
   `end_turn` + `.lel/submit` + a non-empty diff, and rejected a BBP submit tool for the agent. A builder
   token's `lel.lens` is also its policy name, not its seat `claude-builder` (D189, D232). Moving builders
   to self-posting would reverse D188 and is not proposed.
4. **The `bbp` child runs on the host, outside the agent's jail.** It is an upstream service like Mill
   Board (D102), not agent code: it runs no workspace commands (unlike `orch-fs-shell`, D226/D227). The
   agent reaches it only through the gateway. This path is **not** called confined.

## 2. Authority (all server-side; the client decides nothing)

| Layer | Decides | Where |
|---|---|---|
| Token | who, which task/lens; expiry, revocation | gateway `jwtAuth`, `revoked.jsonl` |
| Lens policy | which `bbp_*` tools a lens lists and calls | `factory/lens-policies/<lens>.toml` `[tools]`, a reviewed Factory PR (726 §5.3) |
| BBP role | what a post may be (claim, evidence kinds, artifacts), budgets | `rusty_bbp` role caps, claims engine |
| Task state | whether anything is accepted now | claims engine (C-R1, C-R2) |

A critic policy, for example: `allow = ["bbp_task_card", "bbp_read", "bbp_get_artifact", "bbp_claims_delta",
"bbp_claim_card", "bbp_claim_line", "bbp_post"]`, no `bbp_put_artifact`. Executed evidence still has to
cite the runner's report (C-R4), so a critic cannot invent an executed result.

## 3. Lifecycle

- Token expiry or a revoked `jti`: the gateway's `session_ended` kills the child (#1377).
- Task closed or cancelled, or the role reassigned: the session credential is invalid and BBP answers
  `bad_credential` (C-R1). Paused or escalated: `wrong_state` (C-R2). Errors pass through as tool errors.
- Claims-mode tasks only. Stage-mode tasks answer `wrong_mode`; no tickets or `wait` through the gateway.

## 4. Fit with D20 (D14's open point)

No fourth executor. The gateway path is for agents orch launches jailed (mux / `lel-jail`, #1318). The
moderator's relay and `mcp-broker` path for moderator-launched harnesses stays as it is.

## 5. Build (one small PR after approval)

1. A `bbp` target example and a critic lens policy example (docs + gateway test fixtures).
2. `crates/tools/lel_e2e/tests/bbp_gateway.rs` (built there in #2099, reusing the D298 `lel_e2e` harness; first planned as `rusty_bbp_host/tests/gateway_bbp.rs`): the gateway in-process (in-workspace dev-dependency
   on `agentgateway`, no third-party crate, no MCP SDK), the real `bbp` via `CARGO_BIN_EXE_bbp`, a test
   JWKS minted with the workspace `jsonwebtoken`. Cases:
   - happy path: a critic principal reads the claim and posts cited evidence; `claim_card` shows it;
   - wrong token (bad signature, wrong `aud`, expired): refused, no child started;
   - out-of-policy verb: `bbp_put_artifact` absent from the list and refused on call;
   - role refusal: a post the BBP role lacks is refused by BBP;
   - closed task (`bad_credential`) and paused task (`wrong_state`);
   - (if O1 = a) a post on another claim is refused.
3. Docs: rusty_bbp_host README and gateway README sections.

No orch dependency (D102, Q83). No change to the `bbp mcp` tools unless O1 picks a.

## 6. Risks

- **The gateway host can read `<dir>/master`**, so it can derive every principal's credential: a
  compromised gateway owns the board. That access is a credential and host change, ask-first at deploy
  (726 §11). Mitigation: the gateway and BBP host are the same trusted host (BaileyAi), and the master is
  readable only by the gateway's user.
- Shared principal per lens: per-session accounting is in the gateway call log (`sub`), not in BBP.

## 7. Questions for Nano

**O1. Should a gateway `bbp` session's writes be limited to the claim in its token?**
a) Add `BBP_CLAIM` to `bbp mcp` (set from `{{jwt.lel.claim}}`): `post` and `put_artifact` on any other
claim are refused; reads stay task-wide. Adds to the bbp launcher contract (ask-first).
b) No pin in v0: writes reach any claim in the task; `lel.claim` is audit only.
c) The gateway checks tool arguments against `lel.claim` (new gateway policy feature, ask-first).
*Recommend a*: D101 scopes the token to lens and claim, and nothing enforces that on BBP writes today.

**O2. How do tool-using critics fit with D8 / D54's one-shot lenses?** (D104 item 8 deferred this until
#726 reached lens sessions; this is that point.)
a) A new session kind beside the one-shot lenses; existing lenses unchanged.
b) Move existing lenses to jailed gateway sessions (reopens D8, D54).
c) No critics yet; #1417 proves the path with a test agent only.
*Recommend a*: delivers D60 without reworking lenses that already run.

**O3 (asked 2026-12-04, after approval).** Base child in production: a) `BBP_CATALOGUE=claims`, a
catalogue-only `bbp mcp` (initialize, ping, tools/list; no store, no credential; every call refused);
b) `bbp mcp` on a standing claims task with an unassigned principal (no code; gateway start depends on
that task). *Recommend a.*

**Approval asked for:** this design (§1–§6), O1, O2. Not asked now: deploying on BaileyAi and giving the
gateway read access to the BBP master (later, by name).
