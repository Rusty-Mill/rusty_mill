---
category: Fixed
changelog: rl_live_test shows the one correlated Epic bootstrap game and stops it only after the operator types its PID (-AuthorizeEpicHandoff).
---
## 2026-12-26 - rl_live_test: per-candidate Epic launch handoff (card #1996)

- **Fixed:** `run-live-test.ps1` could not finish on Epic installs, because Epic starts the game through its own helper and `Get-RlOwnedBootstrap` always refused it. A delegated game cannot be proven ours, so with `-AuthorizeEpicHandoff` correlation only picks a candidate: exactly one `RocketLeague.exe`, created 0-180 s after our launch request, arguments equal to the new Launch.log Init line, image equal (the pinned handle must prove it even when CIM cannot read it), and a parent that has exited or is the Epic launcher. The script shows only its PID, start time, image and parent state, and stops it only after the operator types that exact PID. The pinned handle is revalidated after confirmation. Without the switch, or when anything differs, it refuses and stops nothing. The direct-child path is unchanged. Refusals report lengths and the first differing index, never the command line.
- **Known limitations:** the Launch.log versus `Win32_Process.CommandLine` match and the image path of the real delegated game are not yet verified live (a first live run saw an empty `ExecutablePath`); tests are offline pwsh only.
