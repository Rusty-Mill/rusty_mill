# #1412 spike: Claude subscription login through the gateway (D321, D322)

Let Em Loose, 2026-11-30. Status: **run 2026-12-02: pass, with gateway gaps**
(D~lel:1412:gateway-oauth-spike-result). Nano approved this one live-token spike
on 2026-11-30 (decision card `cmsg_014AqbZs58L565hMV2pFkCX55cYcF9R2m6TcpcABNfD4wN`,
option a) and asked for it to be run on BaileyAi on 2026-12-02 (thread message
`cmsg_014AqbZs58L565hMV2pFkCX5DkakrXSvjVMfCwQG481ppS`). The approved run is used
up: no other step that touches the live login is approved. S4 waits for a gateway
slice that closes the beta-header merge, a reloadable key and token refresh; see
that entry for the result and the ask-first items.

## Why

726-sandbox-design §9.5 sends the jailed CLI's model traffic through the
gateway, and the gateway holds the provider login, so the jail holds none.
Whether the Claude CLI's **subscription** login (OAuth, not an API key) works
through a gateway on a base URL is unverified. S4 depends on the answer.

## What it must answer

1. **Route.** The Claude CLI speaks Anthropic's own Messages API
   (`POST /v1/messages`, streamed), not OpenAI's. Can `rusty_agent_gateway`
   forward it to `api.anthropic.com` over TLS? The `ai` backend takes OpenAI
   requests, so a `host` backend or a pass-through mode may be needed. Which
   configuration works, if any?
2. **Credential.** Can the gateway put the subscription's OAuth bearer on
   each upstream request, replacing whatever the client sent
   (`backendAuth: key`), with the CLI holding no login at all?
3. **Refresh.** The access token expires. What happens when it does, and
   what would the gateway need to refresh it?
4. **The CLI side.** With `ANTHROPIC_BASE_URL` pointed at the gateway and no
   login in its config dir, does `claude -p "say ok"` answer?

## Paste-ready prompt (Nano runs this in Claude Code on BaileyAi)

```text
Spike for Let Em Loose #1412 (approved by me, one run): can the Claude CLI's
subscription login work through rusty_agent_gateway on a base URL?

Rules:
- Never print, log, paste or commit the OAuth token or ~/.claude/.credentials.json.
  Refer to it only by path. Redact any header value that holds it.
- Bind the gateway to 127.0.0.1 only. Use a temporary directory such as
  /tmp/lel-1412-spike for every file. No systemd unit, no change outside that
  directory, no sysctl, no firewall change.
- Use a scratch CLAUDE_CONFIG_DIR with no credentials in it for the client CLI.
- At the end, delete /tmp/lel-1412-spike, including any file that held the token,
  and stop every process you started.

Steps:
1. Build rusty_agent_gateway from the rusty_mill repo at origin/main
   (crates/apps/rusty_agent_gateway). Read its README sections "Proxying",
   "The LLM gateway" and "TLS" to choose a route that forwards Anthropic's
   native POST /v1/messages (streaming) to https://api.anthropic.com.
2. Write a gateway config in /tmp/lel-1412-spike that injects the access token
   from ~/.claude/.credentials.json as the upstream Authorization bearer
   (copy the value into a 0600 file in that directory without printing it),
   plus the anthropic-beta header the subscription needs, if any.
3. Run: CLAUDE_CONFIG_DIR=/tmp/lel-1412-spike/cli ANTHROPIC_BASE_URL=http://127.0.0.1:<port>
   claude -p "say ok". Capture the exit code and the first line of output only.
4. Note how the access token's expiry is recorded in the credentials file
   (field names only, not values) and what refreshing it would take.

Paste back, in this shape:
- route: <the config shape that worked, with the token redacted, or "none">
- cli_answer: pass | fail (<first error line>)
- auth_header: what the upstream needed (names only)
- refresh: what you found
- gateway_gaps: any feature rusty_agent_gateway lacked
- cleanup: done (dir removed, processes stopped)
```

## After the run

Paste the reply into the #1412 thread. The let-em-loose expert records the
result. S4 (orch writing `net` and pointing the CLI at the gateway) starts only
on a pass, or after a gateway slice that closes the gaps the spike finds.
