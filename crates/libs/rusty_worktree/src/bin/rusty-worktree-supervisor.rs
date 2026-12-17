//! Windows Git administration helper. Lives beside the trusted caller.
//! Only this short-lived process joins the job, never the application.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
#[allow(unsafe_code)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rusty_win32::{handle, job};
    use std::io::{self, Write};
    use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::{Command, Stdio};

    let stdin = io::stdin();
    let record = std::fs::File::from(stdin.as_handle().try_clone_to_owned()?);
    if record.metadata()?.len() != 1 {
        return Err("missing pending Git transaction".into());
    }
    // SAFETY: stdin is the inherited guard handle. The fresh, anonymous
    // job is owned here; -1 is the current-process pseudo-handle. Assign
    // before spawning so even Git's first instruction is inside the job.
    let group = unsafe {
        handle::set_inheritable(stdin.as_raw_handle(), false)?;
        let group = OwnedHandle::from_raw_handle(job::create()?);
        job::assign(group.as_raw_handle(), -1isize as handle::RawHandle)?;
        group
    };
    let output = Command::new("git")
        .args(std::env::args_os().skip(1))
        .stdin(Stdio::null())
        .output()?;
    loop {
        // SAFETY: group owns the live job. Breakaway is disabled by default.
        match unsafe { job::accounting(group.as_raw_handle())? }.active_processes {
            1 => break, // only this supervisor remains
            0 => return Err("lost supervisor membership".into()),
            _ => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
    let code = output.status.code().ok_or("missing Git exit status")?;
    if !(0..=255).contains(&code) {
        return Err("abnormal Git termination".into());
    }
    // Publish before attempting to write to a possibly dead host.
    record.set_len(if code == 0 { 3 } else { 2 })?;
    io::stdout().write_all(&output.stdout)?;
    io::stderr().write_all(&output.stderr)?;
    std::process::exit(code)
}
