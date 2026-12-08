# C66: block plugins and a block SDK

Design for card #695 (REX-APP D1 to D4). **Accepted in part.** Nano answered Q130 and Q131 (2026-12-07, pack D606, D607): the SDK crate is `rusty_mux_block` and the first version is unsandboxed. Slice 2's SDK, host and sample are built (below); the server wiring (slice 1) is not. Ids D600 to D609 and Q130 to
Q134 are reserved for this card in the rusty_term pack.

## What a plugin is

Today every block is a terminal: the server forks a program on a pty and runs its output through
the VT engine. A **block plugin** is an executable that implements a *block type* other than
`terminal`. The server starts one process per block of that type. The process has no pty; its
stdin and stdout are a **control channel** that carries typed frames. Whatever it draws, it
draws as VT bytes that the server feeds into the block's grid, so every client (TUI, GUI,
web) shows a plugin block with no new rendering path. Beyond drawing, a plugin declares
**methods** (`TYPE.verb`) that clients and agents call through the existing
`BlockCall`, and **events** it raises.

This is the "program-less feed block" AGENT-HOSTING defers, plus a method surface and discovery.
A program that wants a real pty stays a terminal block (C75 launch).

## Why stdio, not an fd

C75 passes extra descriptors, but AF_UNIX descriptor passing is refused on Windows (AGENT-HOSTING
"Windows"). Stdio works on both. It also makes the SDK trivial to use from any language, and a
plugin can be run by hand against a test harness.

## Protocol (control channel)

Frames use the same shape as the mux wire (`u32` length, `u8` type, fields) over `rusty_wire`, so there is no new third-party dependency. They are the SDK's own types, not `Message` variants, so the mux wire is untouched until slice 1. Version byte first; an unknown frame type is skipped, as
in the wire's field rule.

| Direction | Frame | Meaning |
|---|---|---|
| plugin to server | `Hello {sdk, name, version}` | first frame, within 5 s |
| plugin to server | `Describe {type, title, methods[], events[]}` | the type's catalog; methods use the C17 `Method` and `Param` shapes, so `api list`, `api describe`, `api llms` and the MCP tools list them with no extra code |
| plugin to server | `Draw {bytes}` | VT output for the block's grid |
| plugin to server | `Reply {call, ok, value or code+reason}` | answer to a `Call` |
| plugin to server | `Event {name, value}` | becomes `Event::BlockStatus`-style plugin event to attached clients |
| plugin to server | `Exit {code}` | block ends (held under C78 if launched with `hold`) |
| server to plugin | `Welcome {block, size, owner}` | after `Hello` |
| server to plugin | `Input {bytes}` | typing from the lease holder (C77 gate applies before the plugin sees it) |
| server to plugin | `Resize {size}` | block size changed |
| server to plugin | `Call {call, method, args}` | a `BlockCall` of `TYPE.verb`; args already checked against the plugin's own `Describe` |
| server to plugin | `Close {}` | hang up; a plugin has 2 s, then it is killed (as D87 for owned blocks) |

A plugin that sends `Draw` before `Describe`, a malformed frame, or a frame over 1 MiB is
killed and its block ends with a reason. Calls are answered in any order; the server holds at
most 64 open calls per block and answers `Failed` with `Code::LimitReached` past that.

## Discovery and configuration

Plugins are declared in the server config (`[[plugin]] name, exec, args, env, cwd`), read at
start and on `rusty-mux-ctl plugin reload`. No directory scan: the server only runs what the
owner wrote down. At load the server runs `exec --describe` once, with a 5 s limit and the
same stdio frames, to learn the type's `Describe` without starting a block. Types then show in
`rusty-mux-ctl block types` (D4; the built-in `terminal` is listed too) and in the catalog.
Launching: `Launch.program` stays for terminals; a new `Launch.block_type: Option<String>`
(field number from main when built) picks a plugin type. The server refuses an unknown type.

Hot reload (D1) is `plugin reload`: new blocks use the new definition, running blocks keep
their process until closed. No source reloading; the owner restarts or reloads on purpose.

## Trust and limits

A plugin is code the owner configured, running as the server's principal's account, with the
launching client's environment rules from C75 (`env` is exact; nothing inherited unless
declared). It is **not sandboxed in v1**: sandboxing is per-platform work (seccomp, Landlock,
job objects) and a false promise is worse than none. The doc and `plugin list` say so. What the
server does enforce: frame and call limits above, `Draw` rate (same token bucket as input,
C23), the block's `--scrollback` cap, ownership and lease rules unchanged (C46, C77), audit
lines for plugin start, exit and every call (C23 audit log).

## The SDK

One crate, `rusty_mux_block` (proposed name, Q130): the frame types, a `Plugin` trait
(`describe`, `call`, `input`, `resize`) and `serve(plugin)`, which runs the loop on stdio.
It depends only on `rusty_mux_proto` and `rusty_mux_core` (types), no async runtime: a
plugin is a plain blocking loop, which keeps samples small. The process side, `Host` (spawn, handshake, calls, deadlines, kill), is in the same crate: it has no server internals, and the crate's tests need it. The server's slice 1 wraps it.

## Built so far

**SDK (#2173, merged).** `crates/apps/rusty_mux/crates/block`: the frames and codec, `Plugin` and `serve`/`run` (with `--describe`), `Host`, and the `rusty-mux-block-counter` sample.

**Server wiring, slice 1 (Nano: "Go", 2026-12-07 15:55Z; pack D608, D609).**
- **Wire.** `Features::BLOCK_PLUGINS` (second word, `1 << 8`) and `Launch.block_type` (field 85). The server grants the bit only when started with a plugin; a client's "older server" notice does not count it, as for UDP. `rusty-mux-ctl create-block --type NAME` and `split-block --type NAME` (and the MCP tools) come from the catalog's new optional `type` parameter.
- **Configuration.** `rusty-mux-server --plugin NAME=ABSOLUTE_PATH`, repeatable. A name is 1 to 32 lowercase letters, digits or `-`; the path is never searched in `PATH`; a type named twice is refused; the front door takes none. The config file's `[[plugin]]` table and `plugin reload` are slice 3.
- **A launch of a type** is refused without the bit, for an unknown type, and with a `program`, `cwd`, `env`, `fds`, `workspace_of` or owner-only input (a type's block has none of those). `own`, `hold` and `agent` work.
- **Running.** The plugin starts on a thread of its own (the server's thread never waits on it); a failure to start, a broken protocol or a silent plugin ends the block with `plugin failed: REASON` on its screen. `Draw` goes through the same path as a PTY's output, so grid, status, clients and the store see it unchanged. Typing and resizes are sent as frames, up to 20 ms late. The plugin's `Exit` ends the block, or leaves it read-only if launched with `hold`. Closing the block, or the server stopping, hangs the plugin up.
- **Restart.** A plugin block is saved and comes back read-only with its screen, like a block whose program ended; it is not started again, and a server without the plugin still restores it.

**Slice 2:** a `BlockCall` of `TYPE.verb` on a plugin's block runs the plugin's described method, for the lease holder, off the server's thread; a method the plugin did not describe is refused by the host without being sent. Arguments travel as text (a byte argument is refused). The static catalog does not list them yet.

**Slice 3:** at most 64 open calls per block (past that, `limit_reached` and an audit line `plugin-calls`), and a plugin that draws faster than the input-rate budget (C23, one bucket per block) is ended with `plugin failed: it draws faster than the rate limit`: ended, not slowed, since its notes queue without bound.

**Slice 5:** `block-types` (D611): one request, type 0x3b, gated by `BLOCK_PLUGINS`, answers a text listing of each plugin's types, methods and events. It starts the plugins together for their `Describe` (2 s each at most), strips control characters, and cuts the text at 256 KiB.

**Slice 7:** events (D612). A plugin's described events reach only clients that negotiate `PLUGIN_EVENTS` (second word, `1 << 9`, offered with `BLOCK_PLUGINS`) as event kind 39, `plugin-event` in ctl and in rules; an undescribed event is dropped, the value is cut to 1024 characters and cleaned, and events share the drawing budget.

**Not yet:** `Describe` entries inside the static catalog (`api list`), `plugin reload` and `plugin list`.

**Slice 6:** audit lines `plugin-start` (block, type, client), `plugin-call` (block, method, client; never the arguments, and the method only when the plugin described it, else `-`, since any other name is client input) and `plugin-end` (block, type, how: `exit`, `failed`, `rate-limit`, `closed` or `stopped`; a stopping server records it at once, as the pumps may not run again).

**Config file (slice 4):** the config's `server.plugins` object (`{"counter": "/abs/path"}`; JSON, like the rest of the file, so not `[[plugin]]`) names plugins beside `--plugin`; the flag wins for a type named in both. It is read at start and on `reload-config`, so a reload changes which types new blocks may use. `rusty_mux_script::Defaults` gains a `plugins` field (public API). Owner-only input is refused rather than half-supported, and a plugin that exits before the first `Welcome` shows only its failure line.

## Slices

1. (Built.) Protocol, host module, `Launch.block_type`, `Describe` into the catalog, `block types`.
   Wire: new `Features` bit (second word, next free from main) and one Launch field.
2. The SDK crate and one sample plugin (`counter`: draws a number, `counter.add`, `counter.get`),
   with tests: host against the sample, a malformed-frame plugin, a hung plugin, a plugin
   that exits, and a call flood.
3. `plugin reload`, `plugin list`, audit lines, docs.

Each slice is its own PR after the owner's go. Windows: slice 1 and 2 build there (stdio only).

## Decisions proposed

- **D600** Plugins are processes with a stdio control channel and no pty; output is VT bytes.
- **D601** Frames reuse the mux wire's codec; no new dependency.
- **D602** Methods are declared as C17 catalog entries so every existing front end lists them.
- **D603** Discovery by config plus `--describe`, no directory scan; `plugin reload` is the hot reload.
- **D604** No sandbox in v1, stated plainly; limits and audit are enforced.
- **D605** One new crate (the SDK, now `rusty_mux_block`, D606); the process-running `Host` lives in it, and the server wires it in slice 1.
- **D606** Crate name `rusty_mux_block` (Q130, Nano).
- **D607** First version unsandboxed and labelled so (Q131, Nano); Landlock is a later slice.

## Open questions

- **Q130** (answered D606) Name of the SDK crate: `rusty_mux_block` (recommended: matches
  `rusty_mux_*`, and the term "block" is already the unit), or `rusty_mux_plugin`.
- **Q131** (answered D607) Is no sandbox in v1 acceptable, or should slice 1 wait for a Linux Landlock profile?
  Recommended: ship unsandboxed, labelled, add Landlock as a later slice.
- **Q132** Should a plugin be able to draw something other than VT (a typed cell grid, images)?
  Recommended: no, VT only; C53 graphics already travel as VT.
- **Q133** Is the second built-in type D3 (`onboarding`) wanted? Recommended: no; it is a Rex
  product screen, not a capability.
