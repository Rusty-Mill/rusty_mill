# WinFsp trial (Mill Board #1590)

Nano runs this on a Windows machine. Nothing here builds a mount: D25 holds WinFsp code until
`docs/adr/0014-winfsp-tier-a-driver.md` is Accepted. The trial collects the evidence that ADR and the
approving authority need (Q2, Q15). The scripts are untested on Windows; tell us what breaks.

## Steps

1. **Preflight (changes nothing, ~1 min).** In PowerShell, from this folder:
   `powershell -ExecutionPolicy Bypass -File .\preflight.ps1`
   Run it elevated if you want the ProjFS state. It writes `winfsp-preflight-<host>.json`.
2. **Install WinFsp (only if preflight says it is missing; needs admin; installs a kernel driver).**
   `winget install --id WinFsp.WinFsp` or the installer from https://winfsp.dev/rel/. Pick the
   *Core* feature; *Developer* is not needed because we bind the DLL at run time. Reboot not normally needed.
3. **Smoke the driver with WinFsp's own sample** (not our code): from the WinFsp repo release, or skip.
   Optional; step 4 is the real signal. If you do, mount memfs on a free letter, create and delete a file in Explorer, unmount.
4. **Re-run preflight** and attach the JSON to #1590 (no secrets in it: host name, OS build, file hashes, signer).
4b. **Optional, no mount (plain temp folder):** `pwsh .\selftest.ps1` checks that `editor-save.ps1` never deletes a file it did not create.
5. **Later, with the first adapter PR (disposable synthetic store only; the script writes to it):** mount it, then
   `.\editor-save.ps1 -Doc X:\<doc>.md -View X:\<view>.md -ConfirmDisposable` (the view must embed the doc text). Also save the same file from your real editor
   (VS Code, Notepad) and confirm no copy lands on a local disk outside the mount.

## What each result means

- Signer is the WinFsp project's certificate and status `Valid`: the evidence package for the approver.
- ProjFS `Enabled`: the #1613 comparison is possible on this box. `Disabled` or unknown: fine for WinFsp.
- A second machine under NIPR/SIPR policy is the only real answer to approvability; this trial cannot give it.
