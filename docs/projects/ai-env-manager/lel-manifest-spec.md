# LEL manifest: format spec (v1)

Status: decided by Nano 2026-12-07 (six answers, below), docs only; checked against baileyrd/Factory `domains.json`, `lens.json` and `knowledge/digests/` (2026-12-07). Unblocks the manifest piece of Let Em Loose #723 (D186: the
composition's project layer is `DOMAIN.md` plus the Ai Env Manager manifest). Nano's six answers
are logged `[stated]` as D49-D54 in `handoff/DECISIONS.md`; the rest of the format is D55 `[default]`.

## What the repo already settles

The manifest is **small on purpose**, because three Factory files already own the rest:

| Concern | Owner today | Manifest |
|---|---|---|
| Lens ids, prompts, providers, models, `context_tokens`, may_post | Factory `lens.json` (D135) | refers to lens ids only |
| Domain token → knowledge, digests, standards files | Factory `domains.json` (D391-D393) | refers to tokens only |
| Tool allow/deny per lens, enforced | Factory `lens-policies/<lens>.toml`, gateway (#1378, merged) | nothing: no tools field in v1 |

So a manifest names no files and no model bindings. Digests need no listing: `domains.json`
already lists a digest (`knowledge/digests/<stem>.md`, 4 KiB cap, D393) after each full file, and
the composer drops a full file over the cap (`Text::OverCap`). Listing files twice would let the
manifest and the map disagree.

## 1. File, location, encoding

`lel.manifest.json` at the **root of the target repo**, beside `DOMAIN.md` (D186). UTF-8, JSON, at
most 64 KiB (the same cap as `domains.json`). JSON because `lens.json` and `domains.json` are
JSON and orch parses them with `rusty_json`: no new dependency (D12). The first key is
`"version": 1` (integer). An unknown version, unknown key, duplicate lens id or wrong type is an
error, not a warning. A missing file is not an error: it means today's behaviour (no manifest layer).

## 2. Schema

```text
{
  "version": 1,                         // required
  "budget": {                           // optional; absent = orch defaults
    "prompt_bytes": 32768,              //   everything composed beyond the lens prompt (Limits.total_bytes)
    "file_bytes":   8192                //   per file (Limits.file_bytes)
  },
  "lenses": [                           // required, 1 or more
    {
      "id": "architect",                // required; must exist in lens.json
      "domains": ["rust", "terminal"]   // required, 1-8 tokens; must exist in domains.json
    }
  ]
}
```

Meaning:

- **Domains a lens may load.** The question's claim domains (1-8, union over referenced claims)
  intersected with the lens's `domains`. Only that set reaches `compose::select`. A domain outside
  it loads nothing, even if the claim carries it.
- **A lens not listed** composes its prompt and `DOMAIN.md` only: no knowledge, no standards.
  Once a manifest exists, loading is opt-in per lens (fail closed).
- **Files** come from `domains.json` through the existing catalog adapter. Nothing in the
  manifest names a path, so it cannot point outside the Factory root.

## 3. Model bindings

**Not in the manifest.** Provider, model and `context_tokens` live in Factory `lens.json`
(`providers`, per-lens `models`), as shipped under #1123. A second copy would drift. The only
size control the manifest adds is `budget`, because `lens run` always uses `Limits::default()`
today (Q94 noted this). It defaults to the current 32 KiB total and 8 KiB per file.

## 4. Handoff to orch: a file on disk

Ai Env Manager writes `lel.manifest.json` into the target repo; orch reads it. Preferred over MCP
or HTTP: orch already reads `domains.json` and `DOMAIN.md` as confined files, a file diffs and
reviews as a PR, and MCP/HTTP add a runtime dependency with a single consumer.

Port, in `rusty_orch/src/lens/port.rs` (pure, no I/O). It stays out of `orch-lens` so that
`rusty_orch` is orch's only crate depending on `ai_env_manifest` (one app-to-app edge, D52):

```rust
pub trait ManifestSource { fn load(&self) -> Result<Option<Manifest>, String>; }
```

One adapter, `FileManifest`, in `rusty_orch/src/lens/manifest.rs` beside `catalog.rs`, reading through
`rusty_confined_fs::open_for_read` as the catalog does (no symlink below the repo root, regular
file, byte cap). It runs once at `Catalog::open`, so a bad manifest fails before any call.

## 5. Ownership and validation

- **LEL owns the content.** A target repo's manifest changes by PR in that repo, reviewed like code.
- **Ai Env Manager owns the schema and the check.** A small crate (proposed
  `ai_env_manifest`, only `rusty_json`, pure) holds `Manifest`, `parse` and `check`. Ai Env
  Manager's `aienv manifest check [--factory DIR] [FILE]` calls it; orch calls the same `check`
  at load, so CI and runtime cannot disagree. Orch **fails closed**: any error means no
  composition for that run, logged with the file and rule.
- **No separate JSON Schema file.** The Rust check is the single source of truth; a schema would
  be a second one to keep in step and nothing consumes it.

`check` rules (each an error unless marked):

1. valid JSON, `version == 1`, no unknown key, no duplicate lens id, size ≤ 64 KiB;
2. every lens `id` exists in `lens.json`; every domain token exists in `domains.json`;
3. `budget.file_bytes` ≤ `budget.prompt_bytes`, both > 0;
4. per lens, over **every allowed domain**, the files that fit `file_bytes`, plus the composer's
   own overhead (each section and path heading, separators: `Draft::size` in `orch-lens/src/compose.rs`)
   and the target repo's `DOMAIN.md` size, sum to at most `prompt_bytes` (worst case, so no
   question can hit `TooLarge`). The caller passes the `DOMAIN.md` size as a fact, as it does file sizes;
5. warning: a knowledge file over `file_bytes` with no digest after it (it will be dropped).

## 6. Example

Two lenses, two domains. Checked against baileyrd/Factory `domains.json` (34 tokens): `rust` and `terminal` exist, and the example's worst-case in-cap sum for `architect` is about 10 KB (digests 4040 and 3963 bytes, `standards/rust.md` 1985), well under 32 KiB.

```json
{
  "version": 1,
  "budget": { "prompt_bytes": 32768, "file_bytes": 8192 },
  "lenses": [
    {
      "id": "architect",
      "domains": ["rust", "terminal"]
    },
    {
      "id": "adversary",
      "domains": ["rust"]
    }
  ]
}
```

With this file a claim tagged `["rust", "terminal", "gpu"]` composes for `architect` from `rust`
and `terminal` (digest plus standards each), for `adversary` from `rust` only, and `gpu` loads
for neither. `research` and `operator`, absent from the file, get the lens prompt and `DOMAIN.md`.

## Decided (Nano, 2026-12-07)

1. Bindings stay in `lens.json` only; a per-project override is a second call site that does not exist yet.
2. No `tools` field in v1: #1378 is done through the gateway and nothing would read it.
3. No `context_tokens` check in `check` for now.
4. `check` lives in a new crate `ai_env_manifest` under Ai Env Manager (`rusty_json` only); orch depends on it. This is the app-to-app dependency edge.
5. A lens not listed gets no knowledge or standards (fail safe).
6. No manifest path flag yet.
