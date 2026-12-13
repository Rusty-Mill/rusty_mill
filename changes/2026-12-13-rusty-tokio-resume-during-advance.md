---
category: Fixed
changelog: rusty_tokio time::advance() no longer panics and poisons the paused clock when resume() lands mid-advance.
---
## 2026-12-13 - rusty_tokio: resume() racing advance() no longer poisons the clock

- **Fixed:** `Clock::set` asserted "time is not paused" while holding the clock mutex, so a `time::resume()` that ran while `advance()` was parked at its `yield_now()` panicked inside `set`, poisoned the mutex and made every later `now()`/`is_paused()` panic. `set` now returns `false` without panicking and `advance()` ends early, since time is real again.
- **Known limitations:** none.
