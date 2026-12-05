---
category: Removed
changelog: Removed rusty_ibm_acp (IBM/BeeAI Agent Communication Protocol); nothing depended on it, and it was the largest remaining axum user.
---
## 2026-12-05 - Remove rusty_ibm_acp

- **Removed:** `crates/libs/protocol/rusty_ibm_acp`, the IBM/BeeAI Agent *Communication* Protocol v0.2.0 crate (formerly `rusty_acp`, not Zed's Agent *Client* Protocol). Nano decided on 2026-11-05 to archive it instead of migrating it off axum (Mill Board #136, parent #35). No workspace member depended on it. Its source stays in git history. This drops one of the last axum users, plus the dependencies only it pulled in (`redis`, `backon`, `metrics`, and a second `criterion`). `serde_norway` is now used only by frozen Nexus crates, so it joins the cargo-shear `ignored` list next to the other Nexus-only dependencies.
- **Known limitations:** research notes under `docs/research/` still name `rusty_acp`, because they describe the workspace as it was. `docs/WORKSPACE-ATLAS.html` was not regenerated.
