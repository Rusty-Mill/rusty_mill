use super::*;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

const JTI: &str = "aabbccdd";

fn line(prev: &str, seq: u64, decision: &str, tool: &str, reason: &str) -> String {
    format!(
        "{{\"prev\":\"{prev}\",\"seq\":{seq},\"ts_ms\":1,\"session\":\"s1\",\"jti\":\"{JTI}\",\"sub\":\"x\",\"claim\":\"c\",\"tool\":\"{tool}\",\"decision\":\"{decision}\",\"reason\":\"{reason}\"}}"
    )
}

/// A chained log of `(decision, tool, reason)` entries, one line each.
fn chain(entries: &[(&str, &str, &str)]) -> (Vec<u8>, u64, String) {
    let (mut out, mut prev) = (String::new(), ZERO.to_owned());
    for (i, (d, t, r)) in entries.iter().enumerate() {
        let l = line(&prev, i as u64, d, t, r);
        prev = sha(l.as_bytes());
        out.push_str(&l);
        out.push('\n');
    }
    (out.into_bytes(), entries.len() as u64, prev)
}

fn head_file(count: u64, head: &str) -> String {
    format!("{{\"count\":{count},\"head\":\"{head}\"}}\n")
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("witness-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join(JTI)).expect("temp dir");
    d
}

fn one(entries: &[(&str, &str, &str)], sealed: bool, name: &str) -> Vec<Finding> {
    let root = temp(name);
    let (bytes, count, head) = chain(entries);
    fs::write(root.join(JTI).join("s1.jsonl"), bytes).expect("log");
    if sealed {
        fs::write(root.join(JTI).join("s1.head"), head_file(count, &head)).expect("head");
    }
    findings(&root, JTI)
}

#[test]
fn a_sealed_log_posts_one_head_note() {
    let f = one(&[("allow", "t", "ok")], true, "sealed");
    assert_eq!(f.len(), 1);
    assert!(
        f[0].text.contains("sealed, count 1, head "),
        "{}",
        f[0].text
    );
    assert_eq!(f[0].op, format!("witness-{JTI}-s1-head"));
}

#[test]
fn a_log_without_a_head_file_is_unsealed() {
    let f = one(&[("allow", "t", "ok")], false, "unsealed");
    assert!(f[0].text.contains("unsealed, count 1"), "{}", f[0].text);
}

#[test]
fn an_empty_log_is_sealed_with_the_zero_head() {
    let f = one(&[], true, "empty");
    assert!(f[0].text.contains(&format!("sealed, count 0, head {ZERO}")));
}

#[test]
fn each_denial_is_a_note_with_its_seq_tool_and_reason() {
    let f = one(
        &[("allow", "a", "ok"), ("deny", "git_push", "rules")],
        true,
        "deny",
    );
    assert_eq!(f.len(), 2);
    assert_eq!(f[1].op, format!("witness-{JTI}-s1-deny-1"));
    assert!(f[1]
        .text
        .contains("denied seq 1 tool git_push reason rules"));
}

#[test]
fn denials_past_the_cap_become_one_summary() {
    let many = vec![("deny", "t", "rules"); MAX_DENIALS + 3];
    let f = one(&many, true, "cap");
    assert_eq!(f.len(), 1 + MAX_DENIALS + 1);
    assert!(f.last().expect("last").text.contains("+3 more denials"));
}

#[test]
fn a_tampered_line_is_broken_at_the_next_seq() {
    let (mut b, _, _) = chain(&[("allow", "tool_a", "ok"), ("allow", "tool_b", "ok")]);
    let at = b.windows(6).position(|w| w == b"tool_a").expect("tool_a");
    b[at + 5] = b'z';
    assert_eq!(verify(JTI, &b).expect_err("broken").0, 1);
}

#[test]
fn a_dropped_last_line_disagrees_with_the_head_file() {
    let root = temp("trunc");
    let (bytes, count, head) = chain(&[("allow", "a", "ok"), ("allow", "b", "ok")]);
    let cut = bytes[..bytes.len() - 1]
        .iter()
        .rposition(|b| *b == b'\n')
        .expect("nl")
        + 1;
    fs::write(root.join(JTI).join("s1.jsonl"), &bytes[..cut]).expect("log");
    fs::write(root.join(JTI).join("s1.head"), head_file(count, &head)).expect("head");
    let f = findings(&root, JTI);
    assert!(
        f[0].text.contains("BROKEN: head file disagrees"),
        "{}",
        f[0].text
    );
}

#[test]
fn a_torn_last_line_is_broken() {
    let (mut b, _, _) = chain(&[("allow", "a", "ok")]);
    b.pop();
    assert_eq!(
        verify(JTI, &b).expect_err("torn"),
        (0, "torn last line".into())
    );
}

#[test]
fn reordered_lines_are_broken() {
    let (b, _, _) = chain(&[("allow", "a", "ok"), ("allow", "b", "ok")]);
    let s = String::from_utf8(b).expect("utf8");
    let mut lines: Vec<&str> = s.lines().collect();
    lines.swap(0, 1);
    let swapped = format!("{}\n", lines.join("\n"));
    assert!(verify(JTI, swapped.as_bytes()).is_err());
}

#[test]
fn a_line_naming_another_token_is_broken() {
    let (b, _, _) = chain(&[("allow", "a", "ok")]);
    assert_eq!(verify("other", &b).expect_err("jti").0, 0);
}

#[test]
fn a_symlinked_log_is_refused_not_followed() {
    let root = temp("link");
    let target = root.join("elsewhere");
    let (bytes, _, _) = chain(&[("allow", "a", "ok")]);
    fs::write(&target, bytes).expect("target");
    symlink(&target, root.join(JTI).join("s1.jsonl")).expect("link");
    let f = findings(&root, JTI);
    assert!(f[0].text.contains("UNREADABLE:"), "{}", f[0].text);
    assert!(!f[0].text.contains("count"), "{}", f[0].text);
}

#[test]
fn no_directory_is_a_no_calls_note() {
    let root = temp("none");
    fs::remove_dir_all(root.join(JTI)).expect("rm");
    let f = findings(&root, JTI);
    assert!(f[0].text.contains("no directory for this token, count 0"));
}

#[test]
fn a_bad_jti_is_refused_before_any_path_is_built() {
    let f = findings(Path::new("/x"), "../etc");
    assert!(f[0].text.contains("UNREADABLE"), "{}", f[0].text);
}

#[test]
fn tool_names_are_ascii_and_short() {
    let t = tame(&format!("é{}", "a".repeat(300)));
    assert!(t.len() <= TOOL_MAX && t.starts_with('?'));
}

/// A fake `bbp` that records argv and answers as `body`.
fn fake_bbp(root: &Path, body: &str) -> PathBuf {
    let bin = root.join("bbp");
    let log = root.join("argv");
    fs::write(
        &bin,
        format!(
            "#!/bin/sh\necho \"$@\" >> {}\necho '{body}'\n",
            log.display()
        ),
    )
    .expect("script");
    let mut p = fs::metadata(&bin).expect("meta").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut p, 0o755);
    fs::set_permissions(&bin, p).expect("chmod");
    bin
}

fn target<'a>(bbp: &'a Path, dir: &'a Path) -> Target<'a> {
    Target {
        bbp,
        dir,
        task: "t1",
        claim: 7,
        tools: None,
        diff: None,
    }
}

#[test]
fn run_posts_each_finding_with_its_op() {
    let root = temp("post");
    let (bytes, count, head) = chain(&[("deny", "x", "rules")]);
    fs::write(root.join(JTI).join("s1.jsonl"), bytes).expect("log");
    fs::write(root.join(JTI).join("s1.head"), head_file(count, &head)).expect("head");
    let bbp = fake_bbp(&root, "{\"Posted\":9}");
    let notes = run(&root, JTI, &target(&bbp, &root));
    assert!(notes.is_empty(), "{notes:?}");
    let argv = fs::read_to_string(root.join("argv")).expect("argv");
    assert_eq!(argv.lines().count(), 2);
    assert!(argv.contains("finding --dir"));
    assert!(argv.contains("--task t1 --claim 7 --op witness-aabbccdd-s1-head"));
    assert!(argv.contains(&format!("--op witness-{JTI}-s1-deny-0")));
}

#[test]
fn anything_but_a_posted_answer_is_a_note_not_a_success() {
    let root = temp("refused");
    let (bytes, _, _) = chain(&[("allow", "x", "ok")]);
    fs::write(root.join(JTI).join("s1.jsonl"), bytes).expect("log");
    for answer in [
        "{\"Rejected\":{\"code\":\"task_ended\",\"detail\":\"\"}}",
        "\"Ok\"",
        "{\"Posted\":\"x\"}",
        "{}",
        "not json",
    ] {
        let bbp = fake_bbp(&root, answer);
        let notes = run(&root, JTI, &target(&bbp, &root));
        assert_eq!(notes.len(), 1, "{answer}");
        assert!(
            notes[0].contains("not posted") || notes[0].contains("unreadable answer"),
            "{notes:?}"
        );
    }
}

#[test]
fn a_symlinked_token_directory_is_unreadable_not_missing() {
    let root = temp("dirlink");
    fs::rename(root.join(JTI), root.join("real")).expect("mv");
    symlink(root.join("real"), root.join(JTI)).expect("link");
    let f = findings(&root, JTI);
    assert_eq!(f.len(), 1);
    assert!(f[0].text.contains("call log UNREADABLE"), "{}", f[0].text);
}

#[test]
fn a_directory_in_a_log_slot_is_unreadable() {
    let root = temp("dirslot");
    fs::create_dir(root.join(JTI).join("s1.jsonl")).expect("dir");
    let f = findings(&root, JTI);
    assert!(f[0].text.contains("UNREADABLE:"), "{}", f[0].text);
}

#[test]
fn a_log_over_the_bound_is_reported_not_read() {
    let root = temp("big");
    let big = fs::File::create(root.join(JTI).join("s1.jsonl")).expect("file");
    big.set_len(MAX_LOG_BYTES + 1).expect("sparse");
    let f = findings(&root, JTI);
    assert!(f[0].text.contains("UNREADABLE: over"), "{}", f[0].text);
}

#[test]
fn a_head_that_is_a_symlink_or_invalid_is_not_unsealed() {
    let root = temp("badhead");
    let (bytes, _, _) = chain(&[("allow", "a", "ok")]);
    fs::write(root.join(JTI).join("s1.jsonl"), bytes).expect("log");
    fs::write(root.join("elsewhere"), "{}").expect("target");
    symlink(root.join("elsewhere"), root.join(JTI).join("s1.head")).expect("link");
    let f = findings(&root, JTI);
    assert!(f[0].text.contains("UNREADABLE head file"), "{}", f[0].text);
    fs::remove_file(root.join(JTI).join("s1.head")).expect("rm");
    fs::write(root.join(JTI).join("s1.head"), "garbage").expect("head");
    let f = findings(&root, JTI);
    assert!(
        f[0].text.contains("BROKEN: head file is not valid"),
        "{}",
        f[0].text
    );
}

#[test]
fn verify_keeps_only_the_capped_denials_but_counts_all() {
    let many = vec![("deny", "t", "rules"); MAX_DENIALS * 10];
    let (b, _, _) = chain(&many);
    let log = verify(JTI, &b).expect("verifies");
    assert_eq!(
        (log.denials.len(), log.denied),
        (MAX_DENIALS, (MAX_DENIALS * 10) as u64)
    );
}

#[test]
fn an_unreadable_log_still_posts_a_finding() {
    let root = temp("postunread");
    fs::remove_dir_all(root.join(JTI)).expect("rm");
    fs::write(root.join(JTI), "a file, not a directory").expect("file");
    let bbp = fake_bbp(&root, "{\"Posted\":3}");
    assert!(run(&root, JTI, &target(&bbp, &root)).is_empty());
    let argv = fs::read_to_string(root.join("argv")).expect("argv");
    assert!(argv.contains("call log UNREADABLE"), "{argv}");
}

#[test]
fn rejected_files_still_spend_the_total_budget() {
    let root = temp("budget");
    // Each log is a refused (non-chain) file bigger than a quarter of the
    // total: three reads exhaust it, and later sessions are not read.
    for n in 0..6 {
        fs::write(root.join(JTI).join(format!("s{n}.jsonl")), vec![b'x'; 400]).expect("log");
    }
    let f = findings_within(&root, JTI, 1000, None);
    assert_eq!(f.len(), 6);
    let spent = f
        .iter()
        .filter(|f| f.text.contains("byte budget is spent"))
        .count();
    assert!(spent >= 3, "{f:?}");
    assert!(f[0].text.contains("BROKEN"), "{}", f[0].text);
}

#[test]
fn the_total_budget_is_never_passed_not_even_by_the_probe() {
    let root = temp("probe");
    for n in 0..4 {
        fs::write(root.join(JTI).join(format!("s{n}.jsonl")), vec![b'x'; 5000]).expect("log");
    }
    // 600 total, per-log limit above it: the budget is the limit, so no probe
    // byte is read and the full read is refused as unconfirmed.
    let mut budget = 600;
    let held = Held::open(&root, JTI).expect("held");
    let r = held.read("s0.jsonl", MAX_LOG_BYTES, &mut budget);
    assert!(matches!(r, Read1::Unreadable(w) if w.contains("ran out")));
    assert_eq!(budget, 0);
    // A per-file limit under the budget does probe, and pays for it.
    let mut budget = 600;
    let r = held.read("s0.jsonl", 100, &mut budget);
    assert!(matches!(r, Read1::Unreadable(w) if w.contains("over 100")));
    assert_eq!(budget, 499);
    let f = findings_within(&root, JTI, 600, None);
    assert!(
        f[1..]
            .iter()
            .all(|f| f.text.contains("byte budget is spent")),
        "{f:?}"
    );
}

#[test]
fn entries_that_are_not_utf8_count_toward_the_scan_cap() {
    use std::os::unix::ffi::OsStrExt;
    let root = temp("entries");
    let dir = root.join(JTI);
    for n in 0..=MAX_ENTRIES {
        let mut name = format!("{n}").into_bytes();
        name.push(0xff);
        fs::write(dir.join(std::ffi::OsStr::from_bytes(&name)), b"").expect("entry");
    }
    let f = findings(&root, JTI);
    assert!(f[0].text.contains("too many entries"), "{}", f[0].text);
}

fn log_root(name: &str) -> PathBuf {
    let root = temp(name);
    let (bytes, count, head) = chain(&[("deny", "x", "rules")]);
    fs::write(root.join(JTI).join("s1.jsonl"), bytes).expect("log");
    fs::write(root.join(JTI).join("s1.head"), head_file(count, &head)).expect("head");
    root
}

#[test]
fn without_call_log_nothing_is_revoked_read_or_posted() {
    let root = log_root("optout");
    let bbp = fake_bbp(&root, "{\"Posted\":1}");
    let revoked = std::cell::Cell::new(false);
    for (dir, jti) in [(None, Some(JTI)), (Some(root.as_path()), None)] {
        let notes = after_session(
            dir,
            jti,
            true,
            || {
                revoked.set(true);
                Ok(())
            },
            &target(&bbp, &root),
        );
        assert!(notes.is_empty());
    }
    assert!(!revoked.get());
    assert!(!root.join("argv").exists());
}

#[test]
fn the_token_is_revoked_before_anything_is_posted() {
    let root = log_root("order");
    let bbp = fake_bbp(&root, "{\"Posted\":1}");
    let argv = root.join("argv");
    let seen = std::cell::RefCell::new(None);
    let notes = after_session(
        Some(&root),
        Some(JTI),
        true,
        || {
            *seen.borrow_mut() = Some(argv.exists());
            Ok(())
        },
        &target(&bbp, &root),
    );
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(*seen.borrow(), Some(false), "revoked before the first post");
    assert_eq!(fs::read_to_string(&argv).expect("argv").lines().count(), 2);
}

#[test]
fn an_unconfirmed_teardown_revokes_but_reads_and_posts_nothing() {
    let root = log_root("live");
    let bbp = fake_bbp(&root, "{\"Posted\":1}");
    let revoked = std::cell::Cell::new(false);
    let notes = after_session(
        Some(&root),
        Some(JTI),
        false,
        || {
            revoked.set(true);
            Ok(())
        },
        &target(&bbp, &root),
    );
    assert!(revoked.get());
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("teardown was not confirmed"));
    assert!(!root.join("argv").exists());
}

#[test]
fn a_failing_bbp_yields_notes_and_never_panics_or_errors() {
    let root = log_root("fail");
    let bin = root.join("bbp");
    fs::write(&bin, "#!/bin/sh\necho boom >&2\nexit 3\n").expect("script");
    let mut p = fs::metadata(&bin).expect("meta").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut p, 0o755);
    fs::set_permissions(&bin, p).expect("chmod");
    let notes = after_session(
        Some(&root),
        Some(JTI),
        true,
        || Ok(()),
        &target(&bin, &root),
    );
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes.iter().all(|n| n.contains("boom")));
}

#[test]
fn a_failed_revocation_skips_every_log_read_and_post() {
    let root = log_root("norevoke");
    let bbp = fake_bbp(&root, "{\"Posted\":1}");
    let notes = after_session(
        Some(&root),
        Some(JTI),
        true,
        || Err("list not writable".to_owned()),
        &target(&bbp, &root),
    );
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("token was not revoked: list not writable"));
    assert!(!root.join("argv").exists());
}

/// A sealed one-session log with `allowed` forwarded calls and one denial.
fn sealed_root(name: &str, allowed: usize) -> PathBuf {
    let root = temp(name);
    let mut entries = vec![("allow", "t", "ok"); allowed];
    entries.push(("deny", "u", "no"));
    let (bytes, count, head) = chain(&entries);
    fs::write(root.join(JTI).join("s1.jsonl"), bytes).expect("log");
    fs::write(root.join(JTI).join("s1.head"), head_file(count, &head)).expect("head");
    root
}

fn tools_file(root: &Path, kinds: &[&str], tail: &str) -> PathBuf {
    let mut text = String::new();
    for (n, k) in kinds.iter().enumerate() {
        text.push_str(&format!("{{\"n\":{n},\"kind\":\"{k}\"}}\n"));
    }
    if tail.is_empty() {
        text.push_str(&format!("{{\"end\":true,\"records\":{}}}\n", kinds.len()));
    }
    text.push_str(tail);
    let path = root.join("acp-tools.jsonl");
    fs::write(&path, text).expect("tools");
    path
}

fn count_finding(root: &Path, reported: Option<u64>) -> Option<String> {
    findings_within(root, JTI, MAX_TOTAL_BYTES, reported)
        .into_iter()
        .find(|f| f.op.ends_with("-count"))
        .map(|f| f.text)
}

#[test]
fn fewer_acp_records_than_forwarded_calls_is_noted_with_counts_only() {
    let root = sealed_root("under", 3);
    let text = count_finding(&root, Some(1)).expect("noted");
    assert!(text.contains("forwarded 3 calls") && text.contains("reported 1 tool calls"));
    assert!(
        !text.contains("\"t\"") && !text.contains("tool t"),
        "{text}"
    );
}

#[test]
fn equal_or_more_acp_records_is_not_a_mismatch() {
    let root = sealed_root("equal", 3);
    assert!(count_finding(&root, Some(3)).is_none());
    assert!(count_finding(&root, Some(9)).is_none());
}

#[test]
fn no_capture_or_an_unsealed_log_says_nothing() {
    let root = sealed_root("nocap", 3);
    assert!(count_finding(&root, None).is_none());
    fs::remove_file(root.join(JTI).join("s1.head")).expect("rm head");
    assert!(count_finding(&root, Some(0)).is_none(), "unsealed");
}

#[test]
fn a_complete_capture_counts_and_a_damaged_one_does_not() {
    let root = temp("tools");
    let ok = tools_file(&root, &["read", "other"], "");
    assert_eq!(count_tools(&ok), Some(2));
    assert_eq!(count_tools(&tools_file(&root, &[], "")), Some(0));
    assert_eq!(
        count_tools(&tools_file(&root, &["read"], "{\"n\":1")),
        None,
        "torn"
    );
    assert_eq!(
        count_tools(&tools_file(&root, &["read"], "{\"n\":5,\"kind\":\"x\"}\n")),
        None,
        "gap"
    );
    assert_eq!(
        count_tools(&tools_file(&root, &["read"], "{\"n\":1}\n")),
        None,
        "no kind"
    );
    assert_eq!(count_tools(&root.join("missing.jsonl")), None);
    let unsealed = root.join("unsealed.jsonl");
    fs::write(&unsealed, "{\"n\":0,\"kind\":\"read\"}\n").expect("unsealed");
    assert_eq!(
        count_tools(&unsealed),
        None,
        "a clean prefix is not complete"
    );
    let short = root.join("short.jsonl");
    fs::write(
        &short,
        "{\"n\":0,\"kind\":\"read\"}\n{\"end\":true,\"records\":2}\n",
    )
    .expect("short");
    assert_eq!(count_tools(&short), None, "seal count mismatch");
    let link = root.join("link.jsonl");
    symlink(&ok, &link).expect("symlink");
    assert_eq!(count_tools(&link), None, "symlink refused");
}

#[test]
fn run_posts_the_count_note_from_the_captured_file() {
    let root = sealed_root("runcount", 3);
    let tools = tools_file(&root, &["other"], "");
    let bbp = fake_bbp(&root, "{\"Posted\":1}");
    let mut to = target(&bbp, &root);
    to.tools = Some(&tools);
    assert!(run(&root, JTI, &to).is_empty());
    let argv = fs::read_to_string(root.join("argv")).expect("argv");
    assert!(argv.contains("ACP under-reported"), "{argv}");
}

#[test]
fn the_diff_digest_is_posted_as_a_note_and_only_when_well_formed() {
    let hex = "a".repeat(64);
    let f = diff_note(JTI, Some((&hex, 42)));
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].op, format!("witness-{JTI}-diff"));
    assert_eq!(
        f[0].text,
        format!("witness: candidate diff sha256 {hex}, 42 bytes")
    );
    assert!(
        diff_note(JTI, None).is_empty(),
        "no candidate: nothing posted"
    );
    for bad in [
        "",
        "A".repeat(64).as_str(),
        "g".repeat(64).as_str(),
        "a".repeat(63).as_str(),
    ] {
        assert!(
            diff_note(JTI, Some((bad, 1))).is_empty(),
            "malformed digest refused: {bad}"
        );
    }
    assert!(
        diff_note("../x", Some((&hex, 1))).is_empty(),
        "bad token id refused"
    );
}

#[test]
fn run_posts_the_diff_digest_with_the_call_log_notes() {
    let root = sealed_root("rundiff", 3);
    let bbp = fake_bbp(&root, "{\"Posted\":1}");
    let mut to = target(&bbp, &root);
    let hex = "b".repeat(64);
    to.diff = Some((&hex, 7));
    assert!(run(&root, JTI, &to).is_empty());
    let argv = fs::read_to_string(root.join("argv")).expect("argv");
    assert!(
        argv.contains(&format!("candidate diff sha256 {hex}, 7 bytes")),
        "{argv}"
    );
}
