---
category: Added
changelog: MCP crates support the Skills extension (io.modelcontextprotocol/skills) - servers publish Agent Skills as skill:// resources with skills/list and skills/get, and the client lists and gets them (#2080).
---
## 2026-12-02 - MCP Skills extension (io.modelcontextprotocol/skills)

- **Added:** `rusty_mcp_proto::skill`, the extension's wire types (`Skill`, `SkillFiles`, `SkillResource`, `ListSkillsResult`, `GetSkillParams`, `GetSkillResult`) and helpers for skill paths and Agent Skills names.
- **Added:** `rusty_mcp_server` serves skills: `ServedSkill::new` checks a skill against the extension's rules and computes its `sha256:` digests, and `ServerBuilder::skill` exposes each file as a `skill://` resource, declares the extension in `server/discover`, and answers `skills/list` (paginated, cache hints) and `skills/get` (`-32602` for an unknown URI). Digests match the extension spec's example byte for byte.
- **Added:** `rusty_mcp_client_native` `Client::list_skills` and `Client::get_skill`, also on `AsyncClient`.
- **Changed:** `rusty_mcp_server` depends on the first-party `rusty_rsa` (no dependencies, MSRV 1.70) for SHA-256 digests.
- **Changed:** the `rusty_mcp_client_native` stdio transport accepts lines up to 32 MiB (was 8 MiB), so reading a skill file near the 16 MiB limit is not dropped.
- **Known limitations:** the frontmatter is passed in as JSON, not parsed from `SKILL.md` (no YAML parser in these crates), so the caller keeps the two in agreement. `resources/directory/read` and dynamic skills are not implemented.
