# Open questions: ai-env-manager

Generated from remind-me on 2026-12-19 by `rusty-remind-me export --template questions --project ai-env-manager`; do not hand-edit.
Q1001 and up are global; lower numbers are this project's legacy numbers.

- [ ] Q5 (n until M0 code): Is Windows first-class from M0 (junction fallback tested in CI), or macOS and Linux first? — interim: Windows in M0 CI, since Nano's main machine is Windows (rusty_term/condrv work) and the fallback is the hard part
- [ ] Q6 (y): Blocking: y for M3. How are key md files managed: link whole files (like skills), or compose named sections into a tool's CLAUDE.md/AGENTS.md? Composition edits files we don't own (D6, D8). — interim: catalog-only for md entries; no writes
- [ ] Q8 (n): Is the source doc's recommendation (D3–D9) accepted? remind-me records it as "pending Nano's review". — interim: rows stay [default]
- [ ] Q9 (n): Sources not read: the doc's embedded architecture diagram (dropped on export; the ASCII sketch in SPEC.md replaces it); the teardown spec on `baileyrd/reverse` branch `claude/project-thread-rni80a` (`targets/skills-manager-2.2.0/spec.md`, outside this session's GitHub scope); the Skills Manager and Skills Desktop breakdown artifacts (`KktUuhC1eFPVrefKYJGPzc`, `2sPPUqZevip7az3NBjWhjP`). — interim: the pack relies on the recommendation doc only. Commit the teardown spec here before M0 if implementers need its path table
- [ ] Q10 (n until M1): Confirm the layouts of `skill_pack` and `expert_agents` (baileyrd/Expert-Agents), which D18 treats as a source of skills and a source of agent prompts. Both repos are outside the session's GitHub scope and were not read. — interim: assumed folder-per-entry sources, linked in place (D5); verify when the sources milestone (M1) starts
<!-- remind-me sha256:772b0535b0f462c7509af9262ed7fabd1d8689800c14e00b0c5dbc39488ba9f6; verify: sed '$d' FILE | sha256sum -->
