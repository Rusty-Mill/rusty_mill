---
category: Fixed
changelog: rusty_mux's re-run tests wait for the last run to be reaped before re-running, as the server requires.
---
## 2026-12-06 - mux re-run tests wait for the reap

- **Fixed:** four tests in `rusty_mux_server`'s `tests/hold.rs` re-ran a block as soon as the listing marked it exited. The listing marks a block exited at its hang-up, before its program is reaped, and the server refuses a re-run until then ("the block's last run has not finished ending", tested on purpose by `a_block_whose_output_ended_before_its_program_is_not_re_run_until_reaped`). On loaded CI runners the first re-run hit that window. The tests now retry that refusal until the reap, within the usual patience, through `rerun_once_reaped`. Server behaviour is unchanged.
