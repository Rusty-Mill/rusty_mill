# ADR-0014: WinFsp is a Tier A runtime driver for `rusty_fuse` on Windows

Status: Proposed (draft for owner and DottiusMaximus review; no WinFsp code lands until Accepted)
Date: 2026-12-10

Paperwork required by rusty_fuse D25 and Q15, Mill Board #1590. Decisions D24/D25 are cited, not restated; their text is in remind-me and `docs/projects/rusty_fuse/handoff/DECISIONS.md`.

## Context

`rusty_fuse` serves one backend on three OSes. On Windows the first adapter is WinFsp (D24), on the default build (D25). WinFsp is a third-party kernel driver plus user-mode DLL. ADR-0002 defines "external" as a crates.io or git dependency, and `rusty_fuse_winfsp` will have none: it binds `winfsp-x64.dll` at run time through `rusty_win32::dynlib` (design.md § Reuse) and declares the FSP C structs itself. The driver is nonetheless an external, third-party, kernel-mode dependency of the shipped product, which is the case Tier A exists for. This ADR classifies it explicitly so it is not an unreviewed exception to "no third-party kernel code" (D7, still true on Linux and macOS).

## Decision (proposed)

Record WinFsp as a **Tier A** integration under ADR-0002 with these terms.

| Field | Value |
| --- | --- |
| Crate | `rusty_fuse_winfsp` (new, Windows-only adapter; all `unsafe` in its `sys` module) |
| Manifest tier | Cargo graph stays Tier S: zero external crates. The Tier A claim is about the driver. |
| Owner | The repository owner |
| First-party seam | The `rusty_fuse` port (`Filesystem`, `Writable`). Backends never import `rusty_fuse_winfsp`; the facade `rusty_fuse_mount` picks the adapter by target OS. |
| Binding | Run-time only (`LoadLibrary` of `winfsp-x64.dll`, a64 on ARM64). No import library, no static link, no WinFsp header or source copied into the repo. A machine without WinFsp gets a typed `DriverMissing` error, not a crash. |
| Distribution | The workspace never redistributes WinFsp. Users install the unmodified installer from the WinFsp project (winget `WinFsp.WinFsp`, or the project's release). |
| Exit | Delete one adapter crate. The port, `memfs`, conformance and passthrough are unaffected. ProjFS (#1613) or an in-house driver remain possible replacements. |

### Licence fit (verified against WinFsp `License.txt`, 2026-12-10; not legal advice)

WinFsp is GPLv3 with a FLOSS exception. The exception permits linking the WinFsp DLL and distributing the unmodified installer when the software:

1. is under a licence meeting the Free Software Definition or the Open Source Definition. The workspace licence is `MIT OR Apache-2.0` (root `Cargo.toml`), which meets both. **Fit.**
2. shows the notice "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos" and a link to the WinFsp repository in its UI and user-facing docs. **Obligation:** the adapter's README, the `rusty_fuse_mount` docs and any mount CLI `--version`/`about` output carry it. A test asserts the string is present.
3. is not linked or distributed with proprietary software. **Open risk:** any proprietary product that links or ships `rusty_fuse_winfsp` is outside the exception and needs WinFsp's commercial licence (vendor contact is in `License.txt`; price is the vendor's to quote). The owner must say whether any shipping profile that includes the mount is, or will be, proprietary. Until answered, `rusty_fuse_winfsp` is excluded from any such profile.

Static linking and modified DLLs are not covered by the exception; this design does neither.

### NIPR/SIPR approvability (Q2, Q15): not decided here

Nothing in this repo can establish approvability. It needs the approving authority for each target network. What this ADR does is make the evidence cheap to collect: `spikes/winfsp_trial/preflight.ps1` records the installed WinFsp version, the Authenticode signer and SHA-256 of the DLL and `.sys`, the driver service state, and whether ProjFS is enabled, on a machine Nano runs it on. The report goes to the approver as the technical package. A kernel driver install needs admin; the adapter itself needs none.

### Conditions before code lands

- [ ] Owner Accepts this ADR (or amends it).
- [ ] Owner answers the proprietary-shipping question above.
- [ ] `preflight.ps1` run on Nano's Windows machine; report attached to #1590.
- [ ] `deny.toml` / `check_workspace_deps.py` unchanged: the adapter adds no crate, so no allowlist entry is needed.
- [ ] First adapter PR is gated by a Cargo feature `winfsp` (default on for `cfg(windows)` per D25, off elsewhere), so non-Windows CI never builds it.

## Alternatives

- **ProjFS default.** In-box, no third-party driver, but hydrates content to disk and keeps it, so a local edit is a second source of truth, against Nano's single-authoritative-source rule (2026-12-09). Stays a candidate only if #1613 shows safe hydrate-then-evict.
- **Dokan.** Same licence and approvability class (third-party kernel driver) with a smaller community; no gain over WinFsp.
- **Own kernel driver.** Out of scope (kernel drivers are Out in SPEC).
- **Feature-gated, off by default (D24 as first written).** Superseded by D25.

## Consequences

- The Windows default build needs the driver for `mount_rw`; without it the facade reports `DriverMissing` and callers can fall back to `export`.
- Linux and macOS defaults stay free of third-party kernel code and userspace libraries.
- Any "dependency-free" claim for the Windows build must say "except the WinFsp driver".
