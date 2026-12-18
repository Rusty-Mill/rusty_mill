//! Only the short-lived re-execution joins the job, never the application.
use super::AdminLock;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const SWITCH: &str = "__rusty_worktree_supervisor";
static HOST: OnceLock<()> = OnceLock::new();

/// Call first in a Windows consumer's main, before parsing user arguments.
/// Normal invocations register this executable. Only a supervisor invocation
/// consumes the inherited transaction handle and exits with Git's status.
#[doc(hidden)]
pub fn dispatch_windows_supervisor() {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(SWITCH)) {
        HOST.get_or_init(|| ());
        return;
    }
    match supervise() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("worktree supervisor: {e}");
            std::process::exit(125);
        }
    }
}

fn cargo_test_host(exe: &Path) -> Result<PathBuf, String> {
    let profile = exe
        .parent()
        .filter(|dir| dir.ends_with("deps"))
        .and_then(Path::parent)
        .ok_or("Windows worktree dispatcher not registered")?;
    // The rusty_orch unit harness has libtest's main. Its integration
    // targets build the ordinary rusty_orch.exe beside deps/ even when
    // Cargo selects only rusty_orch (no dependency binaries are built).
    // Use that exact sibling only for the hashed rusty_orch harness.
    if is_orch_unit_harness(exe) {
        let sibling = profile.join("rusty_orch.exe");
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    let helper = profile.join("rusty-worktree-supervisor.exe");
    if helper.is_file() {
        return Ok(helper);
    }
    Err("missing Cargo worktree test host".into())
}

fn is_orch_unit_harness(exe: &Path) -> bool {
    exe.file_name()
        .and_then(std::ffi::OsStr::to_str)
        .and_then(|name| name.strip_prefix("rusty_orch-"))
        .and_then(|suffix| suffix.strip_suffix(".exe"))
        .is_some_and(|fingerprint| {
            fingerprint.len() == 16 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

pub(super) fn command(guard: &AdminLock) -> Result<Command, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let host = if HOST.get().is_some() {
        exe
    } else {
        cargo_test_host(&exe)?
    };
    let mut command = Command::new(host);
    command
        .arg(SWITCH)
        .stdin(guard.0.try_clone().map_err(|e| e.to_string())?);
    Ok(command)
}

#[allow(unsafe_code)]
fn supervise() -> Result<i32, Box<dyn std::error::Error>> {
    use rusty_win32::{handle, job};
    use std::io::{self, Write};
    use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Stdio;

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
        .args(std::env::args_os().skip(2))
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
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_hashed_orch_unit_harness_supplies_a_companion() {
        assert!(is_orch_unit_harness(Path::new(
            "rusty_orch-0123456789abcdef.exe"
        )));
        for name in [
            "mill-runner-0123456789abcdef.exe",
            "rusty_orch.exe",
            "rusty_orch-helper.exe",
            "rusty_orch-0123456789abcdeg.exe",
            "rusty_orch-0123456789abcdef.txt",
        ] {
            assert!(!is_orch_unit_harness(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn the_package_test_host_does_not_need_a_dependency_binary() -> std::io::Result<()> {
        let profile =
            std::env::temp_dir().join(format!("rusty-worktree-test-host-{}", std::process::id()));
        std::fs::create_dir(&profile)?;
        let result = (|| {
            let deps = profile.join("deps");
            std::fs::create_dir(&deps)?;
            let harness = deps.join("rusty_orch-0123456789abcdef.exe");
            let sibling = profile.join("rusty_orch.exe");
            let helper = profile.join("rusty-worktree-supervisor.exe");
            assert!(cargo_test_host(&harness).is_err());
            std::fs::write(&sibling, [])?;
            assert_eq!(cargo_test_host(&harness).ok(), Some(sibling.clone()));
            std::fs::write(&helper, [])?;
            assert_eq!(cargo_test_host(&harness).ok(), Some(sibling));
            assert_eq!(
                cargo_test_host(&deps.join("fixture-0123456789abcdef.exe")).ok(),
                Some(helper)
            );
            assert!(cargo_test_host(&profile.join("unregistered.exe")).is_err());
            Ok(())
        })();
        for name in ["rusty_orch.exe", "rusty-worktree-supervisor.exe"] {
            let file = profile.join(name);
            if file.is_file() {
                std::fs::remove_file(file)?;
            }
        }
        std::fs::remove_dir(profile.join("deps"))?;
        std::fs::remove_dir(profile)?;
        result
    }
}
