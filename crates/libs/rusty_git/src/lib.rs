//! `rusty_git`: a real (if intentionally scoped-down) pure-Rust Git
//! implementation — real SHA-1 content addressing, real zlib-wrapped loose
//! objects, a real binary-compatible index (staging area), and real nested
//! tree/commit objects a genuine `git` installation can read.
//!
//! Known, explicitly-documented gaps (see each module's own doc comment for
//! detail): reads cover loose objects, packs (with deltas) and alternates
//! ([`pack`]), and index versions 2 to 4; writes are loose only; the index's
//! stat-cache fields are always zeroed (see [`index`]); there is no merge and
//! no remotes.

pub mod fs;
pub mod gitignore;
pub mod head;
pub mod index;
pub mod objects;
pub mod pack;
pub mod repository;
pub mod sha1;
pub mod tree_builder;
pub mod zlib;

pub use index::{Index, IndexEntry};
pub use objects::{
    decode_commit, decode_tree, encode_commit, encode_tree, Commit, ObjectError, ObjectKind,
    TreeEntry,
};
pub use repository::{CommitLog, Repository, StatusEntry};

#[cfg(test)]
mod real_git_interop_tests {
    //! These tests shell out to the system `git` binary to verify this
    //! crate's output is genuinely readable by real git, not merely
    //! internally self-consistent. Skipped (not failed) if `git` isn't on
    //! `PATH`.

    use super::*;
    use std::process::Command;

    fn git_available() -> bool {
        Command::new("git")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rusty_git_real_interop_{name}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_a_loose_object_real_git_wrote() {
        if !git_available() {
            eprintln!("skipping: git not on PATH");
            return;
        }
        let dir = temp_dir("read_real_loose");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        // Repetitive text, so real zlib picks Huffman codes and back-references.
        let body = "the quick brown fox jumps over the lazy dog\n".repeat(200);
        let file = dir.join("f.txt");
        std::fs::write(&file, &body).unwrap();
        let hash = git(&["hash-object", "-w", "f.txt"]);
        let path = dir.join(".git/objects").join(&hash[..2]).join(&hash[2..]);
        let raw = zlib::decompress(&std::fs::read(path).unwrap()).unwrap();
        let (header, content) = raw.split_at(raw.iter().position(|&b| b == 0).unwrap() + 1);
        assert_eq!(header, format!("blob {}\0", body.len()).as_bytes());
        assert_eq!(content, body.as_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_git_cat_file_reads_a_blob_this_crate_wrote() {
        if !git_available() {
            eprintln!("skipping: git not on PATH");
            return;
        }
        let dir = temp_dir("blob");
        let repo = Repository::init(&dir).unwrap();
        let oid = objects::write_object(&repo.git_dir, ObjectKind::Blob, b"hello world").unwrap();

        let output = Command::new("git")
            .arg("--git-dir")
            .arg(&repo.git_dir)
            .arg("cat-file")
            .arg("-p")
            .arg(&oid)
            .output()
            .expect("git cat-file should run");
        assert!(output.status.success(), "git cat-file failed: {:?}", output);
        assert_eq!(output.stdout, b"hello world");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_git_log_reads_a_commit_this_crate_wrote() {
        if !git_available() {
            eprintln!("skipping: git not on PATH");
            return;
        }
        let dir = temp_dir("commit");
        let repo = Repository::init(&dir).unwrap();
        std::fs::write(dir.join("hello.txt"), b"hello world").unwrap();
        repo.add(&["hello.txt".to_string()]).unwrap();
        let commit_oid = repo
            .create_commit("Initial commit", "Rusty Git <rusty@git.test>")
            .unwrap();

        let output = Command::new("git")
            .arg("--git-dir")
            .arg(&repo.git_dir)
            .arg("--work-tree")
            .arg(&repo.work_tree)
            .arg("log")
            .arg("--oneline")
            .output()
            .expect("git log should run");
        assert!(output.status.success(), "git log failed: {:?}", output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains(&commit_oid[..7]),
            "expected {commit_oid} in: {stdout}"
        );
        assert!(stdout.contains("Initial commit"));

        let ls_tree = Command::new("git")
            .arg("--git-dir")
            .arg(&repo.git_dir)
            .arg("ls-tree")
            .arg(&commit_oid)
            .output()
            .expect("git ls-tree should run");
        assert!(ls_tree.status.success());
        assert!(String::from_utf8_lossy(&ls_tree.stdout).contains("hello.txt"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_git_ls_files_reads_this_crates_index() {
        if !git_available() {
            eprintln!("skipping: git not on PATH");
            return;
        }
        let dir = temp_dir("index");
        let repo = Repository::init(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"a").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("b.txt"), b"b").unwrap();
        repo.add(&[".".to_string()]).unwrap();

        let output = Command::new("git")
            .arg("--git-dir")
            .arg(&repo.git_dir)
            .arg("--work-tree")
            .arg(&repo.work_tree)
            .arg("ls-files")
            .arg("--stage")
            .output()
            .expect("git ls-files should run");
        assert!(output.status.success(), "git ls-files failed: {:?}", output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("a.txt"), "expected a.txt in: {stdout}");
        assert!(
            stdout.contains("sub/b.txt"),
            "expected sub/b.txt in: {stdout}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn run_git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn seed_repo(dir: &std::path::Path) {
        run_git(dir, &["init", "-q"]);
        run_git(dir, &["config", "user.email", "t@example.com"]);
        run_git(dir, &["config", "user.name", "t"]);
        for round in 0..6 {
            let body = format!("{}round {round}\n", "shared line of text\n".repeat(300));
            std::fs::write(dir.join("a.txt"), &body).unwrap();
            std::fs::write(dir.join(format!("b{round}.txt")), &body).unwrap();
            run_git(dir, &["add", "-A"]);
            run_git(dir, &["commit", "-q", "-m", &format!("r{round}")]);
        }
    }

    fn assert_reads_every_object(git_dir: &std::path::Path, repo: &std::path::Path) {
        let listing = run_git(repo, &["rev-list", "--objects", "--all"]);
        let mut count = 0;
        for line in listing.lines() {
            let oid = line.split(' ').next().unwrap();
            let (kind, content) = objects::read_object(git_dir, oid).unwrap();
            let want = run_git(repo, &["cat-file", "-t", oid]);
            assert_eq!(kind.as_str(), want.trim(), "kind of {oid}");
            let out = Command::new("git")
                .current_dir(repo)
                .args(["cat-file", kind.as_str(), oid])
                .output()
                .unwrap();
            assert_eq!(content, out.stdout, "content of {oid}");
            count += 1;
        }
        assert!(count > 12, "only {count} objects");
    }

    #[test]
    fn reads_every_object_from_a_delta_pack() {
        if !git_available() {
            return;
        }
        let dir = temp_dir("pack");
        seed_repo(&dir);
        run_git(&dir, &["gc", "-q", "--aggressive", "--prune=now"]);
        assert!(!run_git(&dir, &["count-objects", "-v"]).contains("packs: 0"));
        assert_reads_every_object(&dir.join(".git"), &dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_packed_objects_through_alternates() {
        if !git_available() {
            return;
        }
        let base = temp_dir("alt_base");
        seed_repo(&base);
        run_git(&base, &["gc", "-q", "--aggressive", "--prune=now"]);
        let clone = temp_dir("alt_clone");
        let _ = std::fs::remove_dir_all(&clone);
        run_git(
            &base,
            &[
                "clone",
                "-q",
                "--shared",
                base.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        assert_reads_every_object(&clone.join(".git"), &clone);
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&clone);
    }

    #[test]
    fn reads_index_versions_3_and_4() {
        if !git_available() {
            return;
        }
        let dir = temp_dir("read_index_v3_v4");
        seed_repo(&dir);
        std::fs::create_dir_all(dir.join("sub/deeper")).unwrap();
        std::fs::write(dir.join("sub/deeper/x.txt"), "x\n").unwrap();
        std::fs::write(dir.join("sub/deeper/y.txt"), "y\n").unwrap();
        std::fs::write(dir.join("intent.txt"), "i\n").unwrap();
        run_git(&dir, &["add", "sub"]);
        run_git(&dir, &["add", "-N", "intent.txt"]);
        let want: Vec<String> = run_git(&dir, &["ls-files"])
            .lines()
            .map(str::to_owned)
            .collect();
        for version in ["3", "4"] {
            run_git(&dir, &["update-index", "--index-version", version]);
            let idx = index::Index::read(&dir.join(".git")).unwrap();
            let got: Vec<&str> = idx.entries().iter().map(|e| e.path.as_str()).collect();
            let mut want_sorted = want.clone();
            want_sorted.sort();
            assert_eq!(got, want_sorted, "index v{version}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
