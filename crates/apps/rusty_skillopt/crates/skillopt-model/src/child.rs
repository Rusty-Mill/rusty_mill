//! Cancellation-safe "wait for a piped child's output, with a deadline".
//!
//! `rusty_tokio::process::Child::wait` moves the OS child into a blocking
//! task, so cancelling it (a timeout) leaves a `Child` whose `kill_on_drop`
//! has nothing to kill, and the blocking `wait(2)` outlives the call. This
//! polls `try_wait` instead, which keeps the child owned: on timeout the
//! `Child` is dropped with its process intact, and `kill_on_drop` kills and
//! reaps it.

use std::io;
use std::process::Output;
use std::time::Duration;

use rusty_tokio::io::AsyncReadExt;
use rusty_tokio::process::Child;

const POLL: Duration = Duration::from_millis(10);

/// Drains stdout and stderr while waiting for exit. `Ok(None)` means `limit`
/// elapsed; the child is then killed and reaped when `child` drops, so the
/// caller must have set `kill_on_drop(true)`.
pub(crate) async fn output_within(mut child: Child, limit: Duration) -> io::Result<Option<Output>> {
    drop(child.stdin.take());
    let (mut stdout, mut stderr) = (child.stdout.take(), child.stderr.take());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let read_out = async {
        match &mut stdout {
            Some(s) => s.read_to_end(&mut out).await.map(drop),
            None => Ok(()),
        }
    };
    let read_err = async {
        match &mut stderr {
            Some(s) => s.read_to_end(&mut err).await.map(drop),
            None => Ok(()),
        }
    };
    let exit = async {
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }
            rusty_tokio::time::sleep(POLL).await;
        }
    };
    let joined = async { rusty_tokio::try_join!(exit, read_out, read_err) };
    match rusty_tokio::time::timeout(limit, joined).await {
        Ok(joined) => {
            let (status, (), ()) = joined?;
            Ok(Some(Output {
                status,
                stdout: out,
                stderr: err,
            }))
        }
        Err(_elapsed) => Ok(None),
    }
}
