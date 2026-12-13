---
category: Fixed
changelog: rusty_mux's archive tests no longer fail when a held block is listed as exited but is still being reaped.
---
## 2026-12-13 - rusty_mux archive tests wait out the reap

- **Fixed:** a held block is listed as exited while its program is still being
  reaped, and `archive-block` refuses it until then. The tests ignored that
  refusal and then found no record. They now ask again until the block is
  reaped, and check the answer. Test-only.
