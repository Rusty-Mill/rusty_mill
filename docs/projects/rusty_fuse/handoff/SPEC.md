# rusty_fuse — spec
Design chat: unknown (claude.ai chat, 2026-11-19; link not found by search) · remind-me tag `rusty_fuse`
Owner: Nano (`baileyrd`) — the person whose words count as `[stated]`
Tags: [stated] [agreed] [default] [open].
Reference (not binding): `../design.md`, condensed from the Claude Doc "Sovereign cross-platform userspace filesystem: design" rev 24, https://claude.ai/artifact/Shrtmm4Ubn68pRAh33it4D. The doc is the full text and holds the architecture diagram, which no export carried.

## Intent
Nano wants one sovereign, cross-platform userspace filesystem: a backend written once, mounted on Windows, Linux and macOS, with no third-party kernel code and no third-party userspace library by default on Linux and macOS (ADR-0002); ~~on Windows the default build carries the WinFsp driver (D25, reverses D7 there)~~ (superseded by D1169, D1176, D1177: the Windows default build is the plain NTFS folder mirror (D22), and ProjFS and WinFsp are optional, feature-gated adapters, WinFsp first (D1176, D1177); D7 holds on every default build). Sovereignty-first because of NIPR/SIPR constraints. [stated]

## Scope
- In: a pure `Filesystem` port (read core) plus `Writable`; one native adapter per OS; a conformance suite; a reference passthrough backend. [agreed]
- In, order: Windows first, then Linux, macOS last and low priority. [stated: D1, D4] ~~Windows (WinFsp, D24/D25; ProjFS only if spike #1613 shows no divergence)~~ Superseded by D1169, D1176, D1177: the Windows default build is the plain NTFS folder mirror (D22), and ProjFS and WinFsp are optional, feature-gated adapters, WinFsp first (D1176, D1177); ProjFS only if spike #1613 passes.
- Out: kernel drivers; full POSIX on in-box Windows; FreeBSD and other targets; async API; network filesystem protocols. [default]
- Deferred until a named consumer: `Xattrs`, `Locks`, cancellation, local-file leases. [default] ~~The WinFsp adapter is no longer deferred to a consumer: it is the first Windows adapter and default (D24, D25).~~ Superseded by D1169, D1176, D1177: WinFsp is not deferred to a consumer, but it is optional and off by default; the Windows default build is the plain NTFS folder mirror (D22), and ProjFS and WinFsp are optional, feature-gated adapters, WinFsp first (D1176, D1177).

## Constraints
- Name `rusty_fuse`; family under `crates/libs/storage/rusty_fuse/` [stated: D3]. Code and docs layout follow ADR-0003: libs depend only on foundation and platform.
- `fusermount3` is acceptable on Linux as a Tier T dependency with a plan to migrate away [stated: D2]; ADR-0002 Tier T needs an owner, a first-party seam and a tracked milestone (owner: the Phase 3 card owner, milestone D15 replacement 1 [stated: D1240]).
- Port crate has no OS calls and no `unsafe`; all `unsafe` lives in each adapter's `sys` module. [default]
- ProjFS cleanup evicts verified clean, provider-owned cache only; local changes are preserved; never imply secure erasure [default: D16].
- Do not depend on the `fsk` crate; design reference only [default: D8].
- Nano's standing rules apply: ports-and-adapters, minimal dependencies, no async unless real I/O concurrency, tests for non-trivial logic. [stated]

## Shape
```
backend (memfs, passthrough, first real backend [stated: D1096])
        │ implements
   rusty_fuse (port: Filesystem, Writable; no OS calls)
   ┌──────────┬───────────────┬───────────────┐
 _linux     _projfs         _fskit          _winfsp (_winfsp and _projfs: optional, feature-gated)
 /dev/fuse  ProjectedFSLib   Swift ext +
 + codec    via rusty_win32  Unix-socket bridge
        rusty_fuse_mount (facade, picks adapter by target OS)
```
Superseded in this sketch: `_winfsp` as the Windows default (D25). Current, D1169, D1176, D1177: the Windows default build is the plain NTFS folder mirror (D22), and ProjFS and WinFsp are optional, feature-gated adapters, WinFsp first (D1176, D1177); `_projfs` only if spike #1613 passes.
Port, adapters, crate layout, phases: `../design.md`.

## Delivery plan [default, ordering Windows-first is stated]
0 spikes (ProjFS, `/dev/fuse`) · 1 port + Windows read-only (~~WinFsp first per D24/D25~~ superseded by D1169, D1176, D1177: default build is the NTFS folder mirror (D22); optional WinFsp adapter first, ProjFS only if spike #1613 passes) · 2 Linux read-only · 3 Linux read-write + first fusermount3 replacement · 4 on demand · 5 macOS.

## Acceptance — first slice
- [ ] Phase 0: ProjFS hello-world mount through `rusty_win32::dynlib` on Nano's Windows machine; go or no-go recorded.
- [x] Phase 0: `/dev/fuse` hello-world through `rusty_libc` on a Linux host; go or no-go recorded; CI feasibility known. Go: D20 (spike `fuse_hello`, via `rusty_libc`). Feasibility: the 2026-12-10 cloud and GitHub-runner logs (Q12). Ticked by D1239. The Linux real-mount tests skip unless root and `/dev/fuse`, so no CI job runs them yet; conformance mounts in CI stay open under Q12.
- [ ] Phase 0 (ProjFS): confirm cache-state names and non-forcing delete behaviour; test clean hydration versus local changes: eviction removes a clean hydrated file and leaves an edited file, a locally created file, a changed-metadata file and a locally deleted entry untouched.
- [ ] Phase 1 starts only after the first real backend is named (OPEN_QUESTIONS Q1). Named 2026-12-13 (D1096); the writable mount is card #1795 (D1108).
- [ ] Pre-Q1 slice (D22): port read core, memfs plus conformance, and read-only passthrough on a plain folder (D23); no mount, no ProjFS. It narrows the item above for this slice only; Q1 stayed open until D1096.

## Recording decisions and questions
- The log is remind-me, project `rusty_fuse` (AGENTS.md "Decisions and questions"; Mill Board #1712). Decisions and questions are added there with `decision_ref: "next"` or `question_ref: "next"`; the expert does it (`.claude/agents/rusty-fuse-expert.md`).
- [DECISIONS.md](DECISIONS.md) and [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md) are generated on the remind-me host by `rusty-remind-me export --template decisions --project rusty_fuse` and `rusty-remind-me export --template questions --project rusty_fuse`. Never edit them: change the log, regenerate, and commit the new file in a PR.
- Each ends with a seal over its bytes; check it with `sed '$d' FILE | sha256sum` against the hash on the last line (CI: `.github/scripts/check_export_seals.sh`, rows in `docs/projects/packs.tsv`). A daily host timer (rusty-remind-me `scripts/check_export_drift.sh`) reports a file that has fallen behind the log; the expert then requests a regeneration.
- Superseded decisions are hidden by the export. Answered questions from before the switch, and notes the export does not carry (D16 provenance), are frozen in [QUESTIONS-legacy.md](QUESTIONS-legacy.md).
- Decisions that govern this pack but are logged under project `virtualized_markdown`, so they do not appear in DECISIONS.md: D1096 (first real backend, answers rusty_fuse Q1; `mem_29eb7563d0c3470eb23d7aede16f65e3`), D1108 (start card #1795; `mem_446284f48b7d4ca4a6e611baa4583ae8`), D1109 (`mem_3a743811275542a28dae9e1309fc16a1`), D1110 (`mem_063cd1eea43645179cc685b9956dc4ab`), D1111 (`mem_cca5198faf5e4e70bdb9ba34ecdc08c1`) and D1112 (`mem_1de6e6c81ecd4970b56b0e1bc50c72f6`), the writable-mount decisions for card #1795.
