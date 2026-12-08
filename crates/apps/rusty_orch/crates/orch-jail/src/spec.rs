//! `jail.json`: what orch writes for one agent session and `lel-jail` reads.
//!
//! Sans-IO. [`JailFile`] is the wire shape (unknown fields refused);
//! [`JailSpec::parse`] validates it once, at the boundary, so the launcher
//! only ever sees a spec that holds the v0 contract (LEL D107).
//! [`JailSpec::resolve`] repeats the token exclusion on what the paths
//! resolve to, with the resolver passed in. The resolver also hands back a
//! handle for each path, which the helper then opens instead of the name,
//! so the objects that were checked are the objects the rules land on.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use rusty_sandbox::{HelperRequest, Limits, SandboxSpec, Sockets};
use rusty_serde::{Deserialize, Serialize};

/// Where every session cgroup must live.
pub const CGROUP_ROOT: &str = "/sys/fs/cgroup/";
/// Variables the mux could use to reach its control socket (D13).
const MUX_PREFIX: &str = "RUSTY_MUX_";

/// `jail.json` as written: plain strings, every field explicit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[rusty_serde(deny_unknown_fields)]
pub struct JailFile {
    /// The session's cgroup directory, which the launcher joins.
    pub cgroup: String,
    /// The setup-error file orch created; empty after a successful exec.
    pub status: String,
    /// The agent's working directory, inside a write root.
    pub cwd: String,
    /// Readable and executable roots.
    pub read: Vec<String>,
    /// Writable roots.
    pub write: Vec<String>,
    /// Hard rlimits.
    pub limits: FileLimits,
    /// The agent's complete environment.
    pub env: BTreeMap<String, String>,
    /// The orch-minted token, by reference, so it never travels in the mux
    /// `Launch` or in this file.
    #[rusty_serde(default)]
    pub token: Option<FileToken>,
    /// Gateway-only egress (#1412). With it, the agent's only
    /// network is a loopback whose one open port leads to the gateway;
    /// without it, a loopback that leads nowhere (D322 item 6).
    #[rusty_serde(default)]
    pub net: Option<FileNet>,
    /// The program to exec (looked up on the environment's `PATH`).
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
}

/// The `limits` object of `jail.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[rusty_serde(deny_unknown_fields)]
pub struct FileLimits {
    /// CPU seconds, at least 1.
    pub cpu_secs: u64,
    /// Address-space limit in bytes.
    pub memory_bytes: u64,
    /// Largest writable file in bytes.
    pub file_bytes: u64,
    /// Open descriptor limit.
    pub open_files: u64,
    /// Process limit.
    pub processes: u64,
}

/// The `token` object of `jail.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[rusty_serde(deny_unknown_fields)]
pub struct FileToken {
    /// File holding the token, outside every root the agent can reach.
    pub file: String,
    /// Variable the agent receives it in.
    pub var: String,
}

/// The `net` object of `jail.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[rusty_serde(deny_unknown_fields)]
pub struct FileNet {
    /// The gateway, as a literal `ip:port`: no name to resolve.
    pub gateway: String,
    /// The port the agent reaches it on, at `127.0.0.1` inside the jail.
    pub listen: u16,
}

/// Gateway-only egress, validated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Net {
    /// Where the launcher's forwarder connects, outside the jail.
    pub gateway: std::net::SocketAddr,
    /// The jail's loopback port it accepts on.
    pub listen: u16,
}

/// A token the launcher reads and hands over in one variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// File holding the token; after [`JailSpec::resolve`], its handle.
    pub file: PathBuf,
    /// Variable the agent receives it in.
    pub var: String,
}

/// A path as the filesystem resolved it, and a name for that same object
/// that no rename or symlink can redirect (the launcher's is an `O_PATH`
/// descriptor's `/proc/self/fd/N`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Where the object is: what the exclusion is judged on.
    pub real: PathBuf,
    /// What the helper opens to reach it.
    pub handle: PathBuf,
}

/// A root or the cwd as the jail's mount namespace shows it (#1412): the
/// object pinned through `handle`, mounted at `real`, which is where it was
/// when checked. `asked` is the name the spec gave it; where that differs,
/// the namespace links it to `real`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bind {
    /// The path as `jail.json` spelled it.
    pub asked: PathBuf,
    /// Where it resolved to when checked.
    pub real: PathBuf,
    /// The pinned object.
    pub handle: PathBuf,
}

/// The handles [`JailSpec::resolve`] produced, in the sandbox's order, and
/// what the mount namespace binds.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Handles {
    read: Vec<PathBuf>,
    write: Vec<PathBuf>,
    binds: Vec<Bind>,
    cwd: Bind,
}

/// A validated jail spec.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JailSpec {
    cgroup: PathBuf,
    status: PathBuf,
    sandbox: SandboxSpec,
    handles: Option<Handles>,
    /// The cwd's handle inside the namespace, once [`JailSpec::with_cwd`]
    /// set it.
    cwd: Option<PathBuf>,
    token: Option<Token>,
    net: Option<Net>,
    program: OsString,
    args: Vec<OsString>,
}

impl JailSpec {
    /// Parses and validates `jail.json`.
    ///
    /// # Errors
    /// A message naming the first field that breaks the v0 contract.
    pub fn parse(json: &str) -> Result<Self, String> {
        let file: JailFile =
            rusty_serde::json::from_str(json).map_err(|e| format!("jail.json: {e}"))?;
        Self::validate(file)
    }

    /// Validates an already-decoded [`JailFile`].
    ///
    /// # Errors
    /// A message naming the first field that breaks the v0 contract.
    pub fn validate(file: JailFile) -> Result<Self, String> {
        let cgroup = cgroup_path(&file.cgroup)?;
        let status = absolute("status", &file.status)?;
        if let Some(name) = file.env.keys().find(|name| name.starts_with(MUX_PREFIX)) {
            return Err(format!(
                "env: {name} would point the agent at the mux (D13)"
            ));
        }
        if file.program.is_empty() {
            return Err("program: empty".into());
        }
        let l = file.limits;
        let cpu = core::time::Duration::from_secs(l.cpu_secs);
        // The helper enforces no wall clock; orch and the holder do (design §3).
        let limits = Limits::new(
            cpu,
            cpu,
            l.memory_bytes,
            l.file_bytes,
            l.open_files,
            l.processes,
        )
        .map_err(|e| format!("limits: {e}"))?;
        let sandbox = SandboxSpec::new(
            paths("read", &file.read)?,
            paths("write", &file.write)?,
            absolute("cwd", &file.cwd)?,
            file.env.into_iter().collect(),
            limits,
        )
        .map_err(|e| format!("sandbox: {e}"))?;
        let token = file.token.map(|t| token(&sandbox, t)).transpose()?;
        let net = file.net.map(net).transpose()?;
        Ok(Self {
            cgroup,
            status,
            sandbox,
            handles: None,
            cwd: None,
            token,
            net,
            program: file.program.into(),
            args: file.args.into_iter().map(Into::into).collect(),
        })
    }

    /// The cgroup directory to join.
    #[must_use]
    pub fn cgroup(&self) -> &Path {
        &self.cgroup
    }

    /// The setup-error file.
    #[must_use]
    pub fn status(&self) -> &Path {
        &self.status
    }

    /// The same spec checked on what `real` resolves the roots, `cwd` and
    /// the token file to, and granted through the handles it returns, so the
    /// exclusion holds for the objects the helper's rules will land on. Hand
    /// the result, not `self`, to the helper. `real` must fail for a path it
    /// can't resolve; a failure refuses the launch.
    ///
    /// # Errors
    /// When a path doesn't resolve, or the resolved token file or its
    /// directory is inside a resolved root.
    pub fn resolve(
        &self,
        real: impl Fn(&Path) -> Result<Resolved, String>,
    ) -> Result<Self, String> {
        self.resolve_roots(&real, &real)
    }

    /// [`Self::resolve`], resolving read roots with `read` and everything
    /// else (write roots, `cwd`, the token) with `real`.
    ///
    /// # Errors
    /// As [`Self::resolve`].
    pub fn resolve_roots(
        &self,
        real: impl Fn(&Path) -> Result<Resolved, String>,
        read: impl Fn(&Path) -> Result<Resolved, String>,
    ) -> Result<Self, String> {
        let all = |roots: &[PathBuf], f: &dyn Fn(&Path) -> Result<Resolved, String>| {
            roots.iter().map(|r| f(r)).collect::<Result<Vec<_>, _>>()
        };
        let (read, write, cwd) = (
            all(self.sandbox.read_roots(), &read)?,
            all(self.sandbox.write_roots(), &real)?,
            real(self.sandbox.cwd())?,
        );
        let binds = bind_all(&[
            (self.sandbox.read_roots(), read.as_slice()),
            (self.sandbox.write_roots(), write.as_slice()),
            (
                std::slice::from_ref(self.sandbox.cwd()),
                std::slice::from_ref(&cwd),
            ),
        ]);
        let cwd_bind = Bind {
            asked: self.sandbox.cwd().clone(),
            real: cwd.real.clone(),
            handle: cwd.handle.clone(),
        };
        let reals = |r: &[Resolved]| r.iter().map(|r| r.real.clone()).collect::<Vec<_>>();
        let handles = |r: &[Resolved]| r.iter().map(|r| r.handle.clone()).collect::<Vec<_>>();
        let sandbox = SandboxSpec::new(
            reals(&read),
            reals(&write),
            cwd.real.clone(),
            self.sandbox.env().to_vec(),
            *self.sandbox.limits(),
        )
        .map_err(|e| format!("sandbox (resolved): {e}"))?;
        let token = self
            .token
            .as_ref()
            .map(|t| resolved_token(&sandbox, t, &real))
            .transpose()?;
        Ok(Self {
            sandbox,
            handles: Some(Handles {
                read: handles(&read),
                write: handles(&write),
                binds,
                cwd: cwd_bind,
            }),
            token,
            ..self.clone()
        })
    }

    /// What the mount namespace binds: every root and the cwd, empty
    /// before [`JailSpec::resolve`].
    #[must_use]
    pub fn binds(&self) -> &[Bind] {
        self.handles.as_ref().map_or(&[], |h| &h.binds)
    }

    /// The cwd as pinned, `None` before [`JailSpec::resolve`].
    #[must_use]
    pub fn cwd_pin(&self) -> Option<&Bind> {
        self.handles.as_ref().map(|h| &h.cwd)
    }

    /// The same spec with the agent's cwd entered through `cwd`, a handle
    /// to the pinned directory opened inside the namespace, rather than by
    /// its name, which a rename on the host could move.
    #[must_use]
    pub fn with_cwd(self, cwd: PathBuf) -> Self {
        Self {
            cwd: Some(cwd),
            ..self
        }
    }

    /// The same spec with setup errors going to `status`, a name for the
    /// status file that still reaches it once the namespace hides its path.
    #[must_use]
    pub fn with_status(self, status: PathBuf) -> Self {
        Self { status, ..self }
    }

    /// Gateway-only egress, if the spec asks for it.
    #[must_use]
    pub fn net(&self) -> Option<Net> {
        self.net
    }

    /// The token reference, if the session has one.
    #[must_use]
    pub fn token(&self) -> Option<&Token> {
        self.token.as_ref()
    }

    /// The helper request, with the token's value added to the environment
    /// and the jail's device nodes added to the roots.
    /// Sockets are fixed to [`Sockets::InternetOnly`]: no Unix or abstract
    /// socket can be created, so a leaked mux path is useless (design §4).
    #[must_use]
    pub fn helper_request(&self, token_value: Option<String>) -> HelperRequest {
        let limits = self.sandbox.limits();
        let mut env = self.sandbox.env().to_vec();
        if let (Some(token), Some(value)) = (&self.token, token_value) {
            env.push((token.var.clone(), value));
        }
        // The cwd goes by the handle `with_cwd` gave, opened inside the
        // namespace, so `getcwd` names it there; else by name.
        let (mut read, mut write) = match &self.handles {
            Some(h) => (h.read.clone(), h.write.clone()),
            None => (
                self.sandbox.read_roots().to_vec(),
                self.sandbox.write_roots().to_vec(),
            ),
        };
        // The device nodes `ns` binds; Landlock grants only file rights on
        // them (D351).
        read.extend(crate::ns::DEV_READ.iter().map(PathBuf::from));
        write.extend(crate::ns::DEV_WRITE.iter().map(PathBuf::from));
        HelperRequest {
            status: self.status.clone(),
            cwd: self
                .cwd
                .clone()
                .unwrap_or_else(|| self.sandbox.cwd().clone()),
            cpu_secs: limits.cpu().as_secs(),
            memory_bytes: limits.memory_bytes(),
            file_bytes: limits.file_bytes(),
            open_files: limits.open_files(),
            processes: limits.processes(),
            read,
            write,
            env,
            sockets: Sockets::InternetOnly,
            program: self.program.clone(),
            args: self.args.clone(),
        }
    }
}

/// Pairs each asked path with what it resolved to.
fn bind_all(groups: &[(&[PathBuf], &[Resolved])]) -> Vec<Bind> {
    groups
        .iter()
        .flat_map(|(asked, resolved)| asked.iter().zip(resolved.iter()))
        .map(|(asked, r)| Bind {
            asked: asked.clone(),
            real: r.real.clone(),
            handle: r.handle.clone(),
        })
        .collect()
}

fn net(raw: FileNet) -> Result<Net, String> {
    let gateway = raw
        .gateway
        .parse::<std::net::SocketAddr>()
        .map_err(|_| format!("net.gateway: {:?} is not a literal ip:port", raw.gateway))?;
    if gateway.port() == 0 || raw.listen == 0 {
        return Err("net: a port of 0".into());
    }
    Ok(Net {
        gateway,
        listen: raw.listen,
    })
}

fn paths(field: &str, raw: &[String]) -> Result<Vec<PathBuf>, String> {
    raw.iter().map(|p| absolute(field, p)).collect()
}

fn absolute(field: &str, raw: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(raw);
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(format!(
            "{field}: {raw:?} is not an absolute path without .."
        ));
    }
    Ok(path)
}

fn cgroup_path(raw: &str) -> Result<PathBuf, String> {
    let path = absolute("cgroup", raw)?;
    let root = Path::new(CGROUP_ROOT);
    if !path.starts_with(root) || path == root {
        return Err(format!("cgroup: {raw:?} is not below {CGROUP_ROOT}"));
    }
    Ok(path)
}

/// Whether `path` is a root or below one, which is what Landlock grants.
fn beneath_a_root(sandbox: &SandboxSpec, path: &Path) -> bool {
    sandbox
        .read_roots()
        .iter()
        .chain(sandbox.write_roots())
        .any(|root| path.starts_with(root))
}

/// D107: neither the token file nor the directory of tokens it sits in may
/// be reachable, judged on resolved paths on both sides. The token is then
/// read through its handle.
fn resolved_token(
    sandbox: &SandboxSpec,
    token: &Token,
    real: &impl Fn(&Path) -> Result<Resolved, String>,
) -> Result<Token, String> {
    let Resolved { real: file, handle } = real(&token.file)?;
    let dir = file
        .parent()
        .ok_or_else(|| format!("token.file: {} has no directory", file.display()))?;
    if sandbox.can_reach(&file) || beneath_a_root(sandbox, dir) {
        return Err(format!(
            "token.file: {} resolves to {}, which a sandbox root reaches",
            token.file.display(),
            file.display()
        ));
    }
    Ok(Token {
        file: handle,
        var: token.var.clone(),
    })
}

fn token(sandbox: &SandboxSpec, raw: FileToken) -> Result<Token, String> {
    let file = absolute("token.file", &raw.file)?;
    if sandbox.can_reach(&file) {
        return Err(format!("token.file: {} is inside a sandbox root", raw.file));
    }
    if raw.var.is_empty() || raw.var.contains('=') || raw.var.starts_with(MUX_PREFIX) {
        return Err(format!("token.var: {:?} is not a usable name", raw.var));
    }
    if sandbox.env().iter().any(|(name, _)| *name == raw.var) {
        return Err(format!("token.var: {} is already in env", raw.var));
    }
    Ok(Token { file, var: raw.var })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> String {
        r#"{
          "cgroup": "/sys/fs/cgroup/lel/t/c/1",
          "status": "/srv/b/c/1/status",
          "cwd": "/srv/wt/c",
          "read": ["/usr", "/lib"],
          "write": ["/srv/wt/c"],
          "limits": {"cpu_secs": 60, "memory_bytes": 1073741824, "file_bytes": 1048576,
                     "open_files": 256, "processes": 64},
          "env": {"PATH": "/usr/bin", "TERM": "xterm-256color"},
          "token": {"file": "/srv/tokens/c-1", "var": "LEL_TOKEN"},
          "program": "agent",
          "args": ["--acp-fd", "4"]
        }"#
        .into()
    }

    fn with(from: &str, to: &str) -> Result<JailSpec, String> {
        let json = good();
        assert!(json.contains(from), "fixture lacks {from}");
        JailSpec::parse(&json.replace(from, to))
    }

    #[test]
    fn a_good_spec_becomes_an_internet_only_request_with_the_token() {
        let spec = JailSpec::parse(&good()).unwrap();
        assert_eq!(spec.cgroup(), Path::new("/sys/fs/cgroup/lel/t/c/1"));
        let req = spec.helper_request(Some("secret".into()));
        assert_eq!(req.sockets, Sockets::InternetOnly);
        assert!(req.env.contains(&("LEL_TOKEN".into(), "secret".into())));
        assert_eq!(req.args, [OsString::from("--acp-fd"), "4".into()]);
        assert_eq!(req.cpu_secs, 60);
    }

    #[test]
    fn net_takes_a_literal_gateway_and_nonzero_ports_only() {
        let at = r#""program""#;
        let ok = with(
            at,
            r#""net": {"gateway": "10.0.0.2:8443", "listen": 9000}, "program""#,
        )
        .unwrap();
        assert_eq!(
            ok.net(),
            Some(Net {
                gateway: "10.0.0.2:8443".parse().unwrap(),
                listen: 9000
            })
        );
        assert_eq!(JailSpec::parse(&good()).unwrap().net(), None, "optional");
        for (bad, field) in [
            (
                r#"{"gateway": "gw.lan:8443", "listen": 9000}"#,
                "net.gateway",
            ),
            (r#"{"gateway": "10.0.0.2", "listen": 9000}"#, "net.gateway"),
            (r#"{"gateway": "10.0.0.2:0", "listen": 9000}"#, "port of 0"),
            (r#"{"gateway": "10.0.0.2:8443", "listen": 0}"#, "port of 0"),
            (
                r#"{"gateway": "10.0.0.2:8443", "listen": 9000, "internet": true}"#,
                "internet",
            ),
        ] {
            let err = with(at, &format!(r#""net": {bad}, "program""#)).unwrap_err();
            assert!(err.contains(field), "{bad}: {err}");
        }
    }

    #[test]
    fn an_unknown_field_is_refused() {
        let err = with(r#""program""#, r#""sockets": "internet", "program""#).unwrap_err();
        assert!(err.contains("jail.json"), "{err}");
    }

    #[test]
    fn relative_and_escaping_paths_are_refused() {
        assert!(with("/srv/b/c/1/status", "status")
            .unwrap_err()
            .contains("status"));
        assert!(with(r#""/usr""#, r#""usr""#)
            .unwrap_err()
            .starts_with("read"));
        let err = with("/sys/fs/cgroup/lel/t/c/1", "/sys/fs/cgroup/../x").unwrap_err();
        assert!(err.contains("cgroup"), "{err}");
    }

    #[test]
    fn parent_components_are_refused_in_every_sandbox_path() {
        for (from, to, field) in [
            (r#""/lib""#, r#""/srv/public/../tokens""#, "read"),
            (
                r#""write": ["/srv/wt/c"]"#,
                r#""write": ["/srv/wt/c/../.."]"#,
                "write",
            ),
            (r#""cwd": "/srv/wt/c""#, r#""cwd": "/srv/wt/c/../c""#, "cwd"),
            ("/srv/tokens/c-1", "/srv/wt/../tokens/c-1", "token.file"),
        ] {
            let err = with(from, to).unwrap_err();
            assert!(err.starts_with(field), "{field}: {err}");
        }
    }

    /// A resolver that maps `alias` prefixes to their targets, as symlinks would.
    fn links<'a>(
        aliases: &'a [(&'a str, &'a str)],
    ) -> impl Fn(&Path) -> Result<Resolved, String> + 'a {
        move |p: &Path| {
            let real = aliases
                .iter()
                .find_map(|(alias, target)| {
                    p.strip_prefix(alias)
                        .ok()
                        .map(|rest| Path::new(target).join(rest))
                })
                .unwrap_or_else(|| p.to_path_buf());
            Ok(Resolved {
                handle: real.clone(),
                real,
            })
        }
    }

    #[test]
    fn symlink_aliases_of_roots_or_the_token_are_judged_on_where_they_lead() {
        // A read root that is a symlink to the token directory.
        let spec = with(r#""/lib""#, r#""/srv/public""#).unwrap();
        let err = spec
            .resolve(links(&[("/srv/public", "/srv/tokens")]))
            .unwrap_err();
        assert!(err.contains("a sandbox root reaches"), "{err}");
        // A token path that is a symlink into a write root.
        let spec = with("/srv/tokens/c-1", "/srv/tok/c-1").unwrap();
        let err = spec
            .resolve(links(&[("/srv/tok", "/srv/wt/c")]))
            .unwrap_err();
        assert!(err.contains("a sandbox root reaches"), "{err}");
        // A root above the token directory, reached through a symlink.
        let spec = with(r#""/lib""#, r#""/data""#).unwrap();
        let err = spec.resolve(links(&[("/data", "/srv")])).unwrap_err();
        assert!(err.contains("a sandbox root reaches"), "{err}");
    }

    #[test]
    fn resolve_hands_on_the_resolved_paths_and_fails_closed() {
        let spec = with(r#""/lib""#, r#""/lib64""#).unwrap();
        let real = spec
            .resolve(links(&[
                ("/lib64", "/usr/lib64"),
                ("/srv/tokens", "/run/t"),
            ]))
            .unwrap();
        let req = real.helper_request(None);
        assert!(req.read.contains(&PathBuf::from("/usr/lib64")));
        assert_eq!(real.token().unwrap().file, Path::new("/run/t/c-1"));
        let err = spec
            .resolve(|p: &Path| Err::<Resolved, _>(format!("{}: gone", p.display())))
            .unwrap_err();
        assert!(err.contains("gone"), "{err}");
    }

    #[test]
    fn the_helper_is_given_the_handles_and_the_namespace_every_bind() {
        let spec = JailSpec::parse(&good()).unwrap();
        let n = std::cell::Cell::new(10);
        let pinned = spec
            .resolve(|p: &Path| {
                n.set(n.get() + 1);
                Ok(Resolved {
                    real: p.to_path_buf(),
                    handle: PathBuf::from(format!("/proc/self/fd/{}", n.get())),
                })
            })
            .unwrap();
        let req = pinned.helper_request(None);
        let fd = |n: u32| PathBuf::from(format!("/proc/self/fd/{n}"));
        let dev = |n: &str| PathBuf::from(n);
        assert_eq!(
            req.read,
            [fd(11), fd(12), dev("/dev/random"), dev("/dev/urandom")]
        );
        assert_eq!(
            req.write,
            [fd(13), dev("/dev/null"), dev("/dev/zero"), dev("/dev/full")]
        );
        assert_eq!(req.cwd, Path::new("/srv/wt/c"), "the bind's name");
        assert_eq!(pinned.token().unwrap().file, fd(15));
        let binds: Vec<_> = pinned
            .binds()
            .iter()
            .map(|b| (b.asked.as_path(), b.handle.clone()))
            .collect();
        assert_eq!(
            binds,
            [
                (Path::new("/usr"), fd(11)),
                (Path::new("/lib"), fd(12)),
                (Path::new("/srv/wt/c"), fd(13)),
                (Path::new("/srv/wt/c"), fd(14)),
            ]
        );
        assert!(spec.binds().is_empty(), "nothing to bind before resolve");
        let moved = pinned.with_status(fd(16));
        assert_eq!(moved.helper_request(None).status, fd(16));
        assert_eq!(moved.cwd_pin().map(|b| b.handle.clone()), Some(fd(14)));
        let entered = moved.with_cwd(fd(17));
        assert_eq!(
            entered.helper_request(None).cwd,
            fd(17),
            "the handle once given"
        );
    }

    #[test]
    fn a_cgroup_outside_the_cgroup_tree_is_refused() {
        assert!(with("/sys/fs/cgroup/lel/t/c/1", "/tmp/cg").is_err());
        assert!(with("/sys/fs/cgroup/lel/t/c/1", "/sys/fs/cgroup/").is_err());
    }

    #[test]
    fn a_cwd_outside_the_write_roots_is_refused() {
        let err = with(r#""cwd": "/srv/wt/c""#, r#""cwd": "/usr""#).unwrap_err();
        assert!(err.contains("sandbox"), "{err}");
    }

    #[test]
    fn a_mux_variable_is_refused_in_env_and_as_the_token_var() {
        let err = with(r#""TERM""#, r#""RUSTY_MUX_SOCKET""#).unwrap_err();
        assert!(err.contains("D13"), "{err}");
        let err = with(r#""LEL_TOKEN""#, r#""RUSTY_MUX_SOCKET""#).unwrap_err();
        assert!(err.contains("token.var"), "{err}");
    }

    #[test]
    fn a_token_inside_a_root_or_shadowing_env_is_refused() {
        let err = with("/srv/tokens/c-1", "/srv/wt/c/token").unwrap_err();
        assert!(err.contains("inside a sandbox root"), "{err}");
        let err = with(r#""LEL_TOKEN""#, r#""PATH""#).unwrap_err();
        assert!(err.contains("already in env"), "{err}");
    }

    #[test]
    fn zero_limits_and_an_empty_program_are_refused() {
        assert!(with(r#""cpu_secs": 60"#, r#""cpu_secs": 0"#)
            .unwrap_err()
            .contains("limits"));
        assert!(with(r#""program": "agent""#, r#""program": """#)
            .unwrap_err()
            .contains("program"));
    }

    #[test]
    fn a_spec_without_a_token_adds_no_variable() {
        let json = good().replace(
            r#""token": {"file": "/srv/tokens/c-1", "var": "LEL_TOKEN"},"#,
            "",
        );
        let spec = JailSpec::parse(&json).unwrap();
        assert!(spec.token().is_none());
        assert_eq!(spec.helper_request(None).env.len(), 2);
    }
}
