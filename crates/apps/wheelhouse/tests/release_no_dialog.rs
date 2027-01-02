//! D448 on the real release executable: a launch with piped stdout, no
//! stderr and no console must exit 2 promptly, never block on a message box.
//! D446 on it too: redirection from `cmd.exe` survives the attach to its
//! console. Both need the release GUI-subsystem build, which `cargo test`
//! does not make, so they are `#[ignore]`d:
//!
//! ```text
//! cargo build --release -p wheelhouse
//! cargo test --release -p wheelhouse --test release_no_dialog -- --ignored
//! ```
#![cfg(windows)]

use core::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

type Handle = *mut c_void;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[repr(C)]
struct Security {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[repr(C)]
struct StartupInfo {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    fields: [u32; 7],
    flags: u32,
    show: u16,
    reserved2: u16,
    reserved3: *mut u8,
    std_in: Handle,
    std_out: Handle,
    std_err: Handle,
}

#[repr(C)]
struct ProcessInfo {
    process: Handle,
    thread: Handle,
    pid: u32,
    tid: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreatePipe(read: *mut Handle, write: *mut Handle, sa: *const Security, size: u32) -> i32;
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        pa: *const Security,
        ta: *const Security,
        inherit: i32,
        flags: u32,
        env: *const c_void,
        cwd: *const u16,
        si: *const StartupInfo,
        pi: *mut ProcessInfo,
    ) -> i32;
    fn FreeConsole() -> i32;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn GetExitCodeProcess(h: Handle, code: *mut u32) -> i32;
    fn TerminateProcess(h: Handle, code: u32) -> i32;
    fn CloseHandle(h: Handle) -> i32;
}

const STARTF_USESTDHANDLES: u32 = 0x100;
const WAIT_OBJECT_0: u32 = 0;

fn exe() -> PathBuf {
    let path = std::env::var_os("RUSTY_MUX_GUI_EXE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_BIN_EXE_wheelhouse"))
                .parent()
                .and_then(|p| p.parent())
                .map(|p| p.join("release").join("wheelhouse.exe"))
                .expect("target dir")
        });
    assert!(path.exists(), "build it first: {}", path.display());
    path
}

/// Pins the premise: the executable under test is a GUI-subsystem build.
fn assert_gui_subsystem(path: &std::path::Path) {
    let bytes = std::fs::read(path).expect("read exe");
    let pe = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
    // Optional header starts 24 bytes into the PE header; Subsystem is at +68.
    let subsystem = u16::from_le_bytes(bytes[pe + 24 + 68..pe + 24 + 70].try_into().unwrap());
    assert_eq!(subsystem, 2, "not a GUI-subsystem build (2): {subsystem}");
}

#[test]
#[ignore = "needs the release build; see the module docs"]
fn a_bad_flag_with_piped_stdout_and_no_stderr_exits_2_without_a_box() {
    let path = exe();
    assert_gui_subsystem(&path);
    // SAFETY: plain Win32 calls on handles made here; structs match the ABI.
    unsafe {
        // This process has no console, as an Explorer launch's parent would not.
        FreeConsole();
        let sa = Security {
            length: size_of::<Security>() as u32,
            descriptor: null_mut(),
            inherit: 1,
        };
        let (mut read, mut write) = (null_mut(), null_mut());
        assert_ne!(CreatePipe(&mut read, &mut write, &sa, 0), 0);
        let si = StartupInfo {
            cb: size_of::<StartupInfo>() as u32,
            reserved: null_mut(),
            desktop: null_mut(),
            title: null_mut(),
            fields: [0; 7],
            flags: STARTF_USESTDHANDLES,
            show: 0,
            reserved2: 0,
            reserved3: null_mut(),
            std_in: null_mut(),
            std_out: write,
            std_err: null_mut(),
        };
        let mut pi = ProcessInfo {
            process: null_mut(),
            thread: null_mut(),
            pid: 0,
            tid: 0,
        };
        let mut cmd: Vec<u16> = format!("\"{}\" --bogus", path.display())
            .encode_utf16()
            .chain([0])
            .collect();
        let made = CreateProcessW(
            std::ptr::null(),
            cmd.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            0,
            std::ptr::null(),
            std::ptr::null(),
            &si,
            &mut pi,
        );
        assert_ne!(made, 0, "CreateProcessW failed");
        let done = WaitForSingleObject(pi.process, 10_000) == WAIT_OBJECT_0;
        let mut code = 0;
        GetExitCodeProcess(pi.process, &mut code);
        if !done {
            TerminateProcess(pi.process, 99);
        }
        for h in [pi.process, pi.thread, read, write] {
            CloseHandle(h);
        }
        assert!(done, "blocked for 10 s: a message box is probably open");
        assert_eq!(code, 2, "exit code");
    }
}

/// `cmd.exe` redirects without `STARTF_USESTDHANDLES`, so attaching to its
/// console replaces the files unless the program puts them back (D446).
#[test]
#[ignore = "needs the release build; see the module docs"]
fn cmd_redirection_keeps_the_error_in_the_file() {
    let (code, err) = cmd_redirect("usage", "--bogus");
    assert_eq!(code, Some(2), "exit code");
    assert!(err.contains("unknown option `--bogus`"), "err.txt: {err:?}");
}

/// Redirection via cmd, not a pipe supplied with STARTF_USESTDHANDLES.
/// The invalid block prevents GUI startup even on a lost/empty stdin.
#[test]
#[ignore = "needs the release build; see the module docs"]
fn cmd_redirected_markdown_stdin_survives_console_startup() {
    let (code, err) = cmd_redirect(
        "markdown",
        "--markdown-stdin unused.sock invalid-block < input.md",
    );
    assert_eq!(code, Some(1), "exit code");
    assert!(
        err.contains("--markdown-stdin: Markdown exceeds 8 KiB"),
        "err.txt: {err:?}"
    );
}

fn cmd_redirect(case: &str, args: &str) -> (Option<i32>, String) {
    let path = exe();
    assert_gui_subsystem(&path);
    let dir =
        std::env::temp_dir().join(format!("wheelhouse-redirect-{case}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    if case == "markdown" {
        std::fs::write(dir.join("input.md"), [b'x'; 8193]).expect("redirected input");
    }
    // `cmd` gets a console of its own, with no window, to be attached to.
    let mut cmd = Command::new("cmd.exe")
        .raw_arg(format!(
            "/d /s /c \"\"{}\" {args} > out.txt 2> err.txt\"",
            path.display()
        ))
        .current_dir(&dir)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start cmd.exe");
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = cmd.try_wait().expect("wait for cmd.exe") {
            break status;
        }
        if Instant::now() > deadline {
            let _ = cmd.kill();
            panic!("blocked for 10 s");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let err = std::fs::read_to_string(dir.join("err.txt")).expect("err.txt");
    let _ = std::fs::remove_dir_all(&dir);
    (status.code(), err)
}
