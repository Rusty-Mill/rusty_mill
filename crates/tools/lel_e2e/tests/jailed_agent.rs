//! Let Em Loose #1382 slice 4b: a jailed toy agent reaches its tools only
//! through the gateway, with the token orch minted for it (726-sandbox-design
//! §2, §9.4; D298). This is the card's "Done when" for tokens and egress.
//!
//! orch mints the token and writes it through its token guard, exactly as in
//! slice 4a. The real `lel-jail` launches the toy agent with that guard's
//! file in the `token` slot and `net` pointing at the real gateway, so the
//! agent's only network is a loopback whose one port leads there (#1412 S2).
//! The toy agent is this test binary again, run as [`toy_agent`]: it reports
//! what it reached, and the test checks the report. When the session ends,
//! orch's guard revokes the token, and the gateway refuses it from then on.
//!
//! It needs a writable cgroup2 directory and unprivileged namespaces, as
//! `orch-jail`'s own suite does. Without them it skips, except where
//! `LEL_TEST_CGROUP` says the host was provisioned (CI's acceptance job),
//! where a missing prerequisite fails it. One test per binary: the launch
//! places descriptors at 3 and 4, which a parallel test could race for.

#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::fs::File;
use std::net::{SocketAddr, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use orch_jail::spec::{FileLimits, FileNet, JailFile};
use rusty_libc::fd::{F_DUPFD_CLOEXEC, F_GETFD, close, dup2, fcntl};
use rusty_orch::builder::token;

mod support;
use support::*;

/// Set only in the jail: the toy agent's mode.
const AGENT: &str = "LEL_E2E_AGENT";
/// The jail's loopback port to the gateway, and the gateway's own address.
const LISTEN: &str = "LEL_E2E_LISTEN";
const DIRECT: &str = "LEL_E2E_DIRECT";
/// The port `net` opens inside the jail.
const PORT: u16 = 9760;
/// An address on the internet (TEST-NET-1) that the jail must not reach.
const INTERNET: &str = "192.0.2.1:80";
/// The cgroup2 directory CI provisions; with it set the test never skips.
const CGROUP_BASE: &str = "LEL_TEST_CGROUP";
/// The built `lel-jail`, as CI's acceptance job exports it.
const JAIL_BIN: &str = "JAIL_TEST_BIN";

/// The toy agent, run only inside the jail; a no-op in an ordinary run.
/// It prints one `key=value` line per thing it tried.
#[rusty_tokio::test]
async fn toy_agent() {
    if std::env::var_os(AGENT).is_none() {
        return;
    }
    let listen = std::env::var(LISTEN).unwrap_or_default();
    let url = format!("http://127.0.0.1:{listen}/mcp");
    let bearer = std::env::var(token::VAR).ok();
    // libtest has started a `test toy_agent ...` line; begin a fresh one.
    println!();
    println!("token={}", if bearer.is_some() { "set" } else { "unset" });
    match connect(&url, bearer).await {
        Ok(client) => {
            println!("tools={}", tools(&client).await.join(","));
            println!("read={}", outcome(call(&client, "sandbox_read").await));
            println!("rm={}", outcome(call(&client, "sandbox_rm").await));
        }
        Err(err) => println!("session=refused {err}"),
    }
    let anonymous = connect(&url, None).await.map(|_| "admitted".to_owned());
    println!("no_token={}", outcome(anonymous));
    println!(
        "direct={}",
        reach(&std::env::var(DIRECT).unwrap_or_default())
    );
    println!("internet={}", reach(INTERNET));
    std::process::exit(0);
}

async fn connect(url: &str, bearer: Option<String>) -> Result<mcp::Client, String> {
    let mut config = mcp::HttpConfig::new(url.to_owned());
    config.bearer_token = bearer;
    mcp::connect_with(config).await.map_err(|e| e.to_string())
}

fn outcome(result: Result<String, String>) -> String {
    result.unwrap_or_else(|e| format!("error {}", e.replace('\n', " ")))
}

/// What a direct TCP connection to `addr` gets, as an `io::ErrorKind`.
fn reach(addr: &str) -> String {
    let Ok(addr) = addr.parse::<SocketAddr>() else {
        return "bad address".into();
    };
    TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .map_or_else(|e| format!("{:?}", e.kind()), |_| "ok".into())
}

#[rusty_tokio::test]
async fn a_jailed_agent_reaches_its_tools_only_through_the_gateway() {
    // Held before anything else opens a descriptor, so the launch can place
    // its own at 3 and 4 without clobbering the gateway's.
    let reserved = Reserved::low();
    let Some(jail) = Jail::new() else { return };
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let minted = minted(&signer(PEM, BUILDER), 1, now());
    let guard = gateway.hand_out(1, &minted);
    let at: SocketAddr = format!("127.0.0.1:{}", gateway.port)
        .parse()
        .expect("an address");
    let spec = jail.spec(guard.path(), at);

    let out = jail.launch(&spec, reserved).await;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let log = format!(
        "{stdout}{}{}",
        String::from_utf8_lossy(&out.stderr),
        jail.status()
    );
    assert!(out.status.success(), "{:?}: {log}", out.status);
    let saw = |line: &str| stdout.lines().any(|l| l == line);
    assert!(saw("token=set"), "{log}");
    assert!(saw("tools=sandbox_exec,sandbox_read"), "{log}");
    assert!(saw("read=sandbox:read"), "{log}");
    assert!(
        stdout.contains("rm=error") && stdout.contains("not permitted"),
        "the lens still applies: {log}"
    );
    assert!(
        stdout.contains("no_token=error") && stdout.contains("401"),
        "{log}"
    );
    assert!(saw("direct=ConnectionRefused"), "{log}");
    assert!(saw("internet=NetworkUnreachable"), "{log}");

    // The session is over: orch's guard revokes the token as it drops.
    drop(guard);
    rusty_tokio::time::sleep(Duration::from_millis(2_500)).await;
    let err = refused(gateway.client(Some(&minted.token)).await);
    assert!(err.contains("401") || err.contains("revoked"), "got: {err}");
    gateway.shutdown.cancel();
}

/// Descriptors 3 and 4, held open on `/dev/null` while free, so nothing
/// else takes them before the launch places the slot lock and ACP there.
struct Reserved(Vec<i32>);

impl Reserved {
    fn low() -> Reserved {
        let null = File::open("/dev/null").expect("/dev/null");
        let held = [3, 4]
            .into_iter()
            .filter(|&fd| fcntl(fd, F_GETFD, 0).is_err())
            .inspect(|&fd| {
                dup2(null.as_raw_fd(), fd).expect("reserve a descriptor");
            })
            .collect();
        Reserved(held)
    }
}

impl Drop for Reserved {
    fn drop(&mut self) {
        for &fd in &self.0 {
            let _ = close(fd);
        }
    }
}

/// One jail: its directories, its session cgroup and the launcher.
struct Jail {
    root: tempfile::TempDir,
    cgroup: PathBuf,
    bin: PathBuf,
}

impl Jail {
    /// The jail's prerequisites, or `None` after saying why it skips.
    fn new() -> Option<Jail> {
        let found = launcher().and_then(|bin| session_cgroup().map(|cgroup| (bin, cgroup)));
        let (bin, cgroup) = match found {
            Ok(found) => found,
            Err(why) => {
                skip(&why);
                return None;
            }
        };
        let root = tempfile::tempdir().expect("a temp dir");
        std::fs::create_dir(root.path().join("work")).expect("the work dir");
        File::create(root.path().join("status")).expect("the status file");
        Some(Jail { root, cgroup, bin })
    }

    /// orch's spec shape for the toy agent: system roots read-only, one
    /// work dir, the token by reference, and gateway-only egress.
    fn spec(&self, token_file: &Path, gateway: SocketAddr) -> PathBuf {
        let exe = std::env::current_exe().expect("the test binary");
        let mut read: Vec<String> = ["/usr", "/lib", "/lib64", "/etc", "/proc"]
            .into_iter()
            .filter(|p| Path::new(p).exists())
            .map(String::from)
            .collect();
        read.push(parent(&exe).display().to_string());
        let work = self.root.path().join("work").display().to_string();
        let env = BTreeMap::from([
            (AGENT.to_owned(), "1".to_owned()),
            (LISTEN.to_owned(), PORT.to_string()),
            (DIRECT.to_owned(), gateway.to_string()),
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ]);
        let file = JailFile {
            cgroup: self.cgroup.display().to_string(),
            status: self.root.path().join("status").display().to_string(),
            cwd: work.clone(),
            read,
            write: vec![work],
            limits: FileLimits {
                cpu_secs: 60,
                memory_bytes: 4 << 30,
                file_bytes: 1 << 20,
                open_files: 256,
                processes: 4096,
            },
            env,
            token: Some(token::slot(token_file)),
            net: Some(FileNet {
                gateway: gateway.to_string(),
                listen: PORT,
            }),
            program: exe.display().to_string(),
            args: ["--exact", "toy_agent", "--nocapture", "--test-threads=1"]
                .map(String::from)
                .to_vec(),
        };
        let path = self.root.path().join("jail.json");
        let json = rusty_serde::json::to_string(&file).expect("jail.json serializes");
        std::fs::write(&path, json).expect("write jail.json");
        path
    }

    /// Runs `lel-jail` the way the mux does, with the slot lock at fd 3 and
    /// ACP at fd 4, in a process group of its own; waits off the runtime so
    /// the gateway keeps serving.
    #[allow(unsafe_code)]
    async fn launch(&self, spec: &Path, reserved: Reserved) -> Output {
        let slot = File::create(self.root.path().join("slot.lock")).expect("the slot lock");
        let (acp, _orch) = UnixStream::pair().expect("the ACP pair");
        let high = |fd: i32| fcntl(fd, F_DUPFD_CLOEXEC, 8).expect("dup above the targets");
        let sources = [high(slot.as_raw_fd()), high(acp.as_raw_fd())];
        let mut command = Command::new(&self.bin);
        command.arg(spec);
        // SAFETY: only raw dup2 syscalls run between fork and exec.
        unsafe {
            command.pre_exec(move || {
                for (target, fd) in [3, 4].into_iter().zip(sources) {
                    dup2(fd, target).map_err(|_| std::io::Error::other("placing a descriptor"))?;
                }
                Ok(())
            });
        }
        command
            .process_group(0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().expect("lel-jail starts");
        drop(reserved);
        for fd in sources {
            close(fd).expect("close the source");
        }
        rusty_tokio::task::spawn_blocking(move || child.wait_with_output())
            .await
            .expect("the waiter")
            .expect("lel-jail's output")
    }

    fn status(&self) -> String {
        std::fs::read_to_string(self.root.path().join("status")).unwrap_or_default()
    }
}

impl Drop for Jail {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.cgroup);
    }
}

fn parent(path: &Path) -> &Path {
    path.parent().expect("a file has a parent")
}

/// `JAIL_TEST_BIN`, or the `lel-jail` cargo built beside this test.
fn launcher() -> Result<PathBuf, String> {
    if let Some(bin) = std::env::var_os(JAIL_BIN) {
        return Ok(PathBuf::from(bin));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bin = parent(parent(&exe)).join("lel-jail");
    if bin.exists() {
        return Ok(bin);
    }
    Err(format!(
        "no lel-jail: set {JAIL_BIN} or build it (cargo build -p orch-jail)"
    ))
}

/// A fresh session cgroup under [`CGROUP_BASE`] or the cgroup2 mount.
fn session_cgroup() -> Result<PathBuf, String> {
    let base = match std::env::var_os(CGROUP_BASE) {
        Some(base) => PathBuf::from(base),
        None => cgroup2_mount()?,
    };
    let dir = base.join(format!("lel-e2e-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    Ok(dir)
}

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

/// Skips where the host lacks a prerequisite; fails where [`CGROUP_BASE`]
/// says the host was provisioned to run this.
fn skip(why: &str) {
    assert!(
        std::env::var_os(CGROUP_BASE).is_none(),
        "{CGROUP_BASE} is set, so this test must run: {why}"
    );
    eprintln!("skipping: {why}");
}
