# Design note: GitHub App token broker for cloud agents (v3)

**Status:** v3, approved by Nano 2026-12-02 (DECISIONS.md `token-broker`; Let Em Loose `D~lel:general:token-broker-placement-auth`). Hostname, host operator and the dependency list are open. Not built.

## Summary
A small service on its own host holds a GitHub App private key. A cloud agent session asks it for a 1-hour installation token scoped to one repo, so the session's `git push` and PRs are authored by the App bot instead of `baileyrd` (Nano's own account, which cloud sessions use today).

## Decisions so far
- Cloud agents get an App identity through a self-hosted broker (Nano, 2026-12-02, mem_2ff2eb7f6793431081f1bbb9dc709d1a).
- Separate host, not the orch host (Nano, 2026-12-02, mem_6801a31042c94514ad5d07e0fad0cc06).
- No board-grant check in v1 (Nano, 2026-12-02, option a on the review's first blocker).
- Answers Q88 on placement (separate service). Q88's text in `docs/projects/let-em-loose/handoff/OPEN_QUESTIONS.md` still says the broker checks the board grant, so update it when this lands.

## Supersedes / unchanged
Supersedes `docs/projects/millwright/g1-identity.md` answer 1 and option b (App key as a cloud environment secret). Unchanged: g1 option a (cloud Claude never approves on GitHub; comment only), g1 answers 4-5 (ruleset change, tests A-E), and the 2026-11-30 decision mem_0bd0cada58534c8d8a1185ecbe194690.

## Terms
- **Broker:** this service. **Bearer:** the secret a session sends to the broker. **Family:** an agent family with one App (v1: `claude`).
- **Network secret:** a credential saved on a cloud environment (`request_credential`). The environment's outbound HTTPS proxy adds it as a header to requests for one host, so the session never reads the value.
- **Ask-first:** AGENTS.md's list of changes that need Nano's OK first (new crate or dependency, allowlist host, environment change).
- **Option a:** g1 option a, above.

## Flow
session -> (proxy adds bearer header) -> broker -> GitHub `POST /app/installations/{id}/access_tokens` -> token returns the same way -> session runs `git` with it.

## Problem
Local agents mint App tokens with `Use-AgentIdentity.ps1` (on branch `claude/pensive-hamilton-sfsxj1`; verified on PR #2055, mem_5c6ee9b5232947d7901ba559422680c6; it lives outside this tree). Cloud sessions can't: a network secret only injects a header, so it can't sign an App JWT, and an environment variable would expose the key to every command and user of the environment.

## Scope (v1)
Includes: one family (`claude`), one repo (`Rusty-Mill/rusty_mill`), one App, App-bot authorship of pushes and PRs.
Excludes: MCP-tool actions (still `baileyrd`), approvals (option a), other families, repos, a board check.
**NEW preconditions before the broker is switched on:** (1) the g1 answer-4 ruleset is live (1 required approval, last-push approval), so a token alone can't merge anything; (2) g1 test E has run. `pull_requests: write` lets the App approve PRs, so if App approvals count, add a ruleset or CODEOWNERS control that excludes the `claude` App's approvals, or record it as an accepted risk.
Alternatives considered: keep option a with local runners pushing (rejected: cloud authorship stays `baileyrd`); a serverless function or script on an existing always-on box (cheaper than a new host; Nano chose a separate host, so the work order should state the cost difference and the host's operator).

## What it buys
Over an env-var key: the key never enters the environment, the token covers one repo for at most 1 h, and a kill switch stops new tokens. It does not stop a session holding the bearer from minting. Worst case: a holder gets 30 write tokens an hour (at most 10 live) for the one allowlisted repo, and can push branches and open PRs; with the ruleset precondition it can't merge unreviewed.

## Placement
Own small service on its own host. Not orch (1571 §4: processes sharing orch's uid can read its keys; orch has no TLS server today), not the BBP host (no credential role), not Mill Board (a board compromise would become a repo-write compromise).
Mint code: none exists yet. 1571 §3 is design only. The work order says where it lives (new broker crate first; orch's minter reuses it later) and compares RS256 signing options: add to `rusty_oauth` (verify only today), build on `rusty_rsa`/`rusty_pk`, or the vendored `jsonwebtoken`.

## Auth (v1)
One bearer per cloud environment, stored on the broker as a hash. Boundary: bearer + `(family, repo)` allowlist + fixed permissions + 1 h TTL + limits. No `agent_id`/`agent_key` is trusted (any connector sign-in can self-register one).
Later: a board-signed, card-bound assertion once repo-level grants exist (`crates/apps/rusty_mill_board/docs/repos-and-agent-permissions-design.md`, "Not implemented yet").

## Token rules
- **NEW:** every mint sends `repositories:["<name>"]` and the `permissions` object from config (contents write, pull requests write, checks read, metadata read). Without them GitHub issues a token for every repo the App is installed on at full permissions. A test checks the GitHub response.
- TTL is GitHub's 1 h maximum. No broker revoke endpoint. **NEW:** the client helper calls GitHub `DELETE /installation/token` with its own token at session end where it can; otherwise the token expires.
- Limits: 30 mints per hour and 10 live tokens per bearer. Tracked in memory; a restart resets them (accepted). Accepted risk: the bearer is shared, so one looping session exhausts the caps and other sessions fall back to comment-only. A per-`agent`-label soft cap is a work-order option.
- Kill switch: stops new mints; outstanding tokens expire within 1 h.

## Key custody
Separate host, administered by Nano only, no agent on it; dedicated uid; PEM mode 0600. **NEW:** the broker uses its own key on the same App (GitHub allows several), so it can be revoked without affecting local agents, and the key lives on one host. Rotate by adding a new key then deleting the old. Compromise: delete the broker's key in GitHub, rotate the bearer, restart. Recovery depends on Nano being available to regenerate a key.

## Audit and alert
One JSON line per mint or refusal: time, bearer name, repo, `agent` label, result, token hash prefix; never the token. **NEW:** forwarded off-host or append-only, so a host compromise can't rewrite it. Retention and the alert reader: Nano decides (below).

## Failure behaviour
Broker unreachable or erroring: the client helper fails closed (no token, no push). The session falls back to option a (comment only). This is discipline only: the broker cannot stop the GitHub MCP tools acting as `baileyrd`. Pushing as `baileyrd` needs Nano's per-session OK, labelled in the PR body.

## Reachability and TLS
Needs a public hostname on the cloud environment's network allowlist (ask-first). `rusty_tls` has a server side (`TlsAcceptor`, sync; an async adapter behind the `rusty-tokio` feature), so the broker can terminate TLS itself with no reverse proxy, subject to the same ask-first dependency gate as Q76. The broker does: `rusty_serve::Server::with_accept_wrapper` wraps each accepted socket in `rusty_tls::TlsAcceptor` (config `tls_cert_path`, `tls_key_path`); an external terminator (`behind_tls_terminator`) stays allowed. No extra hop to operate.

## Work order carries (not decided here)
Config file format and validation, request check order and `bad_request` rules, rate-limit algorithm, GitHub JWT claims and mint mapping, error-to-client-action table, audit schema, client helper interface and bot author identity, crate name and dependency list, deployment, test assertions with an injectable fake GitHub URL.

## Ask Nano
1. Hostname and host operator; or choose the cheaper serverless/existing-box option.
2. G1 already covers this in `PRIORITIES.md` (mill_board: "G1, then B1"), or add a row?
3. OK the preconditions (ruleset live, test E run)?
4. Limits 30/h and 10 live; audit retention 90 days; who reads the 80% alert and by what channel; where the audit log is forwarded.
5. Approve the dependency list when the work order proposes it.
