---
category: Fixed
changelog: rl_live_test can adopt Epic's delegated game launch when the operator passes -AuthorizeEpicHandoff and the game matches the launch by Epic parent, image, start window and command line.
---
## 2026-12-26 - rl_live_test: operator-authorised Epic launch handoff (card #1996)

- **Fixed:** `run-live-test.ps1` could not finish on Epic installs, because Epic starts the game from its own process and `Get-RlOwnedBootstrap` always refused it. With `-AuthorizeEpicHandoff` it now adopts a delegated game only if exactly one game exists, its parent has exited (Epic starts the game through a short-lived helper) or is the running `EpicGamesLauncher.exe`, the image path matches, it started within 180 s after our launch request, and its arguments equal the new Launch.log Init line (a leading image token is ignored). Without the switch it still refuses and stops nothing. Refusals report lengths and the first differing index, never the command line.
- **Known limitations:** an independent launch of the same account inside that window passes every check, so the operator must authorise the handoff. The Launch.log versus `Win32_Process.CommandLine` match is not yet verified live, and the new tests are offline pwsh only.
