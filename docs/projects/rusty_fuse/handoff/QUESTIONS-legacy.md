# rusty_fuse: answered questions and pack history (frozen)

Frozen on 2026-12-18 by Mill Board #1712 (rusty-remind-me D248), when
[DECISIONS.md](DECISIONS.md) and [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md) became
generated exports of the remind-me log (project `rusty_fuse`). This file keeps,
unedited, what the hand-written files held and the exports do not: the answered
legacy questions, a memory checkpoint, and notes on decision rows. Do not add to
this file. Open questions live in remind-me and are listed in OPEN_QUESTIONS.md;
how to record new ones is in [SPEC.md](SPEC.md) § Recording decisions and questions.

## Answered legacy questions

Moved unedited from `handoff/OPEN_QUESTIONS.md` on `main` (last hand-written
version, before commit 5e56db30). Their answers are decisions in the log; the
numbers they cite are legacy `rusty_fuse` numbers except D1096 and D1108, which
are global (see SPEC.md for why those two do not appear in DECISIONS.md).

- [x] Q1 → D1096 (2026-11-20, y for Phase 1): What is the first real backend, and does it need provider-owned writes on Windows (which would pull WinFsp, Tier A, into Phase 2)? Candidates already in the workspace: `rusty_git` tree, `rusty_sqlite` view, remind-me store. — interim: Phase 0 only; no Phase 1 work. Needed Nano. Backend answered 2026-12-13: see D1096 (`mem_29eb7563d0c3470eb23d7aede16f65e3`). Writes: D1096 does not address them. `../mount-port.md` § Decisions 5 designs a write path for documents (views stay read-only), and WinFsp is already the Windows adapter (D24, D25). Building a writable mount is Mill Board card #1795; see D1108.
- [x] Q5 → D21 (2026-11-20, n): User-namespace FUSE mount (D15 replacement 2) rests on working knowledge (kernel 4.18+, distribution restrictions). — interim: confirm in the Phase 0 `/dev/fuse` spike before relying on it.
- [x] Q7 → D20, remainder restated as Q12 (2026-11-20, n): Does this cloud workspace, or CI, have `/dev/fuse` plus root or `fusermount3`? Windows CI needs the ProjFS feature enabled on the runner. Not checked. — interim: Phase 0 checks both; until then conformance runs `memfs` with no mount on every OS.
- [x] Q10 → D19 (2026-11-20): how to track Phase 0 on the Mill Board. D18 (labelled experiment) was the first answer and is superseded; D19 makes rusty_fuse committed work at tier Low. Spike cards #1613-#1615 exist; their `experiment` tags are Board state predating D19, not new tagging.
- [x] Q13 → D22 (2026-11-25, y for any Phase 1 crate): May Phase 1 code (port crate `rusty_fuse` with `Filesystem` only, `memfs` plus conformance, and a read-only `rusty_fuse_passthrough` tested on a plain tempdir, no OS mount) start before Q1 names the first real backend, and may passthrough move ahead of the ProjFS adapter (D14 puts it in Phase 3)? Context: Nano asked "Can this not be worked with the regular windows filesystem?" (rusty_fuse project chat, 2026-11-25T15:15:29Z, cmsg_01BLJh9ATZT4ZqU8tAS1sCth1ZKjPWR8ZHEiqWCaup4pXP). A coordinator agent answered yes; Nano did not reply to that answer, so it is not his decision. It conflicts with SPEC § Acceptance ("Phase 1 starts only after the first real backend is named"), QA § Scope ("do not start Phase 1") and D19's "Phase 1 stays blocked on Q1"; D19's Low tier also says no new work unless it unblocks a High project. — interim: no Phase 1 code; escalated to Nano. Note the plain-directory answer may not be what he asked: a plain NTFS folder gives no mount, so it can test the port and a backend, but it does not replace ProjFS or WinFsp for exposing a filesystem on Windows.
- [x] Q14 → D23 (2026-11-25, n until passthrough is built): D13 names rustils `platform` fs traits and `rusty_confined_fs` for passthrough. The code disagrees in part: `rusty_confined_fs` only creates directories and opens files for writing (`crates/foundation/rusty_confined_fs/src/lib.rs`), so a read-only passthrough gets nothing from it; rustils `platform` (`crates/platform/rustils/crates/platform/Cargo.toml`) depends on `thiserror`, a third-party crate. — interim: if passthrough is authorized, read-only through `std::fs` with lstat-style metadata (`symlink_metadata`), symlinks reported as `Symlink` nodes and never followed while resolving a lookup; revisit `platform::fs::Dir` when its `thiserror` dependency is gone or the read-write passthrough lands.

## Q15 as last hand-written

Q15 is closed in the log as abandoned: its premise, D25, was superseded by
D1169 (`mem_d7b47383b988486598719056daeea729`), and its licence part is
restated as Q1036 (`mem_78e328f7e0334989a90db70a20361a1d`). Its approvability
part stays under Q2. The hand-written entry, unedited:

- [ ] Q15 (2026-12-09, n): D25 puts the WinFsp driver on the default Windows build. Is WinFsp's GPLv3 with FLOSS exception compatible with the workspace licence and with how rusty_fuse is distributed, and is the driver approvable on NIPR/SIPR (extends Q2)? — interim: D25 stands; no WinFsp code until the ADR-0002 Tier A paperwork exists. Needs Nano and the approving authority.

## Memory checkpoint

The D25 recording checkpoint, unedited. D25 (`mem_f7c21fede26c4cd1b5cb717ec55c8c26`)
is now superseded by D1169, so the export no longer lists it.

- [x] Memory checkpoint (2026-12-09, VERIFIED as `mem_f7c21fede26c4cd1b5cb717ec55c8c26`, n; read back, source locator and project match): remind-me Add for D25 `[stated]` "WinFsp as the default build", keyed rusty_fuse / Claude project thread message cmsg_01CG6wNUjntx7dbvvkEpZ2nR2wc8GvivPPcZwmC9ZSmmdR / WinFsp default on Windows (reverses D7 for Windows). Search found no match first. On resume: search by that message id before any retry; no second Add without affirmative evidence the first did not land.

## Decision rows: notes the export does not carry

- **Source line of the hand-written DECISIONS.md**, unedited: "Source for
  `[stated]`: Nano's words as saved in remind-me (the dialog,
  `cap_c6cc6bee15bf4d14824a2d726f921417`, holds his seven answers verbatim)."
  It covers rusty_fuse D1 to D5.
- **Provenance clarification for rusty_fuse D16**, unedited:

  > D16's “owner review” refers to the [independent review on PR #1829](https://github.com/Rusty-Mill/rusty_mill/pull/1829#issuecomment-7044619864), not a verified owner-authored decision. This clarification leaves D16's design and `[default]` tag unchanged.

  The log's D16 (`mem_98dee859ee494a4398190cac784a44f9`) still says
  "Corrected before merge after owner review of PR #1829"; read it with this note.
- **Superseded rows** are logged but hidden by the export: rusty_fuse D18
  (`mem_9d45dc9db7ae4a0796346822e7a686a1`, superseded by D19), rusty_fuse D25
  (`mem_f7c21fede26c4cd1b5cb717ec55c8c26`, superseded by D1169), and D1170
  (superseded by D1176). Look them up with `remind_me_get` by id.
- **Hand-written index rows for D1096 and D1108 to D1112** pointed at decisions
  logged under project `virtualized_markdown`; they are now listed in SPEC.md
  § Recording decisions and questions.
