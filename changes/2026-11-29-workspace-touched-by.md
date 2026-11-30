---
category: Added
changelog: A new block method terminal.workspace-touched-by tells which files of a block's own workspace differ from its HEAD, read as data with no git run, so an agent's block can be answered. It is behind the new Features bit 59, WORKSPACE_ATTRIBUTION.
---
## 2026-11-29 - Per-block workspace attribution (#1573 slice 3, D381)

- **Added (wire):** `Features::WORKSPACE_ATTRIBUTION` (bit 59) and the block method `terminal.workspace-touched-by` (`rusty-mux-ctl`, MCP, the schema catalog). It answers `.` then `.Y<TAB>PATH` lines: `M` the content or kind differs from `HEAD`, `D` in `HEAD` and gone, `A` staged in the index but not in `HEAD`. Old peers do not see the method; a server that grants the bit grants `WORKSPACE_STATUS` and `WORKSPACE` too.
- **Added (server):** the call walks the held workspace with `O_NOFOLLOW` at every step, opens files without following links or waiting on pipes, and hashes every file `HEAD` has (size and time never rule a file out). No `git` runs and nothing the tree names is executed, so it answers for an agent's block, which `terminal.workspace-touched` still refuses (D372). Lease holder only, Linux only, refused after a restart (D347). A 4 s deadline, 200,000 entries, 128 MiB hashed and a 256 KiB reply: over any of them is a refusal, never a partial list.
- **Added (server, confinement):** every read of the repository (`HEAD`, refs, `packed-refs`, loose objects, packs, the index) goes through one confined file system under the held `.git` and spends one shared budget and the same 4 s deadline. A link, a `..` or an external alternate is refused with "the repository reaches outside the workspace, which is not read". A clone made with an alternates link to a base repository is therefore refused for now (Q111).
- **Added (rusty_git):** an `Fs` trait and `Budget::shared`, `objects::read_object_in`, `Index::read_in` for callers that read a repository they do not trust; the plain entry points are unchanged.
- **Added (rusty_git):** `rusty_git::head::head_files` reads `HEAD`'s tree as data (loose, packed or detached `HEAD`; refs held under `refs/`), within limits.
- **Changed (dependencies):** `rusty_mux_server` depends on `rusty_git` (a path dependency inside the workspace; one line in `Cargo.lock`, no third-party crate).
- **Gate:** per-agent badges in a client wait on Q111 and a positive check on the supported builder layout; the method does not answer on today's alternates layout.
- **Known limitations:** untracked files are not shown; a commit hides a change, as `git status` is moved by one; renames show as delete plus add; a tracked file that became a directory is `M`; the executable bit is not compared; submodules are skipped; no client uses the call yet (the TUI and GUI badges are a later slice).
