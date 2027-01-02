//! `nxn` against stand-in `ssh` and `tailscale` programs.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const STATUS: &str = r#"{"BackendState":"Running","Peer":{
"nodekey:1111111111111111111111111111111111111111111111111111111111111111":
{"DNSName":"box.t.ts.net.","TailscaleIPs":["100.64.0.1"],"Online":true,"Active":true,"Relay":"nyc"},
"nodekey:2222222222222222222222222222222222222222222222222222222222222222":
{"DNSName":"web.t.ts.net.","TailscaleIPs":["100.64.0.2"],"Online":false}}}"#;

/// A home with an SSH config and a tailnet status, removed on drop.
struct Home(PathBuf);

impl Home {
    fn new(name: &str, config: &str, status: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nxn-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".ssh")).expect("home");
        fs::write(dir.join(".ssh/config"), config).expect("config");
        fs::write(dir.join("status.json"), status).expect("status");
        Self(dir)
    }

    fn nxn(&self, args: &[&str]) -> Output {
        self.nxn_with("tailscale", args)
    }

    fn nxn_with(&self, tailscale: &str, args: &[&str]) -> Output {
        // Committed files: a script written here could be open for writing in
        // another test's fork, and then can't be run.
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        Command::new(env!("CARGO_BIN_EXE_nxn"))
            .args(args)
            .env("HOME", &self.0)
            .env("NXN_SSH", fixtures.join("ssh"))
            .env("NXN_TAILSCALE", fixtures.join(tailscale))
            .output()
            .expect("nxn ran")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn ls_joins_hosts_and_machines() {
    let got = Home::new("ls", "Host web work\n", STATUS).nxn(&["ls"]);
    assert_eq!(
        out(&got),
        "web           example.com\n\
         work          100.64.0.1    relayed (nyc)\n\
         web.t.ts.net  web.t.ts.net  offline\n"
    );
    assert!(got.status.success() && got.stderr.is_empty());
}

#[test]
fn ls_without_a_working_tailscale_still_lists_the_hosts() {
    let home = Home::new("no-tailscale", "Host web\n", "{broken");
    let broken = home.nxn(&["ls"]);
    let missing = home.nxn_with("not-there", &["ls"]);
    for (got, why) in [
        (broken, "can't read the output"),
        (missing, "not installed"),
    ] {
        assert_eq!(out(&got), "web  example.com\n");
        assert!(
            got.status.success() && err(&got).contains(why),
            "{}",
            err(&got)
        );
    }
}

#[test]
fn a_host_that_hangs_is_listed_with_its_problem() {
    let began = Instant::now();
    let got = Home::new("slow", "Host slow web\n", STATUS).nxn(&["ls"]);
    assert!(out(&got).contains("no answer after 5 s") && out(&got).contains("example.com"));
    assert!(began.elapsed() < Duration::from_secs(30));
}

#[test]
fn route_shows_the_jump_and_only_its_path() {
    let got = Home::new("route", "Host db work\n", STATUS).nxn(&["route", "db"]);
    assert_eq!(
        out(&got),
        "this machine\n  -> work  me@100.64.0.2:22  tailnet, offline\n  \
         -> db  10.0.0.2:22  through the hop before; its path can't be seen from here\n"
    );
}

#[test]
fn ssh_gets_the_host_or_the_machines_full_name_and_its_exit_code_comes_back() {
    let home = Home::new("ssh", "Host web\n", STATUS);
    for (node, given) in [
        ("web", "web"),
        ("box", "box.t.ts.net"),
        ("100.64.0.1", "100.64.0.1"),
    ] {
        let got = home.nxn(&["ssh", node]);
        assert_eq!(out(&got), format!("ssh got: -- {given}\n"));
        assert_eq!(got.status.code(), Some(7));
    }
}

#[test]
fn a_shown_name_opens_the_machine_it_was_shown_for() {
    let home = Home::new("clash", "Host box box.t.ts.net\n", STATUS);
    assert!(out(&home.nxn(&["ls"])).contains("\n100.64.0.1    100.64.0.1    relayed (nyc)\n"));
    for (node, given) in [("box", "box"), ("100.64.0.1", "100.64.0.1")] {
        assert_eq!(
            out(&home.nxn(&["ssh", node])),
            format!("ssh got: -- {given}\n")
        );
    }
}

#[test]
fn a_listed_machine_that_has_gone_is_not_handed_to_ssh() {
    let home = Home::new("gone", "Host web\n", STATUS);
    assert!(out(&home.nxn(&["ls"])).contains("box "));
    fs::write(home.0.join("status.json"), r#"{"BackendState":"Running"}"#).expect("status");
    for command in ["ssh", "route"] {
        let got = home.nxn(&[command, "box"]);
        assert_eq!((got.status.code(), out(&got)), (Some(1), String::new()));
        assert!(err(&got).contains("no machine `box`"), "{}", err(&got));
    }
}

#[test]
fn an_option_is_never_passed_to_ssh_as_a_name() {
    let got = Home::new("option", "", STATUS).nxn(&["ssh", "-oProxyCommand=touch x"]);
    assert_eq!((got.status.code(), out(&got)), (Some(1), String::new()));
    assert!(err(&got).contains("can't be used as a machine name"));
}

#[test]
fn a_wrong_command_line_shows_the_usage() {
    let got = Home::new("usage", "", STATUS).nxn(&["sssh"]);
    assert_eq!(got.status.code(), Some(2));
    assert!(err(&got).starts_with("Usage: nxn ls"));
}
