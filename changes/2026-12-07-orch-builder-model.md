---
category: Fixed
changelog: `rusty_orch builder run` passes the config's `claude-cli` model to the builder as `ANTHROPIC_MODEL`.
---
## 2026-12-07 - orch: builders ask for the configured model

- **Fixed:** `rusty_orch builder run` sets `ANTHROPIC_MODEL` in the builder's `jail.json` to the `model` of the lens config's one `claude-cli` provider (D~lel:1412:builder-model, a [default]). In the first gateway toy run on 2026-12-07 (task `toy-1412b`), both builders failed about 30 s in. The CLI had no login to take a default from, and its built-in `claude-sonnet-4-5-20250929` got a 404 through the gateway. Auth itself passed: no 401, and both tokens were revoked. A config with no `claude-cli` provider, more than one, or one without `model` is refused before admission.
- **Second run (toy-1412c, same day):** `claude-code-acp` 0.16.2 ignored `ANTHROPIC_MODEL`. At session start it sets the model from its settings, or else from the first model in its list. orch now also writes `settings.json` with `{"model": ...}` into the session's config dir. That dir now holds only that file, and still no login.
- **Decision record:** D~lel:1412:first-gateway-run-result (D362 item 6(iii) is not yet passed, and nothing is reverted), D~lel:1412:builder-model, and D~lel:1412:toy-run-candidate-check. All three are pending ids, to be stamped before queueing.
- **Tests:** `write_settings` writes the model, and refuses a missing dir. The e2e probe sees only `settings.json` in the config dir, naming `opus`. `jail_file` carries the model. `builder_model` covers the happy path, and refuses a config with no model, with two `claude-cli` providers, or with only a codex provider. The confined e2e checks that the agent sees `ANTHROPIC_MODEL=opus`.
