---
category: Added
changelog: rusty_agent_gateway serves Let Em Loose skill packs as `skill://` resources from a Factory checkout's `domains.json`, filtered by each token's lens policy (#1381, D270, D271).
---
## 2026-11-29 - Gateway: skill packs served per lens

- **Added:** `lelPolicy.factory`, an optional Factory checkout. At startup the gateway reads `<factory>/domains.json` and the knowledge and standards files it lists per domain token. Each token is a skill pack, served as `skill://<token>/<path>` resources with the pack's sha256 digest in `_meta` (`lel.pack_digest`). Without `factory`, nothing changes.
- **Added:** a token lists and reads only the packs its verified lens policy names in `[skills].packs`. A read outside them gets the same answer as a missing file. Guardrails see skill listings and reads like any other.
- **Security:** the map and every listed file must resolve, links followed, to a regular file inside the canonical Factory root, and sizes are bounded before allocation (map 1 MiB, file 64 KiB, catalog 4096 files and 16 MiB). A missing or malformed `domains.json`, an unknown entry key, a path or link that would leave the checkout, or a bad file stops startup; no partial catalog is served. The root is trusted config and must not change while the gateway starts. Upstream prompts and resources stay hidden on lens-policy routes. A pack a policy names but the map lacks serves nothing and is logged once.
- **Known limitations:** the catalog is a startup snapshot; restart to reload. No real packs exist until Factory's `domains.json` lands (#723 slice 4).
