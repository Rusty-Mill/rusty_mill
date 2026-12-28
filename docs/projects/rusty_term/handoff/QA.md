# Implementer Q&A — rusty_term (with rusty_mux)
Harvested packs start empty. `rusty-term-expert` adds a question here only when it was actually asked and answered from sources, with its tag and source.

## Where do regression tests for the uncapped WriteConsoleInput queue (D56) go?
Asked 2026-11-03 (smoke test). **In-module `#[cfg(test)]` tests**, next to the code: `Queue` tests in `src/input.rs` `mod tests` (beside `the_queue_drops_the_oldest_past_the_cap_and_streams_repeats`), console-level WriteConsoleInput tests in `src/console/read.rs` `mod tests` (beside `terminal_input_past_the_cap_displaces_the_oldest_written_records`). `tests/` holds only Windows end-to-end `OwnPty` runs; `Queue`, `MAX_RECORDS` and `mod input` are crate-private, so an integration test would need a public API change (a Nano gate). Tag: answered.
Source: `docs/projects/term/conhost/design.md` §3.3 "Tests and adapters"; `crates/libs/ui/rusty_conhost/src/input.rs:23,778,913`; `src/lib.rs:30`; `tests/own_pty.rs:1-3`.

## What constrains an O11 first-run screen's layout, telemetry and copy?
Asked 2026-11-04. **Layout and look** are GUI design: no `rusty-term-design-expert` file exists, so they escalate to Nano (D10). **Telemetry**: none; mux C09 "no telemetry" and CHARTER "no hidden egress" (the importers and agent detection read local files only). **Copy and behaviour**: STYLEGUIDE UX rules (copy never overclaims, one-line descriptions of at most 80 characters, keyboard first with Enter/Esc, quiet back-out, platform-matched labels, missing data offers a way to get it). Tag: answered.
Source: D10; `docs/projects/mux/CAPABILITIES.md` C09; `docs/projects/mux/CHARTER.md:7,21`; `docs/projects/term/STYLEGUIDE.md` "UX rules".

## May O11 setup's Skip write anything, such as the commented config template?
Asked 2026-11-04 (PR #1471). **No.** Skip writes nothing (D65): every back-out (Esc, the setup tab's ×, the settings toggle) restores the exact opening values and makes no file or directory writes. A missing config stays missing, so automatic setup returns on the next plain launch (D67) until Finish runs once. Finish is unchanged and writes only values changed from defaults. A Skip that created the template was an interim on #1471 before head 464076c09. The pack never recorded it, and it is not a decision. An explicit "Create a config template" action is a possible later follow-up (Q18), not part of #1471. Tag: answered; D65 is `[stated]`, and the relayed confirmation below adds no new row.
Source: D65 (primary: Nano, "Yes on O11", 2026-11-04 11:44:41Z); D67. Confirmation relayed by reviewer DottiusMaximus in PR #1471 issue comment 6639089600 (2026-11-04 18:46:12Z). It quotes his own conversation with Nano and is not a GitHub comment written by Nano: Assistant: "I recommend **Skip leaves files untouched**, as originally decided. It's the least surprising behavior and avoids creating or overwriting a config when someone just wants to get started. We can offer 'Create a config template' as a separate explicit action later. Want me to follow that approach for #1471?" Owner: "Yes".

## What constrains O2 hook status (precedence, sandbox, typing into agent panes)?
Asked 2026-11-04 (O2 thread). **Precedence**: D79 (hooks win, OSC fills in), detailed by D81. **Sandbox**: BBP-confined agents cannot reach the mux socket, so their status comes only as OSC 7501 on the pty (term ROADMAP arc 4); `agent hook --event` must fail silent and fast, and a block with no hook records falls back to OSC by itself. **Hook output**: `agent hook` prints only inside a block (mux DECISIONS 2026-10-27 C34), and an event run must print nothing (Claude Code adds `UserPromptSubmit`/`SessionStart` stdout to the model's context). **Outside-repo writes**: C39 writes "a skill and a session-start hook, and nothing else"; new hook entries are K4 writes needing Nano's confirmation on the PR (D80). **Who may report**: any client on the owner-only socket, as for C33 renames (D35); the shared-mode restriction (Q13, card 507) should cover `terminal.report-status` too. **Typing into agent panes**: no constraint; status is display only and pty input is unchanged. That decision is Let Em Loose's to record, not this pack's. **Clean room**: read Orca's README for the rule; copy no Orca code (Q3 open for the mux). Tag: answered.
Source: D79, D80, D81; `docs/projects/term/ROADMAP.md:59-64`; mux DECISIONS 2026-10-27 (C34), 2026-11-01 (C39); D35; OPEN_QUESTIONS Q3, Q13.

## What can the mux do today toward hosting Let Em Loose agents (fd-fed blocks, adopted ptys, watch-only attach, env strip, Windows remote attach)?
Asked 2026-11-04 (LEL mux-hosted agents design, decision card cmsg_01WgyiM31RsSnZTgNuPX2VE4MQRCC8E9wvaXezDJg8oqev). **No fd passing**: nothing in `rusty_mux` uses SCM_RIGHTS; every block is a server-spawned program on a server-opened PTY (`server/src/state.rs` `BlockRt{pty, process}`; `server/src/pty/linux.rs` `spawn`), so there is no program-less, fd-fed or adopted-PTY block. **Env**: a block always gets the server's environment plus `RUSTY_MUX_{SESSION,WINDOW,BLOCK,SOCKET}` (`pty/mod.rs` `command`; `state.rs` `block_env`); `Launch` carries only program, args and cwd (`proto/src/message.rs` `Launch`, `Features::LAUNCH` bit 11), so env control is a new field and Features bit. **Close**: SIGHUP to the program's process group, SIGKILL after 1 s (`pty/mod.rs` `GRACE`; `linux.rs` `reap`); dropping a block (server stop) kills its group. **Watch-only**: core `attach` takes no lease (`core/src/mux.rs` `attach`/`acquire_lease`); the TUI asks for the lease on focus (`tui/src/main.rs` ~2966), so a no-lease watch is client-side only, but nothing stops another local client taking a free lease (C33 local rules; C46 ownership not started). **Windows**: the `rusty-mux` client builds on Windows but `--ssh` is Unix only (`tui/src/main.rs` ~851), UDP needs `--ssh`, and rusty_term does not link the mux client (D22). Tag: answered.
Source: code paths above on main 2026-11-04; D22, D27; `docs/projects/mux/CAPABILITIES.md` C33, C46.

## What must the mux add for orch-owned agent blocks (Let Em Loose option C)?
Asked 2026-11-04 (after Nano's "Option C. Agents get mux-hosted ptys.", thread msg cmsg_01WgyiM31RsSnZTgNuPX2VE42EMPL7EXicY3bTWURHCCkG, 23:51Z). None of the eight pieces exists. Exact env and SCM_RIGHTS fds, signal/close-without-kill, server-enforced input-off with owner-granted leases and an input-batch stream, hold-on-exit, and remote attach from rusty_term are all new wire (next free `Features` bit 33, D27) and server work. A program that survives a mux restart is out of reach without fd handoff: C45 restores only sessions, not running programs. The display block is an ordinary viewer program today. Owner identity has nothing to rest on: C46 is not started and SO_PEERCRED gives only a uid. Each piece is a new capability row and a wire change, so it needs Nano's go (D36, D37). Tag: answered (inventory); building is escalated.
Source: `server/src/state.rs` `exited` (~1538 closes the block on exit), `hang_up`; `core/src/mux.rs:899` `acquire_lease`; `server/src/lib.rs:185,236` `peer_cred`; `server/src/login.rs` module doc; `proto/src/message.rs:165` (bit 32 last); `docs/projects/mux/CAPABILITIES.md` C26, C45, C46; D22, D27, D36, D37, D41, D42, D44, D46.

## Does arc 2 S2's mux mode already have rules for focus, leases and resize?
Asked 2026-11-06 (arc 2 thread, S2 port check). **Yes**: the attach client follows the window's shared server focus and tells the server when it moves it (C41, `Features::FOCUS` bit 28); it holds the lease of the focused block only and releases the rest; it resizes only the focused block, which needs the lease; the server's terminal answers DA/DSR, so the client must not. Layout is server-owned (D28). Recorded for S2 as D101/D102. Tag: answered.
Source: mux DECISIONS 2026-10-28 (C12 attach client), 2026-11-02 (C41 server-side focus, C41 attach client); D28; `crates/apps/rusty_mux/crates/server/src/state.rs:1676`.
## Does F6 Reattach (MoveBlock) need a new Features bit for the GUI, and how does it learn which blocks are detached?
Asked 2026-11-06 (arc 2 S4 planning). **No new bit**: `MoveBlock`, `DetachBlock`, `SwapBlocks`, `ResizeSplit` and `MoveWindow` are gated by `Features::LAYOUT_EDIT` (bit 27), which `attach::CONTROL` already asks for, and `GUI` is `CONTROL` plus more, so the GUI already negotiates it (intersection; an old server grants less and the chip then stays hidden). **Detached**: a block whose `Entry::Block.window` is the window but which is absent from that window's `Entry::Window.layout`; live, a `LayoutChanged` that drops a block not preceded by its `BlockClosed` (the server sends `BlockClosed` before the `LayoutChanged` it causes) means it was detached; `BlockCreated` carries its window. There is no detach event. Tag: answered.
Source: `crates/apps/rusty_mux/crates/proto/src/message.rs:133-139,297-308,481-494`; `crates/apps/rusty_mux/crates/client/src/attach.rs:26-35`; `crates/apps/rusty_mux/crates/gui/src/source.rs:47-54`; `crates/apps/rusty_mux/crates/core/src/event.rs:44-55,148-151`.

## On an orphaned block (C46), what happens to its input lease, and may a non-owner take the lease of an owned block before C77?
Asked 2026-11-06 (C46/C77 build thread). **Orphaned:** nobody may type, so the lease is cleared when the block orphans and `AcquireLease`/`Input` are refused; every grant ends and no new grant is possible. **Owned, before C77:** C46 alone does not gate the lease; C77's `Launch.input` defaults to `open` (today's behaviour), so only an `owner-only` block refuses a lease without a grant. Tag: answered.
Source: D85; AGENT-HOSTING.md C46 "Owner gone past the grace", C77 "Shape".

## Is FreeBSD in C69's scope?
Asked 2026-11-06 (C69 thread). **No**: Nano answered "Q8 not now" to FreeBSD as a server target; C69 covers Linux and Windows. Tag: answered (recorded as D130, ticks Q10).
Source: `docs/projects/term/ROADMAP.md:104` (Nano, project thread, 2026-11-04 12:22Z); CAPABILITIES.md:94.

## Is UDP its own address kind in a C35 saved host?
Asked 2026-11-10 (card #280). **No**: every UDP association starts over the SSH control connection (`OpenDatagram` through the forward; the key travels only inside SSH), so UDP is an upgrade of an `ssh` address. The address carries an optional `udp_host` (the `--udp-host` override), and long-lived clients use UDP as `--ssh` does. ctl calls never use UDP. Tag: answered from sources (recorded as D176).
Source: `docs/projects/mux/UDP-TRANSPORT.md` "Bootstrap" 1-5, decision 3; `crates/apps/rusty_mux/crates/tui/src/main.rs:31-47`.

## Can the TUI's ssh and UDP reconnect tests be ported to Windows? (card #1423)
Asked 2026-11-12. **No, not yet**: `rusty-mux --ssh` on Windows returns "--ssh is supported on Unix only for now", and the shared SSH forward (`Forward`, `args`, `private_dir`) is cfg(unix), so those tests stay in the Linux-only `lifecycle.rs` until `--ssh` exists on Windows. Port only the scripted-server tests; the layout and host are D209 and D210, as amended by D211.
Source: `crates/apps/rusty_mux/crates/tui/src/main.rs:794-797`; D196.

## Does the TUI byte oracle hold under our Windows host? (card #1423, D209/D211)
Asked 2026-11-12 (PR #1629, green in manual ci.yml run 43149413399 on 4d945c578). **Yes, with one known difference**: the host first sends its `PREAMBLE` (`?9001h?1004h`), and sends each of those again right after the client turns it off (`?9001l`, `?1004l`). The harness (`host::as_sent`) strips exactly those bytes, and nothing else.
Source: `crates/libs/ui/rusty_conhost/src/console.rs:47-50`; PR #1629, as reported by the card #1423 thread.

## Is it fine that C76's `SignalBlock` reaches only the program's own process group? (PR #1633)
Asked 2026-11-12 (PR #1633 review 5880140593, reviewer question). **Yes, by design.** `SignalBlock` signals the spawned program's own process group through `kill_tree`; jobs a job-control shell puts in their own groups, and anything that calls `setsid`, are not reached. The mux is not orch's way to end an agent: orch owns the end grace and kills through the session's cgroup, and the mux never kills an agent on its own (D87 `[stated]`). `ReleaseBlock` is sent only after the cgroup is empty. `SignalBlock` is for signalling the agent program itself (for example `term`, `int`, `stop`/`cont`); it is not meant to clean up a whole tree. If a block-wide signal is ever wanted, it would be a new row (cgroup or session reach). Tag: answered.
Source: `docs/projects/mux/AGENT-HOSTING.md` §C76 ("orch owns the end grace and kills through the cgroup"; "It signals the program's own process group through the existing pidfd-safe `kill_tree`"; "orch sends `ReleaseBlock` only after the cgroup is empty"); D87; mux DECISIONS 2026-11-12 (C76).

## What does "shared mode" mean in C26, and what does a personal server do with another user's connection today? (card #274)
Asked 2026-11-12 (Arc 1, card #274 plan). **Sources only:** C26 says "shared mode (one server, several accounts, where C33 must be restricted)". Today a personal server's `peer_check` admits only its own uid and gives every client that principal (`server/src/lib.rs:238-251,273-280`); another principal reaches a server only by login mode's forwarded preface, trusted from the front door's uid (`serve_forwarded`, `lib.rs:215-236`). C33 is restricted (D166); takeover needs the client's own principal (`state.rs:789-806`). What is not sourced: who a shared server admits on its socket, and what each principal sees or may type. Those were escalated to Nano, not decided. Tag: answered from sources, escalations open.
Source: CAPABILITIES C25, C26, C33; D164, D166, D231; mux DECISIONS 2026-11-01.

## Did Nano confirm the shared-mode access model on PR #1650? (card #274)
Asked 2026-11-13. Yes: Nano commented on PR #1650 (comment 6841530923, 2026-11-13T01:57Z) agreeing to the allowlist file, everyone-sees-everything `list` for the first slice, and creator-held input lease with explicit grants for others. That confirms D232 as written; D233 is not covered by that comment.
Source: DECISIONS D232, D234.

## What did Nano answer on the three TLS-LISTENER.md questions (card #506, PR #1656)?
Asked 2026-11-13. Nano answered "Recommend" to all three: (1) tailnet path (C27) first, TLS listener after (D235); (2) user-supplied certificate and key with client-side fingerprint pinning, no generator (D236); (3) 256-bit random tokens, stored hashed, shown once, rotated and revoked by `rusty-mux-ctl` (D237). Confirmed by Nano 2026-11-17 in the project thread (D319), which is the statement Dottius needs (D37). Tag: stated.
Source: D235; D236; D237; D319; `docs/projects/mux/TLS-LISTENER.md`.

## What did Nano answer on the six MESH.md questions (C80, own mesh)?
Asked 2026-11-13. Nano concurred with the recommendations, with comments on 2 (Tailscale stays a supported option) and 6 (Windows is a priority): spike A go (D248); Option A, Tailscale kept (D249); lift non-goal after spike A, own hub only (D250); `ts-hub` crate (D251); keep boringtun (D252); Windows priority, spike A-W needs its own go (D253).
Source: D248-D253; `docs/projects/mux/MESH.md`.

## Is spike A-W started, and is the rusty_tailscale crate move part of it?
Asked 2026-11-13. A-W has Nano's go (D254), on a throwaway branch with no merge. The 13-crate move to `crates/libs/` (Q60, D233) stays a separate step (D255); Q60 stays open.
Source: D254; D255; D253; `docs/projects/mux/MESH.md`.

## Is the mesh client dial path a go, and what did the spikes show?
Asked 2026-11-13. Dial path has a go, tagged `[default]` because it came by the coordinator's relay with no Nano message id; Nano should confirm on the PR (D256). Spikes A-W, A and dial passed on throwaway branches; two bug fixes and the Windows reactor idle spin are open and need their own PRs and go (D257; Q61-Q63). D255 stands.
Source: D256; D257; D255; `docs/projects/mux/MESH.md`.

## Is the TLS listener (#506) slice 1 gated, and what can it build without a `rusty_tls` change?
Asked 2026-11-13 after Nano's "A" (start #506). "A" is the row-start go (D235); D236 says a `rusty_tls` fingerprint-pin change "is asked for separately", so that change stays an owner gate. Slice 1 is the server side (generic `conn::run` already done by C27, `--tls-cert`/`--tls-key`, `TlsAcceptor`, token frame and `rusty-mux-ctl token`), using in-workspace `rusty_sha2` (SHA-256), `rusty_base64` and `rusty_rand`; no third-party dependency. Client pinning waits for the separate go. Next free D id on main: D258.
Source: D235; D236; D237; `docs/projects/mux/TLS-LISTENER.md`; `crates/libs/net/rusty_tls/src/trust.rs`.

## What does PAM login mode check, and how does a refusal look?
Asked 2026-11-14 (#1460). Account checks only (`pam_acct_mgmt` on the target account, for every principal source); never passwords; sessions deferred because account servers outlive the front door. Off unless `--pam`; fails closed; a refusal is a closed socket plus a stderr line, no wire change (D266). The dependency is loaded with dlopen at run time, no link and no `-dev` package (Nano, D267 [stated]); the session scope stays open (Q65).
Source: D266; D267; D233; D39; mux `RISKS.md` R17; `REX-DELTA.md` R8/D9; `crates/apps/rusty_mux/crates/server/src/login.rs` `admit`.

## Does UDP work for login-mode account servers?
Not yet; it is a go (D268) with a design note first (PR #1689). The front door only passes `--udp ADDR:LO-HI`; each account server binds the first free port itself and starts without UDP when the range is full. Tailnet principals are refused `OpenDatagram`; account servers use `--udp-idle 3600`; no wire change (D269, Q66).
Source: D268; D269; D45; mux `UDP-ACCOUNTS.md`, `SHARED-MODE.md`; `crates/apps/rusty_mux/crates/server/src/main.rs` (250-258).

## How should hub failover (H8) promote and advertise standbys?
Asked 2026-11-16. Manual promotion by restarting the standby with `--promote`, refused while the active still answers unless `--force`; an extra MapResponse field lists standby URLs, set by `--advertise-standby`; the test kills the active mid-transfer and checks existing pair, new join and a still-revoked machine. The replication channel is a shared secret over `/replicate` with the Noise key in the snapshot (Q67, D275).
Source: D274; D275; MESH.md stage 4; hub-build-plan.md H8.

## Where does the TUI workspace tree live and what does the first go cover?
Asked 2026-11-24 (card #1573, order item 2). The go ("Go, go") covers the TUI tree over `terminal.workspace-list` only; stat, touched-by and new wire need their own go. The tree is a read-only modal overlay opened by prefix `e`, built from a pure model first (PR #1853); copy path, cd in a block and open in an editor are later questions.
Source: D349; D337; D340; D343; D348; `tui/src/keys.rs`; `tui/src/find.rs`.

## How does open-in-editor get the workspace root?
Asked 2026-11-27 (card #1573). Nano chose to scope a server-side root first (D377, decision card cmsg_017MoLbtrGAAcyE1PVPZXuN691eJ44uMWoe2tYaF32xEXQ). That is a design note only: no wire until a later go and the owner gate. D376's "no wire" interim for the editor no longer holds; the editor action stays unbuilt. Candidate shapes are in Q108.
Source: D377; D376; D375; `server/src/state.rs` launched()/create_block; `server/src/listing.rs` Workspace::spawn_cwd.

## Which first-party crates can supply inflate and SHA-1 for workspace attribution?
Asked 2026-11-28 (card #1573, D381). SHA-1: `rusty_sha1` (`crates/foundation/rusty_sha1`, `sha1()` and an incremental hasher), already used by `rusty_git`. Inflate: no crate does it yet. `rusty_compress` (`crates/foundation/rusty_compress/src/lib.rs`) decompresses only stored DEFLATE blocks and has no zlib wrapper; `rusty_git::zlib` wraps it, so it reads only objects `rusty_git` wrote. `rusty_git::index` accepts index v2 only (`index.rs` version check); there is no v3/v4, no packfile and no alternates reading. Real git objects are Huffman-compressed, so reading them needs new inflate code (Q109). Agent worktrees are clones with `objects/info/alternates` to the base (726-sandbox-design.md §7, per-session layout), so base objects live in the base's object store, loose or packed. The mux crates under `crates/apps/rusty_mux` depend on none of these three today.
Source: D381; Q109; the paths above; 726-sandbox-design.md §7.

## Where does the attribution reader live, and in what order is it built?
Asked 2026-11-28 (card #1573, D382). Inflate goes in `rusty_compress`; the pack, alternates and index v3/v4 reader goes as new modules in `rusty_git`, not a new crate (owner gate). Order: (1) `rusty_compress` inflate, (2) `rusty_git` reader, (3) mux server call and the new `Features` bit.
Source: D382; D381; Q109.

## Does the C58 hub in the GUI need a wire bit?
Asked 2026-11-30 (card #687). Expected no: one control connection per server, each lists its own sessions through the existing List and events (D109), and grouping, host names and the unreachable state are client-side. Not a decision row on the wire question: it stays a client-side design. Q122 is answered (D417) and the GUI visuals are recorded in gui-design D102. The GUI implementation is not part of the CLI-only `list --all-hosts` PR (#2043).
Source: D109; D110; D180; D416; D417; gui-design D102.

## What constrains the C15 web client's decoder, renderer, input and reconnect (card #284)?
Asked 2026-11-30. Decoder reuses `rusty_mux_proto` `screen` and `rusty_term_core` as wasm, no `wasm-bindgen` (D440); canvas cell grid, not xterm.js (D441); input and reconnect follow D44, D46, D83, D120, no predictive echo in slice 1 (D442). Transport is C56 (card #685), not built here. Open owner calls: Q113.
Source: D440; D441; D442; D23; D11; D10.

## Does anything forbid the GUI spawning a helper process (LEL board feed, card #1416 slice 3)?
Asked 2026-12-04. No. D146/D159 removed the GUI's local-shell *tab* path (local mode), not process spawning: the GUI already starts `notify` children (`gui/window.rs:8743-8766`), the URL opener (`gui/window.rs:8658-8672`), the motion helper (`gui/motion.rs:86`) and an auto-started `rusty-mux-server` (`rusty_mux_client::autostart`, `CREATE_NO_WINDOW` at `autostart.rs:108`). The feed's own choices are D461 and D462. Std `Command` only, no new dependency (D23). The auto-started server inherits the GUI's whole environment and its blocks inherit the server's, so any secret in the GUI's environment reaches shell blocks; how the board token reaches the client is settled by D460 (token in the GUI's environment, stripped from every other child the GUI starts).
Source: D146; D159; D23; D461; D462; D460; `crates/apps/rusty_mux/crates/client/src/autostart.rs:80-110`; QA "What can the mux do today toward hosting Let Em Loose agents" (block env = server env).

## How does a GUI entry for archived runs behave in code (C84, card #1570)?
Asked 2026-12-04. Behaviour only; where the entry sits and how it looks is gui-design's call (route to `rusty-term-design-expert`). Offer it only when the server grants `Features::ARCHIVE_REPLAY` (bit 60, which implies `ARCHIVE`). Rows come from `ArchiveList` (0x32: `ID WHEN EXIT SENSITIVE CARD LABEL`, newest first, 1000 rows then a `+` paging line). Opening one sends `ArchiveReplay` (0x34) with the focused window and its size; the reply is Created(Block) like create-block. Show the server's refusal text as is, such as a sensitive record on a shared server (D391). The replay block is not restored after a restart (D392).
Source: D390; D391; D392; `crates/apps/rusty_mux/crates/proto/src/message.rs` `ArchiveList`, `ArchiveReplay`, `Features::ARCHIVE_REPLAY`.

## C57 remote pairing and the GUI QR: what is decided (card #686)?
Asked 2026-12-07. Sources only. Slices 1-3 merged (#2065, #2101, #2119). D511 is local-only: the TUI `pair` action wraps `rusty-mux-ctl pair --yes` on the server's host; over SSH or the bridge it waits, because remote ctl on the client's behalf is a new surface (D227). No row decides a remote case, a wire message or a Features bit for it (that would be an owner gate). The GUI QR has no gui-design row; D511 said it waits for C59, whose slice 1 is done with "no GUI page yet" (CAPABILITIES C57, C59). Free ids on 2026-12-07 (main and open PRs): D514-D569, Q137+, Features bit hi(2) (lo 0-63 and hi(1) KEYMAP are used). Tag: answered from sources, remote case escalated.
Source: D511; D227; D229; PAIRING.md P3, slice 3; CAPABILITIES.md C57, C59.

Update 2026-12-07: the remote case was answered by Nano (D515, tap at 12:44:48Z): run `rusty-mux-ctl pair` on the server host over ssh/bridge (D229), no new wire message. Nano's "Go" at 12:41:02Z is D514. No Q was recorded for the escalation, so none to tick.

## How is the mux decision log frozen at the end of card #1712?
Asked 2026-12-27. **One header line under the title**, no other change to the rows: frozen, no new rows, new mux decisions logged in remind-me under `rusty_term` and shown in this pack's generated DECISIONS.md. It is not generated and not added to `docs/projects/packs.tsv` (no seal), and `rusty_mux` stays unregistered. A capability row's *Proposed* row (D37) is a `rusty_term` log entry from now on, as the last mux row already was (D1217). Tag: answered.
Source: rusty-remind-me D248 (mem_83346da1e31f47df825868821fa009fa), `docs/design/pack-switch-plan.md` §3 step 6; SPEC.md § Recording decisions and questions.
