#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use rb_rlbot_launch::{LaunchError, Launcher, ProcessSpec};
use rb_rlbot_match::parse_bot;
use std::{collections::BTreeMap, fs, path::PathBuf, time::Duration};

const PROBE: &str = env!("CARGO_BIN_EXE_rb_launch_probe");
const WAIT: Duration = Duration::from_secs(30);

fn quoted() -> String {
    format!("\"{PROBE}\"")
}

fn spec(name: &str, args: &str, dir: PathBuf) -> ProcessSpec {
    ProcessSpec {
        name: name.into(),
        agent_id: format!("test/{name}"),
        root_dir: dir,
        command: format!("{} {args}", quoted()),
        environment: BTreeMap::new(),
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rb_launch_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_bot_sees_port_agent_id_root_dir_and_its_own_environment() {
    let dir = scratch("env");
    let out = dir.join("seen.txt");
    let mut s = spec(
        "env_bot",
        &format!("env \"{}\"", out.display()),
        dir.clone(),
    );
    s.environment.insert("PROBE_EXTRA".into(), "extra".into());
    // A configured value must not override the two RLBot variables.
    s.environment
        .insert("RLBOT_AGENT_ID".into(), "wrong".into());
    let mut launcher = Launcher::new(23234);
    launcher.start(&s).unwrap();
    launcher.wait_all(WAIT).unwrap();
    let seen = fs::read_to_string(&out).unwrap();
    let lines: Vec<&str> = seen.lines().collect();
    assert_eq!(lines[0], "23234");
    assert_eq!(lines[1], "test/env_bot");
    assert_eq!(
        fs::canonicalize(lines[2]).unwrap(),
        fs::canonicalize(&dir).unwrap()
    );
    assert_eq!(lines[3], "extra");
}

#[test]
fn a_non_zero_exit_is_an_error_naming_the_bot() {
    let mut launcher = Launcher::new(1);
    launcher
        .start(&spec("broken_bot", "exit 3", std::env::temp_dir()))
        .unwrap();
    let err = launcher.wait_all(WAIT).unwrap_err();
    assert!(matches!(&err, LaunchError::Failed { name, code: Some(3) } if name == "broken_bot"));
    assert!(err.to_string().contains("broken_bot"));
}

#[test]
fn a_missing_root_dir_is_a_spawn_error_naming_the_bot() {
    let mut launcher = Launcher::new(1);
    let gone = std::env::temp_dir().join("rb_launch_no_such_dir_x");
    let err = launcher
        .start(&spec("lost_bot", "exit 0", gone))
        .unwrap_err();
    assert!(matches!(err, LaunchError::Spawn { ref name, .. } if name == "lost_bot"));
}

#[test]
fn wait_all_times_out_naming_what_still_runs() {
    let mut launcher = Launcher::new(1);
    launcher
        .start(&spec("idle_bot", "sleep", std::env::temp_dir()))
        .unwrap();
    let err = launcher.wait_all(Duration::from_millis(100)).unwrap_err();
    assert!(matches!(err, LaunchError::Timeout { ref names } if names == &["idle_bot"]));
    launcher.shutdown(Duration::from_secs(5)).unwrap();
    assert_eq!(launcher.running(), 0);
}

#[test]
fn shutdown_stops_a_running_bot() {
    let mut launcher = Launcher::new(1);
    launcher
        .start(&spec("idle_bot", "sleep", std::env::temp_dir()))
        .unwrap();
    launcher.shutdown(Duration::from_secs(10)).unwrap();
    assert_eq!(launcher.running(), 0);
}

#[cfg(unix)]
fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(unix)]
fn wait_gone(pid: &str) -> bool {
    let end = std::time::Instant::now() + WAIT;
    while alive(pid) {
        if std::time::Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[cfg(unix)]
#[test]
fn dropping_the_launcher_kills_the_whole_process_tree() {
    let dir = scratch("drop");
    let pidfile = dir.join("pid.txt");
    // The shell starts a grandchild and writes its pid.
    let mut s = spec("tree_bot", "sleep", dir.clone());
    s.command = format!(
        "{} sleep & echo $! > \"{}\"; wait",
        quoted(),
        pidfile.display()
    );
    let mut launcher = Launcher::new(1);
    launcher.start(&s).unwrap();
    let end = std::time::Instant::now() + WAIT;
    while !pidfile.exists() || fs::read_to_string(&pidfile).unwrap().trim().is_empty() {
        assert!(std::time::Instant::now() < end, "no pid written");
        std::thread::sleep(Duration::from_millis(20));
    }
    let pid = fs::read_to_string(&pidfile).unwrap().trim().to_string();
    assert!(alive(&pid));
    drop(launcher);
    assert!(wait_gone(&pid), "grandchild {pid} survived the drop");
}

#[cfg(unix)]
#[test]
fn a_bot_that_ignores_the_polite_stop_is_killed_after_the_timeout() {
    let mut s = spec("stubborn_bot", "sleep", std::env::temp_dir());
    s.command = "trap '' TERM; while true; do sleep 1; done".into();
    let mut launcher = Launcher::new(1);
    launcher.start(&s).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let killed = launcher.shutdown(Duration::from_millis(300)).unwrap();
    assert_eq!(killed, 1);
    assert_eq!(launcher.running(), 0);
}

#[test]
fn a_bot_config_converts_and_an_empty_command_means_start_it_yourself() {
    let base = std::env::temp_dir();
    let with = parse_bot(
        "[settings]\nname = \"A\"\nagent_id = \"x/a\"\nrun_command = \"python a.py\"\nrun_command_linux = \"python3 a.py\"\n",
        &base,
    )
    .unwrap();
    let spec = ProcessSpec::for_bot(&with).unwrap();
    let expected = if cfg!(target_os = "linux") {
        "python3 a.py"
    } else {
        "python a.py"
    };
    assert_eq!(spec.command, expected);
    assert_eq!((spec.name.as_str(), spec.agent_id.as_str()), ("A", "x/a"));
    let without = parse_bot(
        "[settings]\nname = \"B\"\nagent_id = \"x/b\"\nrun_command = \"\"\n",
        &base,
    )
    .unwrap();
    assert!(ProcessSpec::for_bot(&without).is_none());
    assert!(!Launcher::new(1).start_bot(&without).unwrap());
}

/// Starts `command` as its own process, waits for it to write a descendant pid into `pidfile`.
#[cfg(unix)]
fn start_with_pidfile(
    launcher: &mut Launcher,
    name: &str,
    command: String,
    pidfile: &std::path::Path,
) -> String {
    let mut s = spec(name, "sleep", std::env::temp_dir());
    s.command = command;
    launcher.start(&s).unwrap();
    let end = std::time::Instant::now() + WAIT;
    while !pidfile.exists() || fs::read_to_string(pidfile).unwrap().trim().is_empty() {
        assert!(std::time::Instant::now() < end, "no pid written");
        std::thread::sleep(Duration::from_millis(20));
    }
    fs::read_to_string(pidfile).unwrap().trim().to_string()
}

/// Polls until the shell (the group leader) has been reaped.
#[cfg(unix)]
fn wait_for_leader_exit(launcher: &mut Launcher, name: &str) {
    let end = std::time::Instant::now() + WAIT;
    loop {
        if launcher.poll().iter().any(|e| e.name == name) {
            return;
        }
        assert!(std::time::Instant::now() < end, "{name} never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// Offline probe 1: the shell backgrounds a harmless `sleep` and exits first. The group still has a
// live member, so the launcher must keep owning it and tear it down.
#[cfg(unix)]
#[test]
fn a_descendant_outliving_its_shell_is_still_torn_down_by_shutdown() {
    let dir = scratch("leader_first");
    let pidfile = dir.join("pid.txt");
    let mut launcher = Launcher::new(1);
    let pid = start_with_pidfile(
        &mut launcher,
        "orphaning_bot",
        format!("sleep 300 & echo $! > \"{}\"", pidfile.display()),
        &pidfile,
    );
    wait_for_leader_exit(&mut launcher, "orphaning_bot");
    assert!(alive(&pid), "descendant should outlive its shell");
    assert_eq!(launcher.lingering(), 1, "the group must stay owned");
    // A plain sleep dies on the polite stop, so no kill is needed.
    assert_eq!(launcher.shutdown(Duration::from_millis(300)).unwrap(), 0);
    assert_eq!((launcher.running(), launcher.lingering()), (0, 0));
    assert!(wait_gone(&pid), "descendant {pid} survived shutdown");
    let _ = std::process::Command::new("kill")
        .args(["-KILL", &pid])
        .stderr(std::process::Stdio::null())
        .status();
}

// Offline probe 2: the leader exits on SIGTERM but a descendant ignores it, so only the final
// SIGKILL to the group can remove it, and the leader is already gone by then.
#[cfg(unix)]
#[test]
fn a_term_ignoring_descendant_is_killed_after_its_leader_exited_on_term() {
    let dir = scratch("term_ignored");
    let pidfile = dir.join("pid.txt");
    let mut launcher = Launcher::new(1);
    let pid = start_with_pidfile(
        &mut launcher,
        "stubborn_child_bot",
        format!(
            "(trap '' TERM; exec sleep 300) & echo $! > \"{}\"; trap 'exit 0' TERM; wait",
            pidfile.display()
        ),
        &pidfile,
    );
    std::thread::sleep(Duration::from_millis(200));
    // The leader exits on TERM; only the final kill can remove the survivor.
    assert_eq!(launcher.shutdown(Duration::from_millis(500)).unwrap(), 1);
    assert_eq!(launcher.lingering(), 0);
    let gone = wait_gone(&pid);
    let _ = std::process::Command::new("kill")
        .args(["-KILL", &pid])
        .stderr(std::process::Stdio::null())
        .status();
    assert!(gone, "TERM-ignoring descendant {pid} survived shutdown");
}

#[cfg(unix)]
#[test]
fn dropping_the_launcher_kills_a_descendant_that_outlived_its_shell() {
    let dir = scratch("drop_orphan");
    let pidfile = dir.join("pid.txt");
    let mut launcher = Launcher::new(1);
    let pid = start_with_pidfile(
        &mut launcher,
        "orphaning_bot",
        format!("sleep 300 & echo $! > \"{}\"", pidfile.display()),
        &pidfile,
    );
    wait_for_leader_exit(&mut launcher, "orphaning_bot");
    assert_eq!(launcher.lingering(), 1);
    drop(launcher);
    let gone = wait_gone(&pid);
    let _ = std::process::Command::new("kill")
        .args(["-KILL", &pid])
        .stderr(std::process::Stdio::null())
        .status();
    assert!(gone, "descendant {pid} survived the drop");
}

#[test]
fn a_bot_config_with_an_empty_base_dir_starts_in_the_current_dir() {
    // `load_bot("bot.toml")` has the empty path as its base; the default root_dir is then empty.
    let out = scratch("emptyroot").join("seen.txt");
    let src = format!(
        "[settings]\nname = \"rel_bot\"\nagent_id = \"test/rel\"\nrun_command = '{} env \"{}\"'\n",
        quoted(),
        out.display()
    );
    let bot = parse_bot(&src, std::path::Path::new("")).unwrap();
    assert_eq!(bot.root_dir, PathBuf::new());
    let mut launcher = Launcher::new(1);
    assert!(launcher.start_bot(&bot).unwrap());
    launcher.wait_all(WAIT).unwrap();
    let seen = fs::read_to_string(&out).unwrap();
    assert_eq!(
        fs::canonicalize(seen.lines().nth(2).unwrap()).unwrap(),
        fs::canonicalize(std::env::current_dir().unwrap()).unwrap()
    );
}
