//! Build a consumer in isolation. A workspace-wide build also builds the
//! libtest host and would otherwise hide a packaging regression on Windows.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::process::Command;

fn run(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn standalone_consumer_needs_only_its_own_executable() {
    let root = std::env::temp_dir().join(format!("worktree install {}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let project = root.join("consumer");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("Cargo.toml"),
        format!(
            r#"
[workspace]
[package]
name = "worktree-consumer"
version = "0.1.0"
edition = "2021"

[dependencies]
rusty_worktree = {{ path = {:?} }}
"#,
            env!("CARGO_MANIFEST_DIR")
        ),
    )
    .unwrap();
    fs::write(
        project.join("src/main.rs"),
        r#"
fn main() -> Result<(), String> {
    #[cfg(windows)]
    rusty_worktree::dispatch_windows_supervisor();

    let repo = rusty_worktree::Repo::open(std::path::Path::new("repo"))?;
    let dir = repo.add_branch(&repo.root().with_file_name("worktree"), "card", "HEAD")?;
    assert!(repo.changed(&dir)?.is_empty());
    repo.remove(&dir)?;
    assert!(!dir.exists());
    Ok(())
}
"#,
    )
    .unwrap();

    let install = root.join("install");
    run(Command::new(env!("CARGO"))
        .current_dir(&project)
        .args([
            "install",
            "--offline",
            "--debug",
            "--path",
            ".",
            "--target-dir",
        ])
        .arg(root.join("target"))
        .arg("--root")
        .arg(&install));
    let bin = install.join("bin");
    assert_eq!(bin.read_dir().unwrap().count(), 1);
    let exe = bin.join(format!("worktree-consumer{}", std::env::consts::EXE_SUFFIX));
    run(Command::new("git")
        .current_dir(&root)
        .args(["init", "-q", "repo"]));
    run(Command::new("git").current_dir(root.join("repo")).args([
        "-c",
        "user.name=test",
        "-c",
        "user.email=t@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--allow-empty",
        "-qm",
        "base",
    ]));

    let path = std::env::var_os("PATH").unwrap();
    let clean = std::env::split_paths(&path)
        .filter(|dir| !dir.join("rusty-worktree-supervisor.exe").exists());
    run(Command::new(exe)
        .current_dir(&root)
        .env("PATH", std::env::join_paths(clean).unwrap()));
    fs::remove_dir_all(root).unwrap();
}
