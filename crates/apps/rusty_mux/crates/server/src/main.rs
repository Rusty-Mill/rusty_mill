//! `rusty-mux-server [--udp ADDR[:PORT|:LO-HI]] [--udp-idle SECS] [--udp-lifetime SECS]
//! [--config FILE] [--git-base DIR]... [<socket>]`: serves rusty_mux on a Unix socket: the one named, else
//! `$RUSTY_MUX_SOCKET`, else the default, `$XDG_RUNTIME_DIR/rusty_mux/default.sock`
//! (`%LOCALAPPDATA%\rusty_mux\default.sock` on Windows), whose directory
//! the server makes private to the user (C69). A server never removes a
//! name it didn't make: if a server already answers there it refuses to
//! start, and anything there that is not a socket stays; a socket nothing
//! answers on is replaced. With `--idle-exit SECS` the server stops
//! cleanly once it has had no block and no client for SECS; it never stops
//! while a block lives. `rusty-mux` and `wheelhouse` start a server this
//! way when nothing answers on the default socket.
//!
//! On Linux the server also takes its socket from systemd (socket
//! activation, `LISTEN_PID`/`LISTEN_FDS`), as the user units in
//! `dist/systemd/` set up; it then binds nothing and leaves the name to
//! systemd. The socket argument, if any, only names the state directory. Each new block runs
//! `$SHELL` (or `/bin/sh`) in `$HOME` (or `/`), unless the config file's
//! `server` section names a command or directory. The file is `--config`,
//! else `$RUSTY_MUX_CONFIG`, else `$XDG_CONFIG_HOME/rusty_mux/config.json`
//! (or `~/.config/rusty_mux/config.json`); a missing file sets nothing and
//! a bad one stops the server before it starts. `reload-config` reads it
//! again, keeping what it had if the file has gone bad.
//!
//! `--park-after SECS` (off unless given; `0` off) parks a block left idle that long
//! (C22): its screen is encoded and dropped from memory, and rebuilt on its
//! next use.
//!
//! Each `--plugin NAME=PATH` (C66) serves blocks of type `NAME` with the program at the
//! absolute `PATH`: `rusty-mux-ctl create-block --type NAME` starts one. The server runs
//! only what is named here, never searches `PATH`, and does not sandbox the plugin; a
//! server with none offers no plugin blocks. See `docs/projects/mux/C66-BLOCK-PLUGINS.md`.
//!
//! Each `--git-base DIR` names a directory whose repositories a workspace's own
//! repository may borrow objects from through `objects/info/alternates`, which
//! `terminal.workspace-touched-by` then reads (absolute alternates only, read
//! without following links). Each base is opened once at start and read through
//! that descriptor; a bad one stops the server. Without one, a repository that
//! borrows is refused.
//!
//! Production limits (C23), each 0 for none: `--max-blocks` (default 1024),
//! `--max-blocks-per-principal` (256, counted over the sessions a principal
//! created), `--max-sessions` (256), `--max-sessions-per-principal` (64),
//! `--input-rate` (bytes a client may type per second, 4 MiB; a refusal says
//! how long to wait), `--api-history` (recent API calls kept for
//! `rusty-mux-ctl api history`, 256, 0 keeps none; C67) and `--scrollback` (lines a new block keeps in memory,
//! at most 10,000). A refusal is a failure with code `LimitReached`. With a
//! state directory the server writes `audit/audit.log` there (owner-only, one
//! JSON line per connect, attach, takeover, lease, grant, share, block and
//! refusal; never terminal contents), rotated at 8 MiB; `--no-audit` turns
//! it off.
//!
//! With `--udp` the server also listens for UDP on `ADDR`, port 60001 unless
//! given, and offers each client an association there to move its
//! connections onto (docs/projects/mux/UDP-TRANSPORT.md). A silent
//! association, and its clients, last `--udp-idle` seconds (a day unless
//! given).
//!
//! `--udp` also takes a range, `ADDR:LO-HI` (`LO` at least 1024): the server binds the
//! first free port in it. The login front door's `--udp-ports ADDR:LO-HI` gives each
//! account's server one, with `--udp-idle 3600`; the front door opens no UDP socket
//! (docs/projects/mux/UDP-ACCOUNTS.md).
//!
//! `rusty-mux-server --shared ALLOW [--config FILE] [--state DIR | --no-state]
//! <socket>` (Linux) is one server that also serves the users `ALLOW` lists
//! (C26 shared mode); its socket is open to every local user, and the list
//! decides. SIGHUP reads the list again. See `shared.rs`. With `--tailnet`,
//! `--pairing FILE` also admits an unlisted tailnet peer that sends a live
//! pairing token first (C57, docs/projects/mux/PAIRING.md); `rusty-mux-ctl pair`
//! makes the tokens in `FILE`, and the server keeps the paired peers there.
//!
//! `rusty-mux-server --hub --listen ADDR:PORT [...]` runs the mesh hub
//! (coordination, DERP relay and STUN) instead of a mux server: no sessions,
//! no socket. The flags are `ts_hub::launch`'s (`--hub --help` lists them);
//! SIGHUP reads its keys and policy files again (docs/projects/mux/MESH.md).
//!
//! `rusty-mux-server --login MAP [--runtime DIR] [--udp-ports ADDR:LO-HI] [--tailnet ADDR:PORT]
//! <socket>` runs login
//! mode's front door instead (Linux, normally as root): any local user may
//! connect, and `MAP` says which account each may use; each account gets a
//! server of its own under `DIR` (`/run/rusty-mux` unless given). SIGHUP
//! reads `MAP` again. The front door starts each account's server with
//! `--forwarded-by UID`, which serves a peer of that uid only after the
//! preface naming who it verified. `--tailnet` also takes tailnet peers
//! (C27) that `MAP` names as `ts:LOGIN` or `ts-node:NAME`. See `login.rs`.
//!
//! On Windows (10 1809 or later, for ConPTY; AF_UNIX alone needs 1803)
//! each block runs `%COMSPEC%` (or `cmd.exe`) in `%USERPROFILE%` (or `C:\`)
//! on a console we host ourselves (rusty_conhost). Put the socket under
//! `%LOCALAPPDATA%`, for example
//! `rusty-mux-server %LOCALAPPDATA%\rusty-mux.sock`; the server limits the
//! file to the current user. `RUSTY_CONSOLE_HOST=conpty` uses Windows'
//! ConPTY instead; `own` or unset keeps our host, and any other value
//! stops the server before it starts.
//! Ctrl+C or Ctrl+Break stops the server cleanly: it ends every block's
//! program and waits up to 6 s for the consoles it hosts to shut down,
//! which includes trying to end the other programs still attached.
//! Closing its console window, or killing it, does not wait.
//!
//! Sessions survive a restart (C45): every few seconds, and on a clean
//! stop, the server saves its sessions, windows, layouts and screens to
//! `--state DIR`, by default `$XDG_STATE_HOME/rusty_mux/<socket name>`
//! (or `~/.local/state/...`; `%LOCALAPPDATA%\rusty_mux\<socket name>` on
//! Windows), owner-only. The next server on that directory restores them,
//! each block with a fresh shell under its saved screen; the programs that
//! were running are not restarted. `--no-state` saves and restores nothing.

use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use rusty_mux_proto::endpoint;
use rusty_mux_server::{
    Config, ConsoleHost, Controls, Udp, UdpPorts, serve_until, serve_until_idle,
};
use rusty_tokio::io::UnixListener;
use rusty_tokio::{Builder, LocalOptions};

const USAGE: &str =
    "usage: rusty-mux-server [--udp ADDR[:PORT|:LO-HI]] [--udp-idle SECS] [--udp-lifetime SECS]
                        [--config FILE] [--state DIR | --no-state] [--idle-exit SECS] [--park-after SECS] [--git-base DIR]... [--plugin NAME=PATH]...
                        [--max-blocks N] [--max-blocks-per-principal N] [--max-sessions N]
                        [--max-sessions-per-principal N] [--input-rate BYTES] [--api-history CALLS] [--scrollback LINES]
                        [--no-audit] [<socket>]
       rusty-mux-server --login MAP [--runtime DIR] [--udp-ports ADDR:LO-HI]
                        [--tailnet ADDR:PORT] [--pam[=SERVICE]] <socket>
       rusty-mux-server --hub --listen ADDR:PORT [more hub flags; `--hub --help` lists them]
       rusty-mux-server --shared ALLOW [--tailnet ADDR:PORT [--pairing FILE]] [--config FILE]
                        [--tls ADDR:PORT --tls-cert PEM --tls-key PEM --tokens FILE [--wss ADDR:PORT]]
                        [--state DIR | --no-state] <socket>";
/// The PAM service `--pam` names unless told otherwise (`/etc/pam.d/rusty-mux`).
const PAM_SERVICE: &str = "rusty-mux";
/// Where login mode puts each account's server unless `--runtime` says.
const RUNTIME: &str = "/run/rusty-mux";
/// How long a silent association lasts unless `--udp-idle` says.
const UDP_IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// The command line, checked.
#[derive(Debug, PartialEq, Eq)]
struct Args {
    /// The socket named, if any (login mode requires one).
    socket: Option<PathBuf>,
    udp: Option<UdpPorts>,
    idle: Duration,
    /// `--udp-lifetime`, if given.
    life: Option<Duration>,
    /// `--config`, if given.
    config: Option<PathBuf>,
    state: StateDir,
    mode: Mode,
    /// `--idle-exit`, if given.
    idle_exit: Option<Duration>,
    /// Each `--git-base`, as given.
    git_bases: Vec<PathBuf>,
    /// Each `--plugin NAME=PATH` (C66).
    plugins: Vec<rusty_mux_server::PluginDef>,
    /// The C23 limits and audit switch, as the flags set them.
    controls: Controls,
    /// `--park-after`: how long a block idles before it is parked; `None` is off.
    park_after: Option<Duration>,
}

/// Where sessions are saved across restarts.
#[derive(Debug, PartialEq, Eq)]
enum StateDir {
    /// Under the user's state directory, named after the socket.
    Default,
    /// `--state DIR`.
    At(PathBuf),
    /// `--no-state`.
    Off,
}

/// Which server this is.
#[derive(Debug, PartialEq, Eq)]
enum Mode {
    /// A user's own server: today's default.
    Personal,
    /// An account's server behind the front door, whose uid this is.
    Forwarded(u32),
    /// The front door: the map file, the runtime directory and, for tailnet
    /// peers (C27), `--tailnet`'s address.
    Login {
        map: PathBuf,
        runtime: PathBuf,
        tailnet: Option<SocketAddr>,
        /// `--udp-ports`: what an account's server may bind for UDP.
        udp_ports: Option<UdpPorts>,
        /// `--pam`: the PAM service whose policy must let an account in. It
        /// checks the account, not the person.
        pam: Option<String>,
    },
    /// One server that also serves the users this allowlist names (C26),
    /// and the tailnet peers it names, on `--tailnet`'s address (C27).
    /// `--pairing` names the file of device pairings (C57).
    Shared(
        PathBuf,
        Option<SocketAddr>,
        Option<TlsArgs>,
        Option<PathBuf>,
    ),
}

/// `--tls`: the address and the files of the TLS listener (#506).
#[derive(Debug, Clone, PartialEq, Eq)]
struct TlsArgs {
    addr: SocketAddr,
    cert: PathBuf,
    key: PathBuf,
    tokens: PathBuf,
    /// `--wss`: a second port for WebSocket peers (C56).
    wss: Option<SocketAddr>,
}

/// Whether the first argument asks for help; later ones may be flag values.
fn wants_help(first: Option<&OsString>) -> bool {
    first.is_some_and(|a| a == "--help" || a == "-h")
}

fn main() -> ExitCode {
    let first = std::env::args_os().nth(1);
    if wants_help(first.as_ref()) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if first.is_some_and(|a| a == "--hub") {
        return hub();
    }
    let args = match parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("rusty-mux-server: {err}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let console_host = match ConsoleHost::from_env() {
        Ok(host) => host,
        Err(err) => {
            eprintln!("rusty-mux-server: {err}");
            return ExitCode::from(2);
        }
    };
    match run(args, console_host) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rusty-mux-server: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `rusty-mux-server --hub ...`: runs the mesh hub (coordination, relay and
/// STUN) instead of a mux server, with the flags `ts_hub::launch` takes.
#[cfg(all(target_os = "linux", feature = "hub"))]
fn hub() -> ExitCode {
    let flags: Result<Vec<String>, _> = std::env::args_os()
        .skip(2)
        .map(|a| a.into_string())
        .collect();
    let flags = match flags {
        Ok(flags) => flags,
        Err(arg) => {
            eprintln!("rusty-mux-server: --hub: {arg:?} is not UTF-8");
            return ExitCode::from(2);
        }
    };
    let runtime = match Builder::new_current_thread().build_local(&LocalOptions::default()) {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("rusty-mux-server: {err}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(ts_hub::launch::main(
        "rusty-mux-server --hub",
        flags.into_iter(),
    ))
}

#[cfg(not(all(target_os = "linux", feature = "hub")))]
fn hub() -> ExitCode {
    eprintln!("rusty-mux-server: --hub needs Linux and a build with `--features hub`");
    ExitCode::from(2)
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Args, String> {
    let (mut socket, mut udp, mut idle, mut config) = (None, None, UDP_IDLE, None);
    let (mut login, mut runtime, mut forwarded_by) = (None, None, None);
    let mut udp_ports = None;
    let mut pam = None;
    let mut life = None;
    let mut shared = None;
    let mut tailnet = None;
    let mut pairing = None;
    let (mut tls, mut tls_cert, mut tls_key, mut tokens, mut wss) = (None, None, None, None, None);
    let mut state = StateDir::Default;
    let mut idle_exit = None;
    let mut git_bases = Vec::new();
    let mut plugins = Vec::new();
    let mut park_after = None;
    let mut controls = Controls::default();
    let mut limited = false;
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .and_then(|v| v.into_string().ok())
                .ok_or(format!("{flag} needs a value"))
        };
        match arg.to_str() {
            Some("--udp") => udp = Some(ports("--udp", &value("--udp")?)?),
            Some("--udp-ports") => {
                let text = value("--udp-ports")?;
                udp_ports =
                    Some(UdpPorts::range(&text).map_err(|why| format!("--udp-ports {why}"))?);
            }
            Some("--pam") => pam = Some(PAM_SERVICE.to_owned()),
            Some(a) if a.starts_with("--pam=") => pam = Some(pam_service(&a["--pam=".len()..])?),
            Some("--udp-lifetime") => {
                life = Some(seconds("--udp-lifetime", &value("--udp-lifetime")?)?)
            }
            Some("--config") => config = Some(PathBuf::from(value("--config")?)),
            Some("--state") | Some("--no-state") if state != StateDir::Default => {
                return Err("one of --state and --no-state, once".into());
            }
            Some("--state") => state = StateDir::At(PathBuf::from(value("--state")?)),
            Some("--no-state") => state = StateDir::Off,
            Some("--login") => login = Some(PathBuf::from(value("--login")?)),
            Some("--shared") => shared = Some(PathBuf::from(value("--shared")?)),
            Some("--tailnet") => tailnet = Some(tailnet_addr(&value("--tailnet")?)?),
            Some("--pairing") => pairing = Some(PathBuf::from(value("--pairing")?)),
            Some("--tls") => {
                let text = value("--tls")?;
                let addr = text
                    .parse::<SocketAddr>()
                    .map_err(|_| format!("--tls {text}: not ADDR:PORT"))?;
                tls = Some(addr);
            }
            Some("--wss") => {
                let text = value("--wss")?;
                wss = Some(
                    text.parse::<SocketAddr>()
                        .map_err(|_| format!("--wss {text}: not ADDR:PORT"))?,
                );
            }
            Some("--tls-cert") => tls_cert = Some(PathBuf::from(value("--tls-cert")?)),
            Some("--tls-key") => tls_key = Some(PathBuf::from(value("--tls-key")?)),
            Some("--tokens") => tokens = Some(PathBuf::from(value("--tokens")?)),
            Some("--runtime") => runtime = Some(PathBuf::from(value("--runtime")?)),
            Some("--forwarded-by") => {
                let uid = value("--forwarded-by")?;
                let parsed = uid
                    .parse()
                    .map_err(|_| format!("--forwarded-by {uid}: not a uid"))?;
                forwarded_by = Some(parsed);
            }
            Some("--udp-idle") => idle = seconds("--udp-idle", &value("--udp-idle")?)?,
            Some("--park-after") => park_after = park_flag(&value("--park-after")?)?,
            Some("--git-base") => git_bases.push(PathBuf::from(value("--git-base")?)),
            Some("--plugin") => {
                plugins.push(rusty_mux_server::PluginDef::parse(&value("--plugin")?)?)
            }
            Some(
                flag @ ("--max-blocks"
                | "--max-blocks-per-principal"
                | "--max-sessions"
                | "--max-sessions-per-principal"
                | "--input-rate"
                | "--api-history"
                | "--scrollback"),
            ) => {
                let n = count(flag, &value(flag)?)?;
                limited = true;
                match flag {
                    "--max-blocks" => controls.blocks = n as usize,
                    "--max-blocks-per-principal" => controls.blocks_per_principal = n as usize,
                    "--max-sessions" => controls.sessions = n as usize,
                    "--max-sessions-per-principal" => controls.sessions_per_principal = n as usize,
                    "--input-rate" => controls.input_rate = n,
                    "--api-history" => controls.api_history = n as usize,
                    _ => controls.scrollback = n as usize,
                }
            }
            Some("--no-audit") => {
                controls.audit = false;
                limited = true;
            }
            Some("--idle-exit") => {
                idle_exit = Some(seconds("--idle-exit", &value("--idle-exit")?)?)
            }
            _ if socket.is_some() => return Err("one socket only".into()),
            _ => socket = Some(PathBuf::from(arg)),
        }
    }
    if life.is_some() && udp.is_none() {
        return Err("--udp-lifetime needs --udp".into());
    }
    if let Some(allow) = shared {
        if login.is_some() || runtime.is_some() || forwarded_by.is_some() {
            return Err("--shared is a mode of its own".into());
        }
        if udp.is_some() || udp_ports.is_some() || idle_exit.is_some() {
            return Err("shared mode takes no --udp or --idle-exit yet".into());
        }
        if pam.is_some() {
            return Err("--pam needs --login: shared mode has no accounts to check".into());
        }
        if socket.is_none() {
            return Err("shared mode needs a socket: other users must find it".into());
        }
        if !cfg!(target_os = "linux") {
            return Err("shared mode runs on Linux only".into());
        }
        let tls = tls_args(tls, tls_cert, tls_key, tokens, wss)?;
        if pairing.is_some() && tailnet.is_none() {
            return Err("--pairing needs --tailnet: only tailnet peers pair".into());
        }
        return Ok(Args {
            socket,
            udp,
            idle,
            life,
            config,
            state,
            mode: Mode::Shared(allow, tailnet, tls, pairing),
            idle_exit,
            git_bases,
            plugins,
            park_after,
            controls,
        });
    }
    if pairing.is_some() {
        return Err("--pairing needs --shared: the allowlist decides who is served".into());
    }
    if tailnet.is_some() && login.is_none() {
        return Err("--tailnet needs --shared or --login: a list decides who is served".into());
    }
    if tls.is_some() || wss.is_some() || tls_cert.is_some() || tls_key.is_some() || tokens.is_some()
    {
        return Err("--tls needs --shared: the allowlist decides who is served".into());
    }
    if udp_ports.is_some() && login.is_none() {
        return Err("--udp-ports needs --login".into());
    }
    if pam.is_some() && login.is_none() {
        return Err("--pam needs --login: it checks the account the map names".into());
    }
    let mode = match (login, runtime, forwarded_by) {
        (None, None, None) => Mode::Personal,
        (None, None, Some(uid)) => Mode::Forwarded(uid),
        (None, Some(_), _) => return Err("--runtime needs --login".into()),
        (Some(_), _, Some(_)) => return Err("--login and --forwarded-by are two modes".into()),
        (Some(map), runtime, None) => {
            if !git_bases.is_empty() {
                return Err("the front door takes no --git-base".into());
            }
            if !plugins.is_empty() {
                return Err("the front door takes no --plugin".into());
            }
            if limited {
                return Err("the front door takes no limit flags or --no-audit".into());
            }
            if udp.is_some() || config.is_some() || state != StateDir::Default {
                return Err(
                    "the front door takes no --udp (use --udp-ports), --config or --state".into(),
                );
            }
            let runtime = runtime.unwrap_or_else(|| PathBuf::from(RUNTIME));
            Mode::Login {
                map,
                runtime,
                tailnet,
                udp_ports,
                pam,
            }
        }
    };
    if mode != Mode::Personal && idle_exit.is_some() {
        return Err("login mode takes no --idle-exit".into());
    }
    if mode != Mode::Personal && socket.is_none() {
        return Err("login mode needs a socket".into());
    }
    if mode != Mode::Personal && !cfg!(target_os = "linux") {
        return Err("login mode runs on Linux only".into());
    }
    Ok(Args {
        socket,
        udp,
        idle,
        life,
        config,
        state,
        mode,
        idle_exit,
        git_bases,
        plugins,
        park_after,
        controls,
    })
}

/// A PAM service name: a plain file name in `/etc/pam.d`.
fn pam_service(name: &str) -> Result<String, String> {
    let plain = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if name.is_empty() || name.starts_with('.') || !plain {
        return Err(format!(
            "--pam={name}: not a service name (letters, digits, - _ .)"
        ));
    }
    Ok(name.to_owned())
}

/// `--park-after SECS`: `0` turns parking off.
fn park_flag(secs: &str) -> Result<Option<Duration>, String> {
    let secs: u64 = secs
        .parse()
        .map_err(|_| format!("--park-after {secs}: not a whole number of seconds"))?;
    Ok((secs > 0).then(|| Duration::from_secs(secs)))
}

/// A whole, positive number of seconds for `flag`.
/// A whole number for a limit flag; 0 is no limit.
fn count(flag: &str, text: &str) -> Result<u64, String> {
    text.parse()
        .map_err(|_| format!("{flag} {text}: not a whole number (0 is no limit)"))
}

fn seconds(flag: &str, secs: &str) -> Result<Duration, String> {
    secs.parse()
        .ok()
        .filter(|s| *s > 0)
        .map(Duration::from_secs)
        .ok_or(format!("{flag} {secs}: not a whole number of seconds"))
}

/// The TLS listener's flags: all four or none.
fn tls_args(
    addr: Option<SocketAddr>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    tokens: Option<PathBuf>,
    wss: Option<SocketAddr>,
) -> Result<Option<TlsArgs>, String> {
    match (addr, cert, key, tokens) {
        (None, None, None, None) if wss.is_none() => Ok(None),
        (Some(addr), Some(cert), Some(key), Some(tokens)) => Ok(Some(TlsArgs {
            addr,
            cert,
            key,
            tokens,
            wss,
        })),
        _ => Err(
            "--tls needs --tls-cert, --tls-key and --tokens, and they and --wss need --tls".into(),
        ),
    }
}

/// `--tailnet`'s `ADDR:PORT`: the address must be a tailnet one, the only
/// kind whose peers `tailscaled` can name.
#[cfg(target_os = "linux")]
fn tailnet_addr(text: &str) -> Result<SocketAddr, String> {
    let addr: SocketAddr = text
        .parse()
        .map_err(|_| format!("--tailnet {text}: not ADDR:PORT"))?;
    match rusty_mux_server::tailnet::is_tailnet_addr(addr.ip()) {
        true => Ok(addr),
        false => Err(format!(
            "--tailnet {text}: not a tailnet address (100.64.0.0/10 or fd7a:115c:a1e0::/48)"
        )),
    }
}

#[cfg(not(target_os = "linux"))]
fn tailnet_addr(_text: &str) -> Result<SocketAddr, String> {
    Err("--tailnet runs on Linux only".into())
}

/// The UDP socket for `--udp`, if asked. An account's server (`forwarded`)
/// that finds its whole range taken starts without UDP, so its clients stay
/// on SSH; anything else that cannot bind is an error.
async fn bind_udp(
    ports: Option<UdpPorts>,
    idle: Duration,
    life: Option<Duration>,
    forwarded: bool,
) -> std::io::Result<Option<Udp>> {
    let Some(ports) = ports else {
        return Ok(None);
    };
    match ports.bind().await {
        Ok(socket) => Ok(Some(Udp { socket, idle, life })),
        // UDP is optional on an account's server: whatever stops it binding
        // (a busy range, an address not on this host yet) must not stop the
        // server, or the account could not log in at all.
        Err(e) if forwarded => {
            eprintln!("rusty-mux-server: {e}; serving without UDP");
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// `flag`'s `ADDR`, `ADDR:PORT` or `ADDR:LO-HI`.
fn ports(flag: &str, value: &str) -> Result<UdpPorts, String> {
    value.parse().map_err(|why| format!("{flag} {why}"))
}

fn run(args: Args, console_host: ConsoleHost) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    if let Mode::Login {
        map,
        runtime,
        tailnet,
        udp_ports,
        pam,
    } = args.mode
    {
        let socket = args
            .socket
            .ok_or_else(|| std::io::Error::other("no socket"))?;
        return run_login(socket, map, runtime, tailnet, udp_ports, pam);
    }
    let env = |name: &str| std::env::var_os(name);
    let (socket, _) = endpoint::resolve(args.socket, env).map_err(std::io::Error::other)?;
    endpoint::check_socket_path(&socket).map_err(std::io::Error::other)?;
    // A client starting a server names the default socket, so compare.
    if Some(&socket) == endpoint::default_socket(env).as_ref() {
        default_dir(&socket)?;
    }
    let config_file = args
        .config
        .or_else(|| rusty_mux_script::default_path(|name| std::env::var_os(name)));
    let mut config = default_config(console_host, config_file);
    config.git_bases = rusty_mux_server::GitBases::open(&args.git_bases)?;
    config.plugins = rusty_mux_server::Plugins::new(args.plugins)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    config.park_after = args.park_after;
    config.controls = args.controls;
    config.state_dir = match args.state {
        StateDir::Off => None,
        StateDir::At(dir) => Some(dir),
        StateDir::Default => default_state_dir(&socket, |name| std::env::var_os(name)),
    };
    #[cfg(target_os = "linux")]
    if let Mode::Shared(allow, tailnet, tls, pairing) = &args.mode {
        let shared = Shared {
            allow: allow.clone(),
            tailnet: *tailnet,
            tls: tls.clone(),
            pairing: pairing.clone(),
        };
        return run_shared(&socket, shared, config);
    }
    // Before the runtime starts a thread: binding sets the umask, and the
    // activation variables are read and removed. No authentication in
    // Phase 1: only this user may connect (0600).
    #[cfg(target_os = "linux")]
    let (listener, owned) = linux_listener(&socket)?;
    let runtime = Builder::new_current_thread().build_local(&LocalOptions::default())?;
    let served = runtime.block_on(async {
        #[cfg(target_os = "linux")]
        let listener = UnixListener::from_std(listener)?;
        // Windows' bind replaces only a socket nothing answers on.
        #[cfg(not(target_os = "linux"))]
        let listener = UnixListener::bind(&socket)?;
        // The Windows form of 0600: one entry, full control for this user.
        #[cfg(windows)]
        platform_windows::fs::restrict_to_owner(&socket).map_err(|e| {
            std::io::Error::other(format!("restricting {}: {e:?}", socket.display()))
        })?;
        let udp = bind_udp(
            args.udp,
            args.idle,
            args.life,
            matches!(args.mode, Mode::Forwarded(_)),
        )
        .await?;
        match args.mode {
            #[cfg(target_os = "linux")]
            Mode::Forwarded(uid) => {
                rusty_mux_server::serve_forwarded(listener, config, uid, udp, stop_requested()?)
                    .await
            }
            _ => match args.idle_exit {
                Some(idle) => {
                    serve_until_idle(listener, config, udp, idle, stop_requested()?).await
                }
                None => serve_until(listener, config, udp, stop_requested()?).await,
            },
        }
    });
    // A clean stop takes the name away, if it is still this server's.
    #[cfg(target_os = "linux")]
    let released = owned.map_or(Ok(()), rusty_mux_server::endpoint::Owned::release);
    #[cfg(not(target_os = "linux"))]
    let released = Ok(());
    served.and(released)
}

/// The listener systemd passed, else `socket` bound under O6's rules with
/// the name this server owns. The activation variables are removed either
/// way, so no block's program inherits them.
#[cfg(target_os = "linux")]
fn linux_listener(
    socket: &std::path::Path,
) -> std::io::Result<(
    std::os::unix::net::UnixListener,
    Option<rusty_mux_server::endpoint::Owned>,
)> {
    use rusty_mux_server::endpoint;
    // SAFETY: called once, at start, before the runtime or any block
    // opens a descriptor, so fd 3 is still systemd's when it names us.
    let inherited = unsafe { endpoint::inherited(|name| std::env::var(name).ok()) };
    for name in ["LISTEN_PID", "LISTEN_FDS", "LISTEN_FDNAMES"] {
        // SAFETY: called before the runtime starts, so no other thread
        // reads the environment.
        unsafe { std::env::remove_var(name) };
    }
    if let Some(listener) = inherited? {
        return Ok((listener, None));
    }
    let (listener, owned) = endpoint::bind(socket, 0o177)?;
    Ok((listener, Some(owned)))
}

/// Makes the default socket's directory: private to this user on Linux
/// (checked like login mode's runtime directory), and under the user's own
/// `%LOCALAPPDATA%` on Windows.
fn default_dir(socket: &std::path::Path) -> std::io::Result<()> {
    let Some(dir) = socket.parent() else {
        return Ok(());
    };
    #[cfg(target_os = "linux")]
    return rusty_mux_server::endpoint::private_dir(dir);
    #[cfg(not(target_os = "linux"))]
    return std::fs::create_dir_all(dir);
}

/// `<state home>/rusty_mux/<socket file name>`, where the state home is
/// `$XDG_STATE_HOME` or `~/.local/state` (`%LOCALAPPDATA%` on Windows);
/// `None`, saving nothing, when neither is known.
fn default_state_dir(
    socket: &std::path::Path,
    env: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = if cfg!(windows) {
        set("LOCALAPPDATA")?
    } else {
        set("XDG_STATE_HOME").or_else(|| Some(set("HOME")?.join(".local").join("state")))?
    };
    let name = socket.file_name()?;
    Some(home.join("rusty_mux").join(name))
}

/// The front door: any local user may connect, so the socket is open to
/// all; the map decides who gets in. SIGHUP reads the map again.
#[cfg(target_os = "linux")]
fn run_login(
    socket: PathBuf,
    map: PathBuf,
    runtime: PathBuf,
    tailnet: Option<SocketAddr>,
    udp: Option<UdpPorts>,
    pam: Option<String>,
) -> std::io::Result<()> {
    use rusty_tokio::signal::unix::{SignalKind, signal};

    // Fail closed, before the socket exists: no library, no service file or
    // no working `pam_start` means no front door.
    let pam = pam
        .map(|service| {
            rusty_mux_server::PamGate::open(&service)
                .map_err(|why| std::io::Error::other(format!("--pam {service}: {why}")))
        })
        .transpose()?;
    // Before the runtime starts a thread: binding sets the umask.
    let listener = rusty_mux_server::bind_front_door(&socket)?;
    let server = std::env::current_exe()?;
    let login = rusty_mux_server::Login {
        map,
        runtime,
        server,
        limits: rusty_mux_server::Limits::default(),
        udp,
        pam,
    };
    let runtime = Builder::new_current_thread().build_local(&LocalOptions::default())?;
    runtime.block_on(async {
        let mut hangups = signal(SignalKind::hangup())?;
        let listener = UnixListener::from_std(listener)?;
        let (reload, reloads) = rusty_tokio::sync::mpsc::unbounded_channel();
        rusty_tokio::task::spawn_local(async move {
            while hangups.recv().await.is_some() {
                // The answer is logged by the front door; nobody waits here.
                let (answer, _) = rusty_tokio::sync::oneshot::channel();
                if reload.send(answer).is_err() {
                    break;
                }
            }
        });
        let tailnet = bind_tailnet(tailnet).await?;
        rusty_mux_server::serve_login_with(listener, login, tailnet, reloads).await
    })
}

/// The listener for `--tailnet`'s address, if there is one, asking the
/// local `tailscaled` who each peer is.
#[cfg(target_os = "linux")]
async fn bind_tailnet(
    addr: Option<SocketAddr>,
) -> std::io::Result<Option<rusty_mux_server::Tailnet>> {
    let Some(addr) = addr else {
        return Ok(None);
    };
    let listener = rusty_tokio::io::TcpListener::bind(addr).await?;
    let whois = rusty_mux_server::tailnet::Whois::new(rusty_mux_server::tailnet::DEFAULT_SOCKET);
    rusty_mux_server::Tailnet::new(listener, whois).map(Some)
}

/// What `--shared` serves: the allowlist, the optional tailnet and TLS
/// listeners, and the pairing file.
#[cfg(target_os = "linux")]
struct Shared {
    allow: PathBuf,
    tailnet: Option<SocketAddr>,
    tls: Option<TlsArgs>,
    pairing: Option<PathBuf>,
}

/// A shared server (C26): its socket is open to every local user and the
/// allowlist decides who is served. SIGHUP reads the list again.
#[cfg(target_os = "linux")]
fn run_shared(socket: &std::path::Path, shared: Shared, config: Config) -> std::io::Result<()> {
    let Shared {
        allow,
        tailnet,
        tls,
        pairing,
    } = shared;
    use rusty_tokio::signal::unix::{SignalKind, signal};

    // Before the runtime starts a thread: binding sets the umask.
    let (listener, owned) = rusty_mux_server::endpoint::bind(socket, 0o000)?;
    let runtime = Builder::new_current_thread().build_local(&LocalOptions::default())?;
    let served = runtime.block_on(async {
        let mut hangups = signal(SignalKind::hangup())?;
        let listener = UnixListener::from_std(listener)?;
        let (reload, reloads) = rusty_tokio::sync::mpsc::unbounded_channel();
        rusty_tokio::task::spawn_local(async move {
            while hangups.recv().await.is_some() {
                // The server logs the answer; nobody waits here.
                let (answer, _) = rusty_tokio::sync::oneshot::channel();
                if reload.send(answer).is_err() {
                    break;
                }
            }
        });
        let tailnet = bind_tailnet(tailnet).await?;
        let tailnet = match pairing {
            Some(file) => tailnet.map(|t| t.pairing(file)),
            None => tailnet,
        };
        let tls = match tls {
            None => None,
            Some(args) => {
                let listener = rusty_tokio::io::TcpListener::bind(args.addr).await?;
                let tls = rusty_mux_server::Tls::new(listener, &args.cert, &args.key, args.tokens)?;
                Some(match args.wss {
                    Some(addr) => tls.websocket(rusty_tokio::io::TcpListener::bind(addr).await?),
                    None => tls,
                })
            }
        };
        let sharing = rusty_mux_server::Sharing {
            allow,
            tailnet,
            tls,
        };
        rusty_mux_server::serve_shared(listener, config, sharing, reloads, stop_requested()?).await
    });
    served.and(owned.release())
}

/// Resolves on Ctrl+C or Ctrl+Break, the server's clean stops on Windows.
/// The Ctrl+Break listener is installed now, so a failure stops the server
/// from starting; Ctrl+C's shares its handler.
#[cfg(windows)]
fn stop_requested() -> std::io::Result<impl Future<Output = ()>> {
    let mut ctrl_break = rusty_tokio::signal::windows::ctrl_break()?;
    Ok(async move {
        let ctrl_c = async {
            if let Err(err) = rusty_tokio::signal::ctrl_c().await {
                eprintln!("rusty-mux-server: listening for Ctrl+C: {err}");
                std::future::pending::<()>().await;
            }
        };
        rusty_tokio::select! {
            () = ctrl_c => {}
            _ = ctrl_break.recv() => {}
        }
    })
}

/// Resolves on SIGTERM or SIGINT, the server's clean stops on Unix (C36b):
/// state is saved, owned blocks are hung up and the name is released, as
/// on Windows. Both handlers are installed now, so a failure stops the
/// server from starting.
#[cfg(not(windows))]
fn stop_requested() -> std::io::Result<impl Future<Output = ()>> {
    use rusty_tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        rusty_tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

#[cfg(not(windows))]
fn default_config(console_host: ConsoleHost, config_file: Option<PathBuf>) -> Config {
    Config {
        program: std::env::var_os("SHELL").unwrap_or_else(|| OsString::from("/bin/sh")),
        args: Vec::new(),
        cwd: std::env::var_os("HOME").unwrap_or_else(|| OsString::from("/")),
        console_host,
        grapheme_clustering: false,
        config_file,
        state_dir: None,
        protected: Default::default(),
        git_bases: Default::default(),
        park_after: None,
        controls: Default::default(),
        plugins: Default::default(),
    }
}

#[cfg(windows)]
fn default_config(console_host: ConsoleHost, config_file: Option<PathBuf>) -> Config {
    Config {
        program: std::env::var_os("COMSPEC").unwrap_or_else(|| OsString::from("cmd.exe")),
        args: Vec::new(),
        cwd: std::env::var_os("USERPROFILE").unwrap_or_else(|| OsString::from("C:\\")),
        console_host,
        grapheme_clustering: false,
        config_file,
        state_dir: None,
        protected: Default::default(),
        git_bases: Default::default(),
        park_after: None,
        controls: Default::default(),
        plugins: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(args: &[&str]) -> Result<Args, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn only_a_leading_help_flag_asks_for_help() {
        let os = |s: &str| OsString::from(s);
        assert!(wants_help(Some(&os("--help"))));
        assert!(wants_help(Some(&os("-h"))));
        assert!(!wants_help(Some(&os("s.sock"))));
        assert!(!wants_help(None));
    }

    #[test]
    fn plugins_are_repeatable_absolute_and_not_for_the_front_door() {
        // Absolute on any platform: `/opt/a` is not one on Windows.
        let dir = std::env::temp_dir();
        let (a, b) = (
            format!("a={}", dir.join("a").display()),
            format!("b={}", dir.join("b").display()),
        );
        let two = parse_str(&["--plugin", &a, "--plugin", &b, "s.sock"]).unwrap();
        assert_eq!(two.plugins.len(), 2);
        assert!(parse_str(&["--plugin", "a=rel", "s.sock"]).is_err());
        assert!(parse_str(&["--plugin", "a", "s.sock"]).is_err());
        assert!(parse_str(&["--login", "m", "--plugin", &a, "s.sock"]).is_err());
    }

    #[test]
    fn git_bases_are_repeatable_and_not_for_the_front_door() {
        let two = parse_str(&["--git-base", "/srv/a", "--git-base", "/srv/b", "s.sock"]).unwrap();
        assert_eq!(
            two.git_bases,
            [PathBuf::from("/srv/a"), PathBuf::from("/srv/b")]
        );
        assert!(parse_str(&["--git-base"]).is_err());
        assert!(parse_str(&["--login", "m", "--git-base", "/srv/a", "s.sock"]).is_err());
    }

    #[test]
    fn limits_take_numbers_and_not_for_the_front_door() {
        let none = parse_str(&["s.sock"]).unwrap();
        assert_eq!(none.controls, Controls::default());
        let set = parse_str(&[
            "--max-blocks",
            "5",
            "--input-rate",
            "0",
            "--no-audit",
            "s.sock",
        ])
        .unwrap();
        assert_eq!(set.controls.blocks, 5);
        assert_eq!(set.controls.input_rate, 0);
        assert!(!set.controls.audit);
        assert!(parse_str(&["--max-blocks", "many", "s.sock"]).is_err());
        assert!(parse_str(&["--max-sessions"]).is_err());
        assert!(parse_str(&["--login", "m", "--max-blocks", "5", "s.sock"]).is_err());
    }

    #[test]
    fn udp_is_off_unless_asked_and_the_port_defaults() {
        let plain = parse_str(&["s.sock"]).unwrap();
        assert_eq!(plain.udp, None);
        assert_eq!(plain.idle, UDP_IDLE);
        let addr = parse_str(&["--udp", "0.0.0.0", "s.sock"]).unwrap();
        assert_eq!(
            addr.udp,
            Some(UdpPorts::single("0.0.0.0:60001".parse().unwrap()))
        );
        let v6 = parse_str(&["s.sock", "--udp", "[::1]:7000", "--udp-idle", "90"]).unwrap();
        assert_eq!(
            v6.udp,
            Some(UdpPorts::single("[::1]:7000".parse().unwrap()))
        );
        assert_eq!(v6.idle, Duration::from_secs(90));
        assert_eq!(v6.socket, Some(PathBuf::from("s.sock")));
        assert_eq!(v6.config, None);
        let file = parse_str(&["--config", "c.json", "s.sock"]).unwrap();
        assert_eq!(file.config, Some(PathBuf::from("c.json")));
        assert_eq!(file.mode, Mode::Personal);
        assert_eq!(file.state, StateDir::Default);
        let at = parse_str(&["--state", "/s", "x"]).unwrap();
        assert_eq!(at.state, StateDir::At("/s".into()));
        assert_eq!(
            parse_str(&["--no-state", "x"]).unwrap().state,
            StateDir::Off
        );
    }

    #[test]
    fn the_socket_is_optional_except_in_login_mode() {
        let plain = parse_str(&[]).unwrap();
        assert_eq!(plain.socket, None);
        assert_eq!(plain.mode, Mode::Personal);
        assert_eq!(plain.idle_exit, None);
        let idle = parse_str(&["--idle-exit", "60"]).unwrap();
        assert_eq!(idle.idle_exit, Some(Duration::from_secs(60)));
        assert!(parse_str(&["--login", "m"]).is_err());
        assert!(parse_str(&["--forwarded-by", "0"]).is_err());
    }

    #[test]
    fn the_state_dir_is_named_after_the_socket() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let dir = |pairs| default_state_dir("/run/u/mux.sock".as_ref(), env(pairs));
        if cfg!(windows) {
            assert_eq!(
                dir(&[("LOCALAPPDATA", "C:\\L")]),
                Some(PathBuf::from("C:\\L\\rusty_mux\\mux.sock"))
            );
            assert_eq!(dir(&[]), None);
            return;
        }
        assert_eq!(
            dir(&[("XDG_STATE_HOME", "/x"), ("HOME", "/h")]),
            Some("/x/rusty_mux/mux.sock".into())
        );
        assert_eq!(
            dir(&[("XDG_STATE_HOME", ""), ("HOME", "/h")]),
            Some("/h/.local/state/rusty_mux/mux.sock".into())
        );
        assert_eq!(dir(&[]), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn login_mode_and_forwarding_are_asked_for() {
        let front = parse_str(&["--login", "/etc/m", "s.sock"]).unwrap();
        let expected = Mode::Login {
            map: "/etc/m".into(),
            runtime: RUNTIME.into(),
            tailnet: None,
            udp_ports: None,
            pam: None,
        };
        assert_eq!(front.mode, expected);
        let elsewhere = parse_str(&["--login", "m", "--runtime", "/tmp/r", "s"]).unwrap();
        let expected = Mode::Login {
            map: "m".into(),
            runtime: "/tmp/r".into(),
            tailnet: None,
            udp_ports: None,
            pam: None,
        };
        assert_eq!(elsewhere.mode, expected);
        let tailnet = parse_str(&["--login", "m", "--tailnet", "100.64.0.7:7000", "s"]).unwrap();
        let expected = Mode::Login {
            map: "m".into(),
            runtime: RUNTIME.into(),
            tailnet: Some("100.64.0.7:7000".parse().unwrap()),
            udp_ports: None,
            pam: None,
        };
        assert_eq!(tailnet.mode, expected);
        assert!(parse_str(&["--login", "m", "--tailnet", "127.0.0.1:7000", "s"]).is_err());
        let behind = parse_str(&["--forwarded-by", "0", "s"]).unwrap();
        assert_eq!(behind.mode, Mode::Forwarded(0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn shared_mode_takes_an_allowlist_and_a_socket() {
        let shared = parse_str(&["--shared", "allow", "--no-state", "s.sock"]).unwrap();
        assert_eq!(
            shared.mode,
            Mode::Shared(PathBuf::from("allow"), None, None, None)
        );
        assert_eq!(shared.socket, Some(PathBuf::from("s.sock")));
        assert_eq!(shared.state, StateDir::Off);
        for bad in [
            &["--shared", "allow"][..],
            &["--shared"],
            &["--shared", "a", "--udp", "0.0.0.0", "s"],
            &["--shared", "a", "--idle-exit", "5", "s"],
            &["--shared", "a", "--login", "m", "s"],
            &["--shared", "a", "--forwarded-by", "0", "s"],
            &["--shared", "a", "--runtime", "r", "s"],
        ] {
            assert!(parse_str(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_tls_listener_takes_all_four_flags_and_shared_mode() {
        let all = [
            "--shared",
            "a",
            "--tls",
            "0.0.0.0:7001",
            "--tls-cert",
            "c",
            "--tls-key",
            "k",
            "--tokens",
            "t",
            "s",
        ];
        let ok = parse_str(&all).unwrap();
        let Mode::Shared(_, None, Some(tls), None) = ok.mode else {
            panic!("no tls");
        };
        assert_eq!(tls.addr, "0.0.0.0:7001".parse().unwrap());
        assert_eq!(tls.tokens, PathBuf::from("t"));
        // Each flag is needed, and none without --shared.
        for skip in [2, 4, 6, 8] {
            let mut part = all.to_vec();
            part.drain(skip..skip + 2);
            assert!(parse_str(&part).is_err(), "{part:?}");
        }
        // --wss rides on the TLS listener and is off without it.
        assert_eq!(tls.wss, None);
        let mut with = all.to_vec();
        with.splice(2..2, ["--wss", "0.0.0.0:7002"]);
        let Mode::Shared(_, None, Some(tls), None) = parse_str(&with).unwrap().mode else {
            panic!("no tls");
        };
        assert_eq!(tls.wss, Some("0.0.0.0:7002".parse().unwrap()));
        assert!(parse_str(&["--shared", "a", "--wss", "0.0.0.0:7002", "s"]).is_err());
        assert!(parse_str(&["--tls", "0.0.0.0:7001", "s"]).is_err());
        assert!(parse_str(&["--shared", "a", "--tls", "nope", "s"]).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pam_is_off_unless_asked_and_names_a_plain_service() {
        let pam = |extra: &[&str]| {
            let mut args = vec!["--login", "m"];
            args.extend(extra);
            args.push("s");
            match parse_str(&args)?.mode {
                Mode::Login { pam, .. } => Ok(pam),
                other => Err(format!("{other:?}")),
            }
        };
        assert_eq!(pam(&[]), Ok(None));
        assert_eq!(pam(&["--pam"]), Ok(Some("rusty-mux".into())));
        assert_eq!(pam(&["--pam=site_1.x"]), Ok(Some("site_1.x".into())));
        for bad in [
            "--pam=",
            "--pam=a/b",
            "--pam=../x",
            "--pam=.hid",
            "--pam=a b",
        ] {
            assert!(pam(&[bad]).is_err(), "{bad}");
        }
        // It checks the account the map names, so it needs a map.
        assert!(parse_str(&["--pam", "s"]).is_err());
        assert!(parse_str(&["--shared", "a", "--pam", "s"]).is_err());
        assert!(parse_str(&["--forwarded-by", "1", "--pam", "s"]).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_tailnet_listener_is_shared_mode_and_a_tailnet_address() {
        let ok = parse_str(&["--shared", "a", "--tailnet", "100.64.0.7:7000", "s"]).unwrap();
        assert_eq!(
            ok.mode,
            Mode::Shared(
                PathBuf::from("a"),
                Some("100.64.0.7:7000".parse().unwrap()),
                None,
                None
            )
        );
        for bad in [
            &["--tailnet", "100.64.0.7:7000", "s"][..],
            &["--shared", "a", "--tailnet", "127.0.0.1:7000", "s"],
            &["--shared", "a", "--tailnet", "0.0.0.0:7000", "s"],
            &["--shared", "a", "--tailnet", "192.168.1.2:7000", "s"],
            &["--shared", "a", "--tailnet", "100.64.0.7", "s"],
            &["--shared", "a", "--tailnet"],
        ] {
            assert!(parse_str(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pairing_needs_shared_mode_and_the_tailnet() {
        let ok = parse_str(&[
            "--shared",
            "a",
            "--tailnet",
            "100.64.0.7:7000",
            "--pairing",
            "p",
            "s",
        ])
        .unwrap();
        let Mode::Shared(_, Some(_), None, Some(file)) = ok.mode else {
            panic!("not shared with pairing");
        };
        assert_eq!(file, PathBuf::from("p"));
        for bad in [
            &["--shared", "a", "--pairing", "p", "s"][..],
            &[
                "--login",
                "m",
                "--tailnet",
                "100.64.0.7:7000",
                "--pairing",
                "p",
                "s",
            ],
            &["--pairing", "p", "s"],
            &["--shared", "a", "--tailnet", "100.64.0.7:7000", "--pairing"],
        ] {
            assert!(parse_str(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_account_server_serves_without_udp_when_it_cannot_bind() {
        // 192.0.2.1 (TEST-NET-1) is on no interface here.
        let ports: UdpPorts = "192.0.2.1:2000-2001".parse().unwrap();
        let idle = Duration::from_secs(60);
        let runtime = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .unwrap();
        let (account, own) = runtime.block_on(async {
            (
                bind_udp(Some(ports), idle, None, true).await,
                bind_udp(Some(ports), idle, None, false).await,
            )
        });
        assert!(matches!(account, Ok(None)));
        assert!(own.is_err());
    }

    // Account servers and the front door exist on Linux only.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_account_server_and_the_front_door_take_udp_ports() {
        let range = "10.0.0.1:2000-2009".parse::<UdpPorts>().unwrap();
        let account =
            parse_str(&["--forwarded-by", "0", "--udp", "10.0.0.1:2000-2009", "s"]).unwrap();
        assert_eq!(account.udp, Some(range));
        assert_eq!(account.mode, Mode::Forwarded(0));
        let front = parse_str(&["--login", "m", "--udp-ports", "10.0.0.1:2000-2009", "s"]).unwrap();
        let Mode::Login { udp_ports, .. } = front.mode else {
            panic!("not login mode");
        };
        assert_eq!(udp_ports, Some(range));
        assert_eq!(front.udp, None);
    }

    #[test]
    fn a_bad_command_line_is_refused() {
        for bad in [
            &["a", "b"][..],
            &["--forwarded-by", "0"],
            &["--idle-exit", "0"],
            &["--idle-exit", "1m"],
            &["--idle-exit"],
            &["--forwarded-by", "0", "--idle-exit", "5", "s"],
            &["--udp"],
            &["--udp", "nowhere", "s"],
            &["--udp-idle", "0", "s"],
            &["--udp-idle", "1h", "s"],
            &["s", "--config"],
            &["--login", "m"],
            &["--runtime", "r", "s"],
            &["--login", "m", "--forwarded-by", "0", "s"],
            &["--login", "m", "--udp", "0.0.0.0", "s"],
            &["--login", "m", "--config", "c", "s"],
            &["--login", "m", "--no-state", "s"],
            &["--state", "a", "--no-state", "s"],
            &["--state"],
            &["--forwarded-by", "x", "s"],
            &["--forwarded-by", "-1", "s"],
            &["--udp-ports", "0.0.0.0:2000-2009", "s"],
            &["--udp-lifetime", "60", "s"],
            &["--login", "m", "--udp-lifetime", "60", "s"],
            &[
                "--forwarded-by",
                "0",
                "--udp-ports",
                "0.0.0.0:2000-2009",
                "s",
            ],
            &["--login", "m", "--udp-ports", "0.0.0.0:80-90", "s"],
            &["--login", "m", "--udp-ports", "nowhere", "s"],
            &["--shared", "a", "--udp-ports", "0.0.0.0:2000-2009", "s"],
        ] {
            assert!(parse_str(bad).is_err(), "{bad:?}");
        }
    }
}
