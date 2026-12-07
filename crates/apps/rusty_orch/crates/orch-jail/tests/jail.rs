//! `lel-jail` end to end: the built launcher, the way the mux will run it
//! (LEL D107 tests; mux-hosted-agents-design.md §4).
//!
//! The confined program is this test binary again, run as the `probe` test
//! with `LEL_JAIL_PROBE` set: it reports what it can see and exits.
#![cfg(target_os = "linux")]

use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROBE: &str = "LEL_JAIL_PROBE";
/// A directory standing in for the mux's runtime directory, outside every
/// root: the probe reports whether it exists.
const MUX_DIR: &str = "LEL_JAIL_MUX_DIR";
/// The namespaces the probe reports, by `/proc/self/ns` name.
const NAMESPACES: [&str; 6] = ["user", "mnt", "ipc", "uts", "pid", "net"];

/// With gateway-only egress: the jail's port to the gateway, and the
/// gateway's own address, which must not be reachable directly.
const NET_PORT: &str = "LEL_JAIL_NET_PORT";
const NET_GATEWAY: &str = "LEL_JAIL_NET_GATEWAY";

/// Reports what the jail's network reaches: the gateway through its port,
/// the gateway directly, and an address on the internet.
fn net_probe(port: &str) {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let wait = std::time::Duration::from_secs(2);
    let via = TcpStream::connect(format!("127.0.0.1:{port}")).and_then(|mut s| {
        s.write_all(b"ping")?;
        s.shutdown(std::net::Shutdown::Write)?;
        let mut reply = String::new();
        s.read_to_string(&mut reply)?;
        Ok(reply)
    });
    println!("via={}", via.unwrap_or_else(|e| format!("error {e}")));
    let gateway = std::env::var(NET_GATEWAY).unwrap_or_default();
    let reach = |addr: &str| match addr.parse() {
        Ok(addr) => TcpStream::connect_timeout(&addr, wait)
            .map_or_else(|e| format!("{:?}", e.kind()), |_| "ok".into()),
        Err(_) => "bad address".into(),
    };
    println!("direct={}", reach(&gateway));
    println!("internet={}", reach("192.0.2.1:80"));
}

fn cwd() -> String {
    std::env::current_dir().map_or_else(|e| format!("error: {e}"), |d| d.display().to_string())
}

/// Runs only inside the jail; a no-op in an ordinary test run.
#[test]
fn probe() {
    if std::env::var_os(PROBE).is_none() {
        return;
    }
    let open: Vec<String> = (0..256)
        .filter(|&fd| rusty_libc::fd::fcntl(fd, rusty_libc::fd::F_GETFD, 0).is_ok())
        .map(|fd| fd.to_string())
        .collect();
    println!("fds={}", open.join(","));
    let mux = std::env::var_os("RUSTY_MUX_SOCKET").map_or("unset", |_| "set");
    println!("mux={mux}");
    let unix = UnixDatagram::unbound().map_or("refused", |_| "allowed");
    println!("unix={unix}");
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let line = cgroup
        .lines()
        .find(|l| l.starts_with("0::"))
        .unwrap_or("none");
    println!("cgroup={line}");
    // Seen from the work directory: the dummy tokens.
    let seen = |p: &str| {
        if std::fs::read_to_string(p).is_ok() {
            "ok"
        } else {
            "denied"
        }
    };
    println!("tokens={}", seen("../tokens/c-1"));
    // #1412: what exists at all, which Landlock alone doesn't hide.
    let exists = |p: &std::ffi::OsStr| std::fs::symlink_metadata(p).map_or("absent", |_| "present");
    let mux = std::env::var_os(MUX_DIR).unwrap_or_default();
    println!("muxdir={}", exists(&mux));
    println!(
        "tokenfile={}",
        exists(std::ffi::OsStr::new(&format!("{}/../tokens/c-1", cwd())))
    );
    println!("cwd={}", cwd());
    println!("pid={}", std::process::id());
    // Without `net`, nothing leads out at all (D322 item 6).
    let out = "192.0.2.1:80".parse().map_or_else(
        |_| "bad address".to_owned(),
        |addr| {
            std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(2))
                .map_or_else(|e| format!("{:?}", e.kind()), |_| "ok".into())
        },
    );
    println!("outbound={out}");
    if let Some(port) = std::env::var_os(NET_PORT) {
        net_probe(&port.to_string_lossy());
    }
    for ns in NAMESPACES {
        let link = std::fs::read_link(format!("/proc/self/ns/{ns}")).unwrap_or_default();
        println!("ns.{ns}={}", link.display());
    }
    // The open-file limit the agent runs under, and how many more files it
    // can actually open.
    let limits = std::fs::read_to_string("/proc/self/limits").unwrap_or_default();
    let nofile = limits
        .lines()
        .find(|l| l.starts_with("Max open files"))
        .map_or("none".to_owned(), |l| {
            l.split_whitespace()
                .skip(3)
                .take(2)
                .collect::<Vec<_>>()
                .join("/")
        });
    println!("nofile={nofile}");
    let held: Vec<File> = (0..64)
        .map_while(|_| File::open("/proc/self/stat").ok())
        .collect();
    println!("opened={}", held.len());
    std::process::exit(0);
}

const LAUNCH: &str = "LEL_JAIL_LAUNCH";
const GATE: &str = "LEL_JAIL_GATE";

/// Runs only as a launcher: `launch_with` on the spec in `LEL_JAIL_LAUNCH`,
/// pausing after the paths are pinned and checked until the test lets it
/// go. A no-op in an ordinary test run.
///
/// libtest runs a test on a thread of its own, and a process with more than
/// one thread can't enter a user namespace (#1412), so the launch runs in a
/// forked, single-threaded child and this exits with its status.
#[test]
fn launcher_probe() {
    let (Some(spec), Some(gate)) = (std::env::var_os(LAUNCH), std::env::var_os(GATE)) else {
        return;
    };
    // SAFETY: libtest's main thread is parked waiting for this one test,
    // so no other thread holds an allocator or stdio lock at the fork.
    match unsafe { rusty_libc::process::fork() }.unwrap() {
        0 => paused_launch(Path::new(&spec), &PathBuf::from(gate)),
        child => {
            let (_, status) = rusty_libc::wait::waitpid(child, 0).unwrap();
            let code = if rusty_libc::wait::wifexited(status) {
                rusty_libc::wait::wexitstatus(status)
            } else {
                125
            };
            std::process::exit(code);
        }
    }
}

fn paused_launch(spec: &Path, gate: &Path) -> ! {
    let error = orch_jail::launch::launch_with(spec, || {
        std::fs::write(gate.join("paused"), "").unwrap();
        while !gate.join("go").exists() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    });
    eprintln!("lel-jail: {error}");
    std::process::exit(125);
}

/// A cgroup2 directory this user owns, provisioned by CI's acceptance job
/// (#1412). With it set the suite runs under it and never skips: a missing
/// prerequisite there fails the test instead.
const CGROUP_BASE: &str = "LEL_TEST_CGROUP";

/// The cgroup2 mount under `/sys/fs/cgroup`.
fn cgroup2_mount() -> Result<PathBuf, String> {
    let mounts = std::fs::read_to_string("/proc/self/mounts").map_err(|e| e.to_string())?;
    mounts
        .lines()
        .map(|l| l.split(' ').collect::<Vec<_>>())
        .find(|f| f.len() > 2 && f[2] == "cgroup2" && f[1].starts_with("/sys/fs/cgroup"))
        .map(|f| PathBuf::from(f[1]))
        .ok_or_else(|| "no cgroup2 mount under /sys/fs/cgroup".to_owned())
}

/// Skips a test whose prerequisite this host lacks; fails it where
/// [`CGROUP_BASE`] says the host was provisioned to run it.
fn skip(why: &str) {
    assert!(
        std::env::var_os(CGROUP_BASE).is_none(),
        "{CGROUP_BASE} is set, so this test must run: {why}"
    );
    eprintln!("skipping: {why}");
}

struct Fixture {
    root: PathBuf,
    cgroup: Option<PathBuf>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("lel-jail-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("work")).unwrap();
        File::create(root.join("status")).unwrap();
        std::fs::create_dir(root.join("tokens")).unwrap();
        std::fs::write(root.join("tokens/c-1"), "tok-123\n").unwrap();
        std::fs::create_dir(root.join("mux")).unwrap();
        std::fs::write(root.join("mux/sock"), "").unwrap();
        Self { root, cgroup: None }
    }

    fn token(&self) -> PathBuf {
        self.root.join("tokens/c-1")
    }

    /// A fresh cgroup under [`CGROUP_BASE`] or else the cgroup2 mount, or
    /// why there can't be one.
    fn make_cgroup(&mut self) -> Result<PathBuf, String> {
        let base = match std::env::var_os(CGROUP_BASE) {
            Some(base) => PathBuf::from(base),
            None => cgroup2_mount()?,
        };
        let dir = base.join(format!("lel-jail-test-{}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
        self.cgroup = Some(dir.clone());
        Ok(dir)
    }

    fn write_spec(&self, cgroup: &Path) -> PathBuf {
        self.write_spec_with(cgroup, &[], &self.token())
    }

    /// The spec with `more` read roots and the token at `token`.
    fn write_spec_with(&self, cgroup: &Path, more: &[PathBuf], token: &Path) -> PathBuf {
        let exe = std::env::current_exe().unwrap();
        let mut read: Vec<String> = ["/usr", "/lib", "/lib64", "/etc", "/proc"]
            .into_iter()
            .filter(|p| Path::new(p).exists())
            .map(String::from)
            .collect();
        read.push(exe.parent().unwrap().display().to_string());
        read.extend(more.iter().map(|p| p.display().to_string()));
        let json = format!(
            r#"{{"cgroup": {cg:?}, "status": {st:?}, "cwd": {wk:?}, "read": {rd:?}, "write": [{wk:?}],
                "limits": {{"cpu_secs": 30, "memory_bytes": 4294967296, "file_bytes": 1048576,
                            "open_files": 256, "processes": 4096}},
                "env": {{"{PROBE}": "1", "{MUX_DIR}": {mx:?}, "PATH": "/usr/bin:/bin"}},
                "token": {{"file": {tk:?}, "var": "LEL_TOKEN"}},
                "program": {exe:?}, "args": ["--exact", "probe", "--nocapture", "--test-threads=1"]}}"#,
            cg = cgroup.display().to_string(),
            st = self.root.join("status").display().to_string(),
            wk = self.root.join("work").display().to_string(),
            rd = read,
            tk = token.display().to_string(),
            mx = self.root.join("mux").display().to_string(),
            exe = exe.display().to_string(),
        );
        let path = self.root.join("jail.json");
        std::fs::write(&path, json).unwrap();
        path
    }

    fn status(&self) -> String {
        std::fs::read_to_string(self.root.join("status")).unwrap_or_default()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(cgroup) = &self.cgroup {
            let _ = std::fs::remove_dir(cgroup);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Runs these tests one at a time: a launch holds fds 3, 4 and 7 of this
/// process, and an open on another thread would race it for them.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Runs `lel-jail` with `fds` placed at 3, 4, … as the mux will pass them,
/// plus a stray descriptor at 7 that must not reach the agent, and the mux
/// variable set in the launcher's own environment.
///
/// While it spawns, every free one of 3, 4 and 7 is held open here, so std's
/// exec-error pipe can't take a number the child then overwrites.
fn run_jail(spec: &Path, fds: &[i32]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lel-jail"));
    command.arg(spec);
    run_launcher(command, fds)
}

/// Runs `command` as the mux would run the launcher (see [`run_jail`]).
fn run_launcher(command: Command, fds: &[i32]) -> Output {
    spawn_launcher(command, fds).wait_with_output().unwrap()
}

/// Starts `command` as the mux would start the launcher, in a process
/// group of its own as a mux block is.
fn spawn_launcher(command: Command, fds: &[i32]) -> std::process::Child {
    spawn_launcher_on(command, fds, None)
}

/// [`spawn_launcher`], but with `tty` set the launcher leads a session of
/// its own with that terminal as its controlling terminal, as under the mux.
fn spawn_launcher_on(
    mut command: Command,
    fds: &[i32],
    tty: Option<std::ffi::CString>,
) -> std::process::Child {
    use rusty_libc::fd::{close, dup2, fcntl, F_DUPFD_CLOEXEC, F_GETFD};
    let stray = File::open("/dev/null").unwrap();
    let held: Vec<i32> = [3, 4, 7]
        .into_iter()
        .filter(|&fd| fcntl(fd, F_GETFD, 0).is_err())
        .inspect(|&fd| {
            dup2(stray.as_raw_fd(), fd).unwrap();
        })
        .collect();
    // Sources above every target, so placing one never clobbers another.
    let high = |fd: i32| fcntl(fd, F_DUPFD_CLOEXEC, 8).unwrap();
    let fds: Vec<i32> = fds.iter().copied().map(high).collect();
    let stray_fd = high(stray.as_raw_fd());
    let sources = fds.clone();
    let tty_is_none = tty.is_none();
    command.env("RUSTY_MUX_SOCKET", "/run/user/0/rusty-mux/sock");
    // SAFETY: only raw close/dup2 syscalls run between fork and exec.
    unsafe {
        command.pre_exec(move || {
            let failed = |_| std::io::Error::other("placing a descriptor");
            for target in [3, 4] {
                let _ = close(target);
            }
            for (target, &fd) in (3..).zip(&sources) {
                dup2(fd, target).map_err(failed)?;
            }
            dup2(stray_fd, 7).map_err(failed)?;
            if let Some(tty) = &tty {
                // A session leader that opens a terminal makes it its own.
                rusty_libc::process::setsid().map_err(failed)?;
                rusty_libc::fd::open(tty, rusty_libc::fd::O_RDWR, 0).map_err(failed)?;
            }
            Ok(())
        });
    }
    if tty_is_none {
        command.process_group(0);
    }
    command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = command.spawn().unwrap();
    for fd in held.into_iter().chain(fds).chain([stray_fd]) {
        close(fd).unwrap();
    }
    child
}

#[test]
fn the_agent_sees_fds_0_to_4_no_mux_and_no_unix_sockets() {
    let _serial = serial();
    let mut fx = Fixture::new("ok");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let spec = fx.write_spec(&cgroup);
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let out = run_jail(&spec, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let log = format!(
        "{stdout}{}{}",
        String::from_utf8_lossy(&out.stderr),
        fx.status()
    );
    if log.contains("Landlock filesystem confinement is NotEnforced") {
        return skip(&format!("kernel without Landlock: {log}"));
    }
    assert!(out.status.success(), "{log}");
    assert!(stdout.contains("fds=0,1,2,3,4\n"), "{log}");
    assert!(stdout.contains("mux=unset\n"), "{log}");
    assert!(stdout.contains("unix=refused\n"), "{log}");
    // #1412: outside every root is absent, not just refused.
    assert!(stdout.contains("muxdir=absent\n"), "{log}");
    assert!(stdout.contains("tokenfile=absent\n"), "{log}");
    let work = fx.root.join("work");
    assert!(
        stdout.contains(&format!("cwd={}\n", work.display())),
        "{log}"
    );
    // #1412: the agent is PID 2, under the jail's init.
    assert!(stdout.contains("pid=2\n"), "{log}");
    for ns in NAMESPACES {
        let host = std::fs::read_link(format!("/proc/self/ns/{ns}")).unwrap();
        let line = format!("ns.{ns}={}\n", host.display());
        // Every namespace is the jail's own, the network too: without
        // `net` it has only a loopback that leads nowhere (D322 item 6).
        assert!(!stdout.contains(&line), "{ns}: {log}");
    }
    assert!(stdout.contains("outbound=NetworkUnreachable\n"), "{log}");
    let name = cgroup.file_name().unwrap().to_string_lossy();
    assert!(
        stdout.contains(&format!("/{name}\n")),
        "joined the cgroup: {log}"
    );
    assert_eq!(
        fx.status(),
        "",
        "a successful exec leaves the status file empty"
    );
}

#[test]
fn a_missing_slot_or_acp_fd_fails_closed_before_anything_runs() {
    let _serial = serial();
    let fx = Fixture::new("nofd");
    // The fd check comes before the cgroup is touched, so any path works.
    let spec = fx.write_spec(Path::new("/sys/fs/cgroup/lel-jail-never"));
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    for (fds, missing) in [(vec![], "fd 3"), (vec![slot.as_raw_fd()], "fd 4")] {
        let out = run_jail(&spec, &fds);
        assert_eq!(out.status.code(), Some(125), "{out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(missing), "{stderr}");
        assert!(fx.status().contains(missing), "status: {}", fx.status());
        assert!(out.stdout.is_empty(), "nothing ran: {out:?}");
    }
}

#[test]
fn a_bad_spec_is_refused_with_its_field() {
    let _serial = serial();
    let fx = Fixture::new("bad");
    let path = fx.root.join("jail.json");
    std::fs::write(&path, r#"{"cgroup": "/tmp/x"}"#).unwrap();
    let out = run_jail(&path, &[]);
    assert_eq!(out.status.code(), Some(125));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("jail.json"),
        "{out:?}"
    );
}

/// Runs `lel-jail` with good fds on `spec`; `None` when there is no
/// writable cgroup to join, which comes before the path checks.
fn launch_refused(fx: &mut Fixture, spec: impl Fn(&Fixture, &Path) -> PathBuf) -> Option<String> {
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => {
            skip(&format!("no writable cgroup: {why}"));
            return None;
        }
    };
    let spec = spec(fx, &cgroup);
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let out = run_jail(&spec, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    assert_eq!(out.status.code(), Some(125), "{out:?}");
    assert!(out.stdout.is_empty(), "the agent ran: {out:?}");
    Some(fx.status())
}

/// D107: a root that is a symlink to the token directory, or a token path
/// that is a symlink into a root, passes the spelled-out check but not the
/// resolved one, and no agent starts with the dummy token in reach.
#[test]
fn a_symlink_alias_of_a_root_or_the_token_refuses_the_launch() {
    let _serial = serial();
    let mut fx = Fixture::new("alias-root");
    let status = launch_refused(&mut fx, |fx, cg| {
        let alias = fx.root.join("public");
        std::os::unix::fs::symlink(fx.root.join("tokens"), &alias).unwrap();
        fx.write_spec_with(cg, &[alias], &fx.token())
    });
    if let Some(status) = status {
        assert!(status.contains("a sandbox root reaches"), "{status}");
    }
    drop(fx);
    let mut fx = Fixture::new("alias-token");
    let status = launch_refused(&mut fx, |fx, cg| {
        std::fs::write(fx.root.join("work/c-1"), "tok-123\n").unwrap();
        let alias = fx.root.join("tok");
        std::os::unix::fs::symlink(fx.root.join("work"), &alias).unwrap();
        fx.write_spec_with(cg, &[], &alias.join("c-1"))
    });
    if let Some(status) = status {
        assert!(status.contains("a sandbox root reaches"), "{status}");
    }
}

/// `..` never reaches the resolver: the spec refuses it.
#[test]
fn a_parent_component_in_a_root_refuses_the_launch() {
    let _serial = serial();
    let mut fx = Fixture::new("dotdot");
    let status = launch_refused(&mut fx, |fx, cg| {
        let sneaky = fx.root.join("work/../tokens");
        fx.write_spec_with(cg, &[sneaky], &fx.token())
    });
    if let Some(status) = status {
        assert!(
            status.is_empty(),
            "refused at parse, before the status file: {status}"
        );
    }
}

/// D107 (#1506 review): a root checked and then swapped, before the jail is
/// built, for a symlink to the token directory, as a peer with write access
/// to its parent could do. Since #1412 the namespace binds each root from
/// its checked name and only when that name still holds the checked
/// directory, so the swap refuses the launch and nothing runs.
#[test]
fn a_root_swapped_after_the_check_refuses_the_launch() {
    let _serial = serial();
    let mut fx = Fixture::new("swap");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let tools = fx.root.join("shared/tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::write(tools.join("tool.txt"), "tool").unwrap();
    let gate = fx.root.join("gate");
    std::fs::create_dir(&gate).unwrap();
    let spec = fx.write_spec_with(&cgroup, std::slice::from_ref(&tools), &fx.token());
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let fds = [slot.as_raw_fd(), acp.as_raw_fd()];
    let mut launcher = Command::new(std::env::current_exe().unwrap());
    launcher
        .args([
            "--exact",
            "launcher_probe",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(LAUNCH, &spec)
        .env(GATE, &gate);
    let out = std::thread::scope(|scope| {
        let running = scope.spawn(|| run_launcher(launcher, &fds));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !gate.join("paused").exists() {
            if running.is_finished() {
                let out = running.join().unwrap();
                panic!("the launcher stopped before the pause: {out:?}");
            }
            assert!(std::time::Instant::now() < end, "the launcher never paused");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // The swap: the checked root becomes a symlink to the tokens.
        std::fs::rename(&tools, fx.root.join("shared/tools.orig")).unwrap();
        std::os::unix::fs::symlink(fx.root.join("tokens"), &tools).unwrap();
        std::fs::write(gate.join("go"), "").unwrap();
        running.join().unwrap()
    });
    let stdout = String::from_utf8_lossy(&out.stdout);
    let log = format!(
        "{stdout}{}{}",
        String::from_utf8_lossy(&out.stderr),
        fx.status()
    );
    assert_eq!(out.status.code(), Some(125), "{log}");
    assert!(!stdout.contains("tokens="), "the agent ran: {log}");
    assert!(
        fx.status().contains("changed after it was checked"),
        "{log}"
    );
}

/// Launches the probe with `extra` more read roots under an open-file
/// limit of `limit`; returns its stdout, or `None` where it can't run.
fn launch_with_budget(name: &str, extra: usize, limit: u64) -> Option<String> {
    let mut fx = Fixture::new(name);
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => {
            skip(&format!("no writable cgroup: {why}"));
            return None;
        }
    };
    let more: Vec<PathBuf> = (0..extra)
        .map(|i| {
            let dir = fx.root.join(format!("ro-{i}"));
            std::fs::create_dir(&dir).unwrap();
            dir
        })
        .collect();
    let spec = fx.write_spec_with(&cgroup, &more, &fx.token());
    let json = std::fs::read_to_string(&spec).unwrap();
    let json = json.replace(r#""open_files": 256"#, &format!(r#""open_files": {limit}"#));
    std::fs::write(&spec, json).unwrap();
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let out = run_jail(&spec, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let log = format!(
        "{stdout}{}{}",
        String::from_utf8_lossy(&out.stderr),
        fx.status()
    );
    if log.contains("Landlock filesystem confinement is NotEnforced") {
        skip(&format!("kernel without Landlock: {log}"));
        return None;
    }
    assert!(out.status.success(), "{log}");
    assert!(stdout.contains("fds=0,1,2,3,4\n"), "{log}");
    assert!(
        stdout.contains(&format!("nofile={limit}/{limit}\n")),
        "{log}"
    );
    Some(stdout)
}

/// The number after `opened=` in the probe's output.
fn opened(stdout: &str) -> usize {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix("opened="))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no opened= line: {stdout}"))
}

/// #1506 review: the launcher's pinned handles (one per root, the cwd and
/// the token) are setup descriptors, gone at the exec, so a low open-file
/// limit still confines and execs, and the agent gets exactly that limit:
/// with fds 0-4 held, it can open no more than the rest.
#[test]
fn a_low_open_file_limit_still_launches_and_binds_the_agent() {
    let _serial = serial();
    let Some(stdout) = launch_with_budget("nofile-low", 0, 8) else {
        return;
    };
    let n = opened(&stdout);
    assert!(n > 0 && n <= 8 - 5, "{stdout}");
}

/// #1506 review: more pinned roots than the agent's whole budget.
#[test]
fn pinned_handles_do_not_spend_the_agents_open_file_budget() {
    let _serial = serial();
    let Some(stdout) = launch_with_budget("nofile-many", 32, 16) else {
        return;
    };
    let n = opened(&stdout);
    assert!(n > 0 && n <= 16 - 5, "{stdout}");
}

/// #1412 (Codex review): a cwd below its write root, not equal to it, is
/// entered through the handle checked inside the jail, and `getcwd` names
/// it there.
#[test]
fn a_nested_cwd_is_entered_and_named_inside_the_jail() {
    let _serial = serial();
    let mut fx = Fixture::new("nested-cwd");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let nested = fx.root.join("work/deep/er");
    std::fs::create_dir_all(&nested).unwrap();
    let spec = fx.write_spec(&cgroup);
    let work = fx.root.join("work").display().to_string();
    let json = std::fs::read_to_string(&spec).unwrap().replacen(
        &format!(r#""cwd": {work:?}"#),
        &format!(r#""cwd": {:?}"#, nested.display().to_string()),
        1,
    );
    std::fs::write(&spec, json).unwrap();
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let out = run_jail(&spec, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let log = format!(
        "{stdout}{}{}",
        String::from_utf8_lossy(&out.stderr),
        fx.status()
    );
    assert!(out.status.success(), "{log}");
    assert!(
        stdout.contains(&format!("cwd={}\n", nested.display())),
        "{log}"
    );
}

/// #1412: the mux signals a block's whole process group (C76). The
/// launcher and the jail's init ignore it, so the agent alone gets the
/// signal, and the launcher exits as the agent did: 128 + SIGTERM.
#[test]
fn a_group_signal_reaches_the_agent_and_its_status_comes_back() {
    let _serial = serial();
    let mut fx = Fixture::new("signal");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let spec = fx.write_spec(&cgroup);
    let json = std::fs::read_to_string(&spec).unwrap();
    let exe = std::env::current_exe().unwrap().display().to_string();
    let json = json
        .replace(&format!("{exe:?}"), r#""/usr/bin/sh""#)
        .replace(
            r#"["--exact", "probe", "--nocapture", "--test-threads=1"]"#,
            r#"["-c", "echo started; exec sleep 30"]"#,
        );
    std::fs::write(&spec, json).unwrap();
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_lel-jail"));
    command.arg(&spec);
    let mut child = spawn_launcher(command, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    let group = i32::try_from(child.id()).unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut first = [0u8; 8];
    std::io::Read::read_exact(&mut stdout, &mut first).unwrap();
    assert_eq!(&first, b"started\n", "status: {}", fx.status());
    rusty_libc::process::killpg(group, rusty_libc::signal::SIGTERM).unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(128 + 15), "{status:?} {}", fx.status());
}

/// #1412 S2: with `net`, the jail's only way out is its port to the
/// gateway. The gateway's own address and the internet are unreachable.
#[test]
fn with_net_the_only_way_out_is_the_gateway() {
    use std::io::{Read, Write};
    let _serial = serial();
    let mut fx = Fixture::new("net");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let gateway = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = gateway.local_addr().unwrap();
    // The gateway accepts only once the launcher is placed: an accept in
    // flight holds the lowest free descriptor, which the placing needs.
    let (placed, go) = std::sync::mpsc::channel::<()>();
    let served = std::thread::spawn(move || {
        go.recv().unwrap();
        let (mut conn, _) = gateway.accept().unwrap();
        let mut asked = String::new();
        conn.read_to_string(&mut asked).unwrap();
        conn.write_all(format!("pong:{asked}").as_bytes()).unwrap();
    });
    let spec = fx.write_spec(&cgroup);
    let json = std::fs::read_to_string(&spec)
        .unwrap()
        .replace(
            r#""PATH": "/usr/bin:/bin""#,
            &format!(r#""PATH": "/usr/bin:/bin", "{NET_PORT}": "9750", "{NET_GATEWAY}": "{at}""#),
        )
        .replace(
            r#""program""#,
            &format!(r#""net": {{"gateway": "{at}", "listen": 9750}}, "program""#),
        );
    std::fs::write(&spec, json).unwrap();
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_lel-jail"));
    command.arg(&spec);
    let child = spawn_launcher(command, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    placed.send(()).unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let log = format!(
        "{stdout}{}{}",
        String::from_utf8_lossy(&out.stderr),
        fx.status()
    );
    assert!(out.status.success(), "{log}");
    served.join().unwrap();
    assert!(stdout.contains("via=pong:ping\n"), "{log}");
    assert!(stdout.contains("direct=ConnectionRefused\n"), "{log}");
    assert!(stdout.contains("internet=NetworkUnreachable\n"), "{log}");
    let host = std::fs::read_link("/proc/self/ns/net").unwrap();
    assert!(
        !stdout.contains(&format!("ns.net={}\n", host.display())),
        "{log}"
    );
}

/// Writes a spec whose agent runs `sh -c script`.
fn shell_spec(fx: &Fixture, cgroup: &Path, script: &str) -> PathBuf {
    let spec = fx.write_spec(cgroup);
    let json = std::fs::read_to_string(&spec).unwrap();
    let exe = std::env::current_exe().unwrap().display().to_string();
    let json = json
        .replace(&format!("{exe:?}"), r#""/usr/bin/sh""#)
        .replace(
            r#"["--exact", "probe", "--nocapture", "--test-threads=1"]"#,
            &format!(r#"["-c", {script:?}]"#),
        );
    std::fs::write(&spec, json).unwrap();
    spec
}

/// D351: the five device nodes work as on the host, `/dev/random` and
/// `/dev/urandom` read-only, and nothing else under `/dev` exists. Each
/// failed check exits with its own code.
#[test]
fn the_agent_gets_the_device_nodes_and_no_others() {
    let _serial = serial();
    let mut fx = Fixture::new("devices");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let script = "echo x >/dev/null || exit 10; \
        [ \"$(head -c 8 /dev/zero | wc -c)\" = 8 ] || exit 11; \
        [ \"$(head -c 8 /dev/urandom | wc -c)\" = 8 ] || exit 12; \
        head -c 8 /dev/random >/dev/null || exit 13; \
        (echo x >/dev/full) 2>/dev/null && exit 14; \
        (echo x >/dev/urandom) 2>/dev/null && exit 15; \
        [ -e /dev/tty ] && exit 16; \
        [ -e /dev/shm ] && exit 17; \
        exit 0";
    let spec = shell_spec(&fx, &cgroup, script);
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let out = run_jail(&spec, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    assert_eq!(out.status.code(), Some(0), "{:?} {}", out, fx.status());
}

/// Waits up to five seconds for `cgroup` to hold no process.
fn emptied(cgroup: &Path) -> Result<(), String> {
    let procs = cgroup.join("cgroup.procs");
    for _ in 0..500 {
        let left = std::fs::read_to_string(&procs).map_err(|e| e.to_string())?;
        if left.trim().is_empty() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err(format!(
        "still in {}: {}",
        procs.display(),
        std::fs::read_to_string(&procs).unwrap_or_default()
    ))
}

/// #1412: the agent leaves an orphan behind and exits 3. The init adopts
/// the orphan, exits with the agent's status, and the kernel ends the
/// orphan with the namespace: nothing is left in the block's cgroup.
#[test]
fn the_agents_status_comes_back_and_its_orphans_end_with_it() {
    let _serial = serial();
    let mut fx = Fixture::new("orphans");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let spec = shell_spec(&fx, &cgroup, "sh -c 'sleep 30 >/dev/null 2>&1 &'; exit 3");
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let started = std::time::Instant::now();
    let out = run_jail(&spec, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    assert_eq!(out.status.code(), Some(3), "{:?} {}", out, fx.status());
    assert!(started.elapsed().as_secs() < 10, "waited for the orphan");
    emptied(&cgroup).unwrap();
}

/// #1412: a launcher killed outright takes the init with it
/// (`PR_SET_PDEATHSIG`), and the init's end takes the agent.
#[test]
fn a_killed_launcher_takes_the_jail_with_it() {
    let _serial = serial();
    let mut fx = Fixture::new("launcher-killed");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let spec = shell_spec(&fx, &cgroup, "echo started; exec sleep 30");
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_lel-jail"));
    command.arg(&spec);
    let mut child = spawn_launcher(command, &[slot.as_raw_fd(), acp.as_raw_fd()]);
    let mut first = [0u8; 8];
    std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut first).unwrap();
    assert_eq!(&first, b"started\n", "status: {}", fx.status());
    child.kill().unwrap();
    child.wait().unwrap();
    emptied(&cgroup).unwrap();
}

/// #1412: closing the pty's master sends SIGHUP to the session leader
/// alone, which is now the launcher. It passes the hang-up on, so the agent
/// ends by it and its status comes back: 128 + SIGHUP.
#[test]
fn a_terminal_hang_up_reaches_the_agent() {
    hang_up_after(true);
}

/// #1412: a hang-up while the jail is still starting never leaves an agent
/// running. Before the launcher blocks SIGHUP the hang-up ends it, and with
/// it the jail; after, it waits until the agent has exec'd and then ends
/// the agent.
#[test]
fn a_hang_up_during_startup_still_reaches_the_agent() {
    hang_up_after(false);
}

/// Runs an agent under a pty and closes the master, after the agent says
/// `started` or straight away, and checks the agent ended by SIGHUP.
fn hang_up_after(started: bool) {
    let _serial = serial();
    let mut fx = Fixture::new("hang-up");
    let cgroup = match fx.make_cgroup() {
        Ok(cgroup) => cgroup,
        Err(why) => return skip(&format!("no writable cgroup: {why}")),
    };
    let spec = shell_spec(&fx, &cgroup, "echo started; exec sleep 30");
    let (master, slave) = rusty_libc::tty::openpty().unwrap();
    // SAFETY: openpty just returned both, and nothing else owns them.
    let (master, slave) = unsafe {
        use std::os::fd::FromRawFd;
        (
            std::os::fd::OwnedFd::from_raw_fd(master),
            std::os::fd::OwnedFd::from_raw_fd(slave),
        )
    };
    for fd in [&master, &slave] {
        rusty_libc::fd::fcntl(
            fd.as_raw_fd(),
            rusty_libc::fd::F_SETFD,
            rusty_libc::fd::FD_CLOEXEC,
        )
        .unwrap();
    }
    let name = std::fs::read_link(format!("/proc/self/fd/{}", slave.as_raw_fd())).unwrap();
    let tty = std::ffi::CString::new(name.into_os_string().into_encoded_bytes()).unwrap();
    drop(slave);
    let slot = File::create(fx.root.join("slot.lock")).unwrap();
    let (acp, _orch) = UnixStream::pair().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_lel-jail"));
    command.arg(&spec);
    let mut child = spawn_launcher_on(command, &[slot.as_raw_fd(), acp.as_raw_fd()], Some(tty));
    if started {
        let mut first = [0u8; 8];
        std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut first).unwrap();
        assert_eq!(&first, b"started\n", "status: {}", fx.status());
    }
    drop(master);
    let status = child.wait().unwrap();
    let by_hang_up = status.code() == Some(128 + 1);
    let launcher_hung_up = !started && status.signal() == Some(1);
    assert!(by_hang_up || launcher_hung_up, "{status:?} {}", fx.status());
    emptied(&cgroup).unwrap();
}
