//! End to end on real temp folders: a fake home, a skills folder, the real
//! built-in catalog (claude-code and codex).

use ai_env_cli::{args, run, Error, Outcome, Session};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aienv-cli-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }

    fn home(&self) -> PathBuf {
        self.0.join("home")
    }

    /// A skills folder holding `code-review` and `notes-helper`.
    fn skills(&self) -> PathBuf {
        let dir = self.0.join("skills");
        for name in ["code-review", "notes-helper"] {
            fs::create_dir_all(dir.join(name)).unwrap();
            fs::write(dir.join(name).join("SKILL.md"), name).unwrap();
        }
        dir
    }

    fn target(&self, tool_dir: &str, entry: &str) -> PathBuf {
        self.home().join(tool_dir).join("skills").join(entry)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Result, stdout and stderr of one command line.
fn run_full(line: &str, home: &Path) -> (Result<Outcome, Error>, String, String) {
    run_with(line, home, "", false, None)
}

/// As [`run_full`], with stdin text, whether it is a terminal, and an editor.
fn run_with(
    line: &str,
    home: &Path,
    stdin: &str,
    tty: bool,
    editor: Option<&str>,
) -> (Result<Outcome, Error>, String, String) {
    let argv: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    let cmd = args::parse(&argv).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut input = stdin.as_bytes();
    let mut session = Session::new(&mut input, tty, editor.map(str::to_owned));
    let result = run(&cmd, home, &mut session, &mut out, &mut err);
    (
        result,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn run_line(line: &str, home: &Path) -> (Result<Outcome, Error>, String) {
    let (r, out, _) = run_full(line, home);
    (r, out)
}

fn line(verb: &str, skills: &Path, extra: &str) -> String {
    format!("{verb} --skills {} {extra}", skills.display())
}

#[test]
fn list_shows_every_skill_and_tool() {
    let t = Tmp::new();
    let (r, out) = run_line(&line("list", &t.skills(), ""), &t.home());
    assert!(matches!(r, Ok(Outcome::Done)));
    assert_eq!(
        out,
        "code-review  claude-code=-  codex=-\nnotes-helper  claude-code=-  codex=-\n"
    );
}

#[test]
fn enable_without_yes_is_a_dry_run() {
    let t = Tmp::new();
    let (r, out) = run_line(&line("enable code-review", &t.skills(), ""), &t.home());
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(out.contains("link") && out.contains("dry run"), "{out}");
    assert!(fs::symlink_metadata(t.target(".claude", "code-review")).is_err());
    assert!(
        !t.home().exists(),
        "a dry run must not even create the home folder"
    );
}

#[test]
fn enable_then_disable_round_trip_with_yes() {
    let t = Tmp::new();
    let skills = t.skills();
    let (r, _) = run_line(
        &line("enable code-review --yes --tool claude-code", &skills, ""),
        &t.home(),
    );
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(t
        .target(".claude", "code-review")
        .join("SKILL.md")
        .is_file());
    assert!(
        !t.target(".agents", "code-review").exists(),
        "only the chosen tool"
    );

    let (_, listed) = run_line(&line("list", &skills, ""), &t.home());
    assert!(
        listed.contains("code-review  claude-code=enabled  codex=-"),
        "{listed}"
    );

    let (_, again) = run_line(
        &line("enable code-review --yes --tool claude-code", &skills, ""),
        &t.home(),
    );
    assert!(again.contains("nothing to do"), "{again}");

    let (r, _) = run_line(&line("disable code-review --yes", &skills, ""), &t.home());
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(fs::symlink_metadata(t.target(".claude", "code-review")).is_err());
    assert!(
        skills.join("code-review").join("SKILL.md").is_file(),
        "source survives"
    );
}

#[test]
fn a_foreign_folder_is_refused_and_kept_even_with_yes() {
    let t = Tmp::new();
    let foreign = t.target(".claude", "code-review");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("mine.md"), "keep").unwrap();
    let skills = t.skills();
    let enable = line("enable code-review --yes", &skills, "");
    let (r, out) = run_line(&enable, &t.home());
    assert!(matches!(r, Ok(Outcome::Refused)), "{out}");
    assert!(out.contains("refuse"), "{out}");
    // Each tool is planned on its own: the other one is still applied.
    assert!(fs::symlink_metadata(t.target(".agents", "code-review")).is_ok());

    let (r, _) = run_line(&line("disable code-review --yes", &skills, ""), &t.home());
    assert!(matches!(r, Ok(Outcome::Refused)));
    assert_eq!(fs::read_to_string(foreign.join("mine.md")).unwrap(), "keep");
    assert!(fs::symlink_metadata(t.target(".agents", "code-review")).is_err());
}

#[test]
fn bad_names_are_reported() {
    let t = Tmp::new();
    let skills = t.skills();
    assert!(matches!(
        run_line(&line("enable nope --yes", &skills, ""), &t.home()).0,
        Err(Error::UnknownEntry(_))
    ));
    assert!(matches!(
        run_line(&line("list", &skills, "--tool nope"), &t.home()).0,
        Err(Error::UnknownTool(_))
    ));
    let (r, _) = run_line(
        &format!("list --skills {0} --skills {0}", skills.display()),
        &t.home(),
    );
    assert!(matches!(r, Err(Error::DuplicateEntry(_))));
    let (r, _) = run_line("list --skills /no/such/folder", &t.home());
    let Err(Error::Folder(path, _)) = r else {
        panic!("expected a folder error")
    };
    assert_eq!(path, Path::new("/no/such/folder"));
    // A file where a folder is expected also names the path in the message.
    let file = t.0.join("a-file");
    fs::write(&file, "x").unwrap();
    let (r, _) = run_line(&format!("list --skills {}", file.display()), &t.home());
    assert!(r.unwrap_err().to_string().contains("a-file"));
}

#[test]
fn the_binary_sets_exit_codes() {
    let t = Tmp::new();
    let skills = t.skills();
    let aienv = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_aienv"));
        c.args(args)
            .env("HOME", t.home())
            .env("USERPROFILE", t.home());
        c.output().unwrap()
    };
    let s = skills.to_str().unwrap();
    assert_eq!(aienv(&["list", "--skills", s]).status.code(), Some(0));
    assert_eq!(
        aienv(&[
            "enable",
            "code-review",
            "--skills",
            s,
            "--yes",
            "--tool",
            "codex"
        ])
        .status
        .code(),
        Some(0)
    );
    assert_eq!(aienv(&["frob"]).status.code(), Some(2));
    assert_eq!(
        aienv(&["enable", "missing", "--skills", s]).status.code(),
        Some(3)
    );
    assert_eq!(
        aienv(&["list", "--skills", "/no/such/folder"])
            .status
            .code(),
        Some(3)
    );
    assert_eq!(
        aienv(&["list", "--skills", s, "--tool", "x", "--tool", "x"])
            .status
            .code(),
        Some(2)
    );
    let foreign = t.target(".claude", "notes-helper");
    fs::create_dir_all(&foreign).unwrap();
    assert_eq!(
        aienv(&["enable", "notes-helper", "--skills", s, "--yes"])
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn skipped_folders_go_to_stderr_not_stdout() {
    let t = Tmp::new();
    let skills = t.skills();
    fs::create_dir_all(skills.join("Bad_Name")).unwrap();
    fs::write(skills.join("Bad_Name").join("SKILL.md"), "x").unwrap();
    let (r, out, err) = run_full(&line("list", &skills, ""), &t.home());
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(err.contains("skipped") && err.contains("Bad_Name"), "{err}");
    assert!(!out.contains("skipped"), "{out}");
}

#[test]
fn a_failure_partway_says_which_tools_were_already_applied() {
    let t = Tmp::new();
    let skills = t.skills();
    // codex links into home/.agents/skills; a file named .agents makes that fail
    // after claude-code, which comes first in the catalog, has been applied.
    fs::create_dir_all(t.home()).unwrap();
    fs::write(t.home().join(".agents"), "in the way").unwrap();
    let (r, out) = run_line(&line("enable code-review --yes", &skills, ""), &t.home());
    assert!(r.is_err(), "{out}");
    assert!(
        out.contains("claude-code:\n") && out.contains("applied"),
        "{out}"
    );
    assert!(fs::symlink_metadata(t.target(".claude", "code-review")).is_ok());
}

#[test]
fn help_runs_without_a_home_folder() {
    // The binary must print help even when HOME and USERPROFILE are unset.
    let out = Command::new(env!("CARGO_BIN_EXE_aienv"))
        .arg("--help")
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("usage: aienv"));
}

#[test]
fn a_missing_home_folder_is_an_error_not_usage() {
    let out = Command::new(env!("CARGO_BIN_EXE_aienv"))
        .args(["list", "--skills", "."])
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("set HOME"));
}

#[cfg(unix)]
#[test]
fn a_non_utf8_argument_exits_2_instead_of_panicking() {
    use std::os::unix::ffi::OsStrExt;
    let out = Command::new(env!("CARGO_BIN_EXE_aienv"))
        .arg("list")
        .arg("--skills")
        .arg(std::ffi::OsStr::from_bytes(&[b'a', 0xff]))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not valid UTF-8"));
}

fn skill_md(t: &Tmp) -> PathBuf {
    t.0.join("skills").join("code-review").join("SKILL.md")
}

#[test]
fn edit_from_a_file_is_a_dry_run_without_yes() {
    let t = Tmp::new();
    let skills = t.skills();
    let new = t.0.join("new.md");
    fs::write(&new, "better").unwrap();
    let extra = format!("SKILL.md --from {}", new.display());
    let (r, out) = run_line(&line("edit code-review", &skills, &extra), &t.home());
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(
        out.contains("- code-review") && out.contains("+ better"),
        "{out}"
    );
    assert!(out.contains("dry run"), "{out}");
    assert_eq!(fs::read_to_string(skill_md(&t)).unwrap(), "code-review");

    let (r, out) = run_line(
        &line("edit code-review", &skills, &format!("{extra} --yes")),
        &t.home(),
    );
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(out.contains("saved SKILL.md"), "{out}");
    assert_eq!(fs::read_to_string(skill_md(&t)).unwrap(), "better");
}

#[test]
fn edit_from_stdin_and_no_change() {
    let t = Tmp::new();
    let skills = t.skills();
    let l = line("edit code-review", &skills, "SKILL.md --from - --yes");
    let (r, out, _) = run_with(&l, &t.home(), "from stdin", false, None);
    assert!(matches!(r, Ok(Outcome::Done)), "{out}");
    assert_eq!(fs::read_to_string(skill_md(&t)).unwrap(), "from stdin");
    let (_, out, _) = run_with(&l, &t.home(), "from stdin", false, None);
    assert_eq!(out, "nothing changed\n");
}

#[test]
fn edit_refuses_a_path_outside_the_skill() {
    let t = Tmp::new();
    let l = line(
        "edit code-review",
        &t.skills(),
        "../notes-helper/SKILL.md --from - --yes",
    );
    let (r, _, _) = run_with(&l, &t.home(), "x", false, None);
    assert!(r.is_err());
    assert_eq!(
        fs::read_to_string(t.0.join("skills/notes-helper/SKILL.md")).unwrap(),
        "notes-helper"
    );
}

#[cfg(unix)]
#[test]
fn the_editor_needs_a_terminal_or_yes() {
    let t = Tmp::new();
    let skills = t.skills();
    let l = line("edit code-review", &skills, "SKILL.md");
    let (r, _, err) = run_with(&l, &t.home(), "", false, Some("true"));
    assert!(matches!(r, Ok(Outcome::NeedsTerminal)));
    assert!(err.contains("terminal"), "{err}");
    let (r, _, err) = run_with(&l, &t.home(), "", true, None);
    assert!(r.is_err() && err.is_empty());
}

#[cfg(unix)]
#[test]
fn the_editor_result_is_saved_after_y_and_dropped_otherwise() {
    let t = Tmp::new();
    let skills = t.skills();
    let ed = t.0.join("ed.sh");
    fs::write(&ed, "#!/bin/sh\necho edited > \"$1\"\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&ed, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let l = line("edit code-review", &skills, "SKILL.md");
    let ed = ed.to_str().unwrap();
    let (_, out, _) = run_with(&l, &t.home(), "n\n", true, Some(ed));
    assert!(out.contains("+ edited"), "{out}");
    assert_eq!(fs::read_to_string(skill_md(&t)).unwrap(), "code-review");
    let (r, out, _) = run_with(&l, &t.home(), "y\n", true, Some(ed));
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(out.contains("saved"), "{out}");
    assert_eq!(fs::read_to_string(skill_md(&t)).unwrap(), "edited\n");
}

#[test]
fn edit_with_tool_changes_that_tools_copy_only() {
    let t = Tmp::new();
    let skills = t.skills();
    // Linked, so the tool's folder is the source and the edit lands there.
    let (r, _) = run_line(
        &line("enable code-review --yes --tool claude-code", &skills, ""),
        &t.home(),
    );
    assert!(matches!(r, Ok(Outcome::Done)));
    let l = line(
        "edit code-review",
        &skills,
        "SKILL.md --tool claude-code --from - --yes",
    );
    let (r, _, _) = run_with(&l, &t.home(), "via link", false, None);
    assert!(matches!(r, Ok(Outcome::Done)));
    assert_eq!(fs::read_to_string(skill_md(&t)).unwrap(), "via link");
}

/// Enables `code-review` for claude-code as a marked copy, then edits it.
fn edited_copy(t: &Tmp, text: &str) {
    use ai_env_core::{plan_enable, LinkMethod, Observed};
    let skills = t.skills();
    let home = t.home();
    let loaded = ai_env_app::load_entries(&ai_env_app::Scope {
        skills: vec![skills],
        tools: vec![],
    })
    .unwrap();
    let tools = ai_env_app::select_tools(
        &ai_env_app::Scope {
            skills: vec![],
            tools: vec!["claude-code".parse().unwrap()],
        },
        &home,
    )
    .unwrap();
    let entry = &loaded.entries[0];
    let plan = plan_enable(entry, &tools[0], Observed::Absent, LinkMethod::Copy);
    ai_env_fs::apply(&plan).unwrap();
    fs::write(t.target(".claude", "code-review").join("SKILL.md"), text).unwrap();
}

#[test]
fn push_shows_a_diff_then_copies_the_edit_back_with_yes() {
    let t = Tmp::new();
    let skills = t.skills();
    edited_copy(&t, "pushed text");
    let l = line("push code-review", &skills, "--tool claude-code");
    let (r, out) = run_line(&l, &t.home());
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(
        out.contains("+ pushed text") && out.contains("dry run"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(skill_md(&t)).unwrap(), "code-review");

    let (r, out) = run_line(&format!("{l} --yes"), &t.home());
    assert!(matches!(r, Ok(Outcome::Done)));
    assert!(out.contains("matches the source again"), "{out}");
    assert_eq!(fs::read_to_string(skill_md(&t)).unwrap(), "pushed text");
    let (_, listed) = run_line(&line("list", &skills, ""), &t.home());
    assert!(listed.contains("claude-code=enabled"), "{listed}");

    let (r, _) = run_line(&format!("{l} --yes"), &t.home());
    assert!(matches!(r, Err(Error::NotEdited(_))));
}

#[cfg(unix)]
#[test]
fn the_editor_temp_folder_is_private_and_never_reused() {
    use std::os::unix::fs::PermissionsExt;
    let t = Tmp::new();
    let skills = t.skills();
    // The editor reports the mode of its own folder, then edits the file.
    let ed = t.0.join("ed.sh");
    let seen = t.0.join("seen");
    let where_ = t.0.join("where");
    fs::write(
        &ed,
        format!(
            "#!/bin/sh\nstat -c %a \"$(dirname \"$1\")\" > {}\ndirname \"$1\" > {}\necho x > \"$1\"\n",
            seen.display(),
            where_.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o755)).unwrap();
    let l = line("edit code-review", &skills, "SKILL.md --yes");
    let (r, _, err) = run_with(&l, &t.home(), "", false, Some(ed.to_str().unwrap()));
    assert!(matches!(r, Ok(Outcome::Done)), "{err}");
    assert_eq!(fs::read_to_string(&seen).unwrap().trim(), "700");
    assert!(err.is_empty(), "{err}");
    let dir = fs::read_to_string(&where_).unwrap();
    assert!(!Path::new(dir.trim()).exists(), "temp folder removed");
}

/// A Factory checkout with one lens and one domain, and a manifest beside it.
fn factory(t: &Tmp, manifest: &str) -> (PathBuf, PathBuf) {
    let f = t.0.join("factory");
    fs::create_dir_all(f.join("knowledge")).unwrap();
    fs::write(f.join("lens.json"), r#"{"lenses":[{"id":"architect"}]}"#).unwrap();
    fs::write(
        f.join("domains.json"),
        r#"{"rust":{"knowledge":["knowledge/rust.md"]}}"#,
    )
    .unwrap();
    fs::write(f.join("knowledge/rust.md"), "x".repeat(100)).unwrap();
    let m = t.0.join("lel.manifest.json");
    fs::write(&m, manifest).unwrap();
    (f, m)
}

#[test]
fn manifest_check_passes_a_good_manifest_against_factory() {
    let t = Tmp::new();
    let (f, m) = factory(
        &t,
        r#"{"version":1,"lenses":[{"id":"architect","domains":["rust"]}]}"#,
    );
    let l = format!("manifest check --factory {} {}", f.display(), m.display());
    let (r, out, err) = run_full(&l, &t.home());
    assert!(matches!(r, Ok(Outcome::Done)), "{err}");
    assert!(
        out.contains("valid (against Factory)") && err.is_empty(),
        "{out}{err}"
    );
}

#[test]
fn manifest_check_names_the_unknown_domain_and_exits_invalid() {
    let t = Tmp::new();
    let (f, m) = factory(
        &t,
        r#"{"version":1,"lenses":[{"id":"architect","domains":["gpu"]}]}"#,
    );
    let l = format!("manifest check --factory {} {}", f.display(), m.display());
    let (r, out, err) = run_full(&l, &t.home());
    assert!(matches!(r, Ok(Outcome::Refused)));
    assert!(
        out.is_empty() && err.contains("\"gpu\" not in domains.json"),
        "{err}"
    );
}

#[test]
fn manifest_check_without_factory_checks_shape_only_and_reports_bad_json() {
    let t = Tmp::new();
    let (_, m) = factory(&t, r#"{"version":1,"lenses":[{"id":"x","domains":["y"]}]}"#);
    let (r, out, _) = run_full(&format!("manifest check {}", m.display()), &t.home());
    assert!(matches!(r, Ok(Outcome::Done)) && out.contains("shape and budget only"));
    fs::write(&m, "{").unwrap();
    let (r, _, err) = run_full(&format!("manifest check {}", m.display()), &t.home());
    assert!(
        matches!(r, Ok(Outcome::Refused)) && err.contains("not JSON"),
        "{err}"
    );
    let (r, _, _) = run_full("manifest check /nonexistent/m.json", &t.home());
    assert!(r.is_err());
}

#[cfg(unix)]
#[test]
fn manifest_check_refuses_a_symlinked_catalog_file_like_the_runtime() {
    let t = Tmp::new();
    let (f, m) = factory(
        &t,
        r#"{"version":1,"lenses":[{"id":"architect","domains":["rust"]}]}"#,
    );
    let real = t.0.join("elsewhere.md");
    fs::write(&real, "x").unwrap();
    fs::remove_file(f.join("knowledge/rust.md")).unwrap();
    std::os::unix::fs::symlink(&real, f.join("knowledge/rust.md")).unwrap();
    let l = format!("manifest check --factory {} {}", f.display(), m.display());
    let (r, _, err) = run_full(&l, &t.home());
    assert!(r.is_err(), "{err}");
}

/// Fully composed bytes decide the budget: the raw files are small, but the
/// headings, paths and `DOMAIN.md` cross the limit. The factory has one
/// 100-byte knowledge file `knowledge/rust.md` (path 17).
/// Knowledge: 13 + (17 + 4 + 100 + 1) = 135. With a 50-byte DOMAIN.md: 11 + 51 = 62.
/// Plus one lead byte: 136 without the pack, 198 with it.
#[test]
fn manifest_check_counts_headings_and_the_domain_pack() {
    let t = Tmp::new();
    let check = |prompt: usize, pack: bool| {
        let (f, m) = factory(
            &t,
            &format!(
                r#"{{"version":1,"budget":{{"prompt_bytes":{prompt},"file_bytes":100}},"lenses":[{{"id":"architect","domains":["rust"]}}]}}"#
            ),
        );
        let dp = t.0.join("DOMAIN.md");
        let _ = fs::remove_file(&dp);
        if pack {
            fs::write(&dp, "d".repeat(50)).unwrap();
        }
        let l = format!("manifest check --factory {} {}", f.display(), m.display());
        matches!(run_full(&l, &t.home()).0, Ok(Outcome::Done))
    };
    assert!(check(136, false) && !check(135, false));
    assert!(check(198, true) && !check(197, true));
}

#[test]
fn manifest_check_refuses_a_domain_pack_that_is_not_a_regular_file_like_the_runtime() {
    let t = Tmp::new();
    let (f, m) = factory(
        &t,
        r#"{"version":1,"lenses":[{"id":"architect","domains":["rust"]}]}"#,
    );
    let l = format!("manifest check --factory {} {}", f.display(), m.display());
    fs::create_dir(t.0.join("DOMAIN.md")).unwrap();
    assert!(run_full(&l, &t.home()).0.is_err(), "a directory");
    #[cfg(unix)]
    {
        fs::remove_dir(t.0.join("DOMAIN.md")).unwrap();
        fs::write(t.0.join("real.md"), "x").unwrap();
        std::os::unix::fs::symlink(t.0.join("real.md"), t.0.join("DOMAIN.md")).unwrap();
        assert!(run_full(&l, &t.home()).0.is_err(), "a symlink");
    }
}

#[test]
fn manifest_check_refuses_undecodable_text_like_the_runtime() {
    let t = Tmp::new();
    let (f, m) = factory(
        &t,
        r#"{"version":1,"lenses":[{"id":"architect","domains":["rust"]}]}"#,
    );
    let l = format!("manifest check --factory {} {}", f.display(), m.display());
    fs::write(t.0.join("DOMAIN.md"), [0xff, 0xfe]).unwrap();
    assert!(run_full(&l, &t.home()).0.is_err(), "DOMAIN.md");
    fs::remove_file(t.0.join("DOMAIN.md")).unwrap();
    fs::write(f.join("knowledge/rust.md"), [0xff; 10]).unwrap();
    assert!(
        run_full(&l, &t.home()).0.is_err()
            || !matches!(run_full(&l, &t.home()).0, Ok(Outcome::Done)),
        "knowledge"
    );
}

#[cfg(unix)]
#[test]
fn manifest_check_refuses_a_symlinked_domain_map() {
    let t = Tmp::new();
    let (f, m) = factory(
        &t,
        r#"{"version":1,"lenses":[{"id":"architect","domains":["rust"]}]}"#,
    );
    let real = t.0.join("map.json");
    fs::rename(f.join("domains.json"), &real).unwrap();
    std::os::unix::fs::symlink(&real, f.join("domains.json")).unwrap();
    let l = format!("manifest check --factory {} {}", f.display(), m.display());
    assert!(run_full(&l, &t.home()).0.is_err());
}
