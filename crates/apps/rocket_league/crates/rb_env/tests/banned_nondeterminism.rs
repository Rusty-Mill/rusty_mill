//! RB-SIM-001-FR-008: the sim crates contain no banned nondeterminism source.
//!
//! A line scan over `src/` of `rb_domain`, `rb_physics_bullet` and `rb_env` (std only, no
//! dependency). Clippy cannot express `HashMap` iteration, so one scanner covers the whole list.
//! Lookups (`get`, `entry`, `insert`) on a hash map are fine; iterating one is not, unless the
//! order is erased and the line says so: `// fr008-allow: <reason>` on that line or the one above.
//! Comment-only lines are skipped. Limits: tokens inside string literals or block comments are
//! not distinguished, and a hash container is tracked by the name it is declared with.

#![allow(clippy::expect_used)] // test code: a failed read should abort loudly

use std::path::{Path, PathBuf};

const SIM_CRATES: [&str; 3] = ["rb_domain", "rb_physics_bullet", "rb_env"];
const ALLOW: &str = "fr008-allow:";

/// Whole-word tokens that are banned wherever they appear.
const BANNED: [(&str, &str); 17] = [
    ("Instant", "wall clock"),
    ("SystemTime", "wall clock"),
    ("thread::spawn", "threads"),
    ("thread::scope", "threads"),
    ("rayon", "threads"),
    ("thread_rng", "unseeded randomness"),
    ("RandomState", "unseeded randomness"),
    ("from_entropy", "unseeded randomness"),
    ("getrandom", "unseeded randomness"),
    ("OsRng", "unseeded randomness"),
    ("rand::random", "unseeded randomness"),
    ("mul_add", "f32::mul_add (fused multiply-add)"),
    ("static mut", "static mut"),
    ("env::var", "environment variable"),
    ("env::vars", "environment variable"),
    ("env::var_os", "environment variable"),
    ("env::vars_os", "environment variable"),
];

const ITER_METHODS: [&str; 9] = [
    "iter",
    "iter_mut",
    "keys",
    "values",
    "values_mut",
    "drain",
    "into_iter",
    "into_keys",
    "into_values",
];

#[derive(Debug, PartialEq)]
struct Violation {
    line: usize,
    why: String,
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Byte offsets where `word` occurs as a whole word (not inside a longer identifier).
fn word_hits<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).map(|(i, _)| i).filter(move |&i| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
    })
}

fn code_of(line: &str) -> &str {
    line.split("//").next().unwrap_or("")
}

/// Names declared with a `HashMap`/`HashSet` type or constructor on this line:
/// `name: ...HashMap<..>` and `let [mut] name = HashSet::new()`.
fn hash_names(code: &str) -> Vec<String> {
    let mut names = Vec::new();
    let Some(at) = ["HashMap", "HashSet"]
        .iter()
        .filter_map(|t| code.find(t))
        .min()
    else {
        return names;
    };
    // Drop a path prefix such as `std::collections::` so the declared name is found.
    let mut head = code[..at].trim_end();
    while let Some(path) = head.strip_suffix("::") {
        head = path.trim_end_matches(is_ident).trim_end();
    }
    let head = head
        .strip_suffix('=')
        .or_else(|| head.strip_suffix(':'))
        .map(str::trim_end);
    let decl = head.map(|h| h.trim_end_matches(|c: char| !is_ident(c) && c != '&'));
    let candidate = decl
        .unwrap_or("")
        .rsplit(|c: char| !is_ident(c))
        .next()
        .unwrap_or("");
    if !candidate.is_empty() && candidate != "mut" {
        names.push(candidate.to_string());
    }
    names
}

fn scan(source: &str) -> Vec<Violation> {
    let lines: Vec<&str> = source.lines().collect();
    let mut hash: Vec<String> = Vec::new();
    for l in &lines {
        for n in hash_names(code_of(l)) {
            if !hash.contains(&n) {
                hash.push(n);
            }
        }
    }
    let allowed = |i: usize| {
        lines[i].contains(ALLOW)
            || (i > 0
                && lines[i - 1].trim_start().starts_with("//")
                && lines[i - 1].contains(ALLOW))
    };
    let mut out = Vec::new();
    for (i, raw) in lines.iter().enumerate() {
        let code = code_of(raw);
        if code.trim().is_empty() || allowed(i) {
            continue;
        }
        let mut why = Vec::new();
        for (tok, what) in BANNED {
            if word_hits(code, tok).next().is_some() {
                why.push(format!("`{tok}`: {what}"));
            }
        }
        for name in &hash {
            let iterated = ITER_METHODS.iter().any(|m| {
                word_hits(code, name).any(|p| {
                    let rest = &code[p + name.len()..];
                    rest.strip_prefix('.')
                        .is_some_and(|r| r.strip_prefix(m).is_some_and(|r| r.starts_with('(')))
                })
            });
            let looped = code.contains("for ")
                && code.split(" in ").nth(1).is_some_and(|tail| {
                    let tail = tail
                        .trim_start()
                        .trim_start_matches('&')
                        .trim_start_matches("mut ");
                    let path: String = tail
                        .chars()
                        .take_while(|&c| is_ident(c) || c == '.')
                        .collect();
                    let rest = &tail[path.len()..];
                    path.rsplit('.').next() == Some(name.as_str()) && !rest.starts_with('(')
                });
            if iterated || looped {
                why.push(format!(
                    "iteration over hash container `{name}` (order can reach state)"
                ));
            }
        }
        out.extend(why.into_iter().map(|why| Violation { line: i + 1, why }));
    }
    out
}

fn rs_files(dir: &Path, into: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("read src dir")
        .map(|e| e.expect("dir entry").path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rs_files(&p, into);
        } else if p.extension().is_some_and(|e| e == "rs") {
            into.push(p);
        }
    }
}

#[test]
fn sim_crates_contain_no_banned_nondeterminism_source() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut report = Vec::new();
    for name in SIM_CRATES {
        let mut files = Vec::new();
        rs_files(&crates.join(name).join("src"), &mut files);
        assert!(
            !files.is_empty(),
            "no sources found for {name}: the scan would pass vacuously"
        );
        for f in files {
            let source = std::fs::read_to_string(&f).expect("read source");
            for v in scan(&source) {
                report.push(format!(
                    "{}:{}: {}",
                    f.strip_prefix(&crates).unwrap_or(&f).display(),
                    v.line,
                    v.why
                ));
            }
        }
    }
    assert!(
        report.is_empty(),
        "RB-SIM-001-FR-008 violations (fix, or annotate `// {ALLOW} <reason>` if the order is erased):\n{}",
        report.join("\n")
    );
}

#[cfg(test)]
mod fixtures {
    use super::*;

    fn whys(src: &str) -> Vec<String> {
        scan(src)
            .into_iter()
            .map(|v| format!("{}:{}", v.line, v.why))
            .collect()
    }

    #[test]
    fn each_banned_token_is_caught_with_its_line() {
        for (tok, _) in BANNED {
            let src = format!("fn a() {{}}\nlet x = {tok}();\n");
            let got = scan(&src);
            assert_eq!(got.len(), 1, "{tok}: {got:?}");
            assert_eq!(got[0].line, 2, "{tok}");
        }
    }

    #[test]
    fn hash_map_iteration_is_caught_in_every_form() {
        let src = "struct S { cells: HashMap<u32, u32> }\n\
                   fn f(s: &S) { for (k, v) in &s.cells {} }\n\
                   fn g(s: &S) { let _ = s.cells.values().sum::<u32>(); }\n\
                   fn h() { let mut seen = HashSet::new(); seen.insert(1); for x in seen {} }\n";
        let got = scan(src);
        let lines: Vec<usize> = got.iter().map(|v| v.line).collect();
        assert_eq!(lines, vec![2, 3, 4], "{got:?}");
    }

    #[test]
    fn qualified_paths_are_covered() {
        let src = "let cache = std::collections::HashMap::new();\n\
                   for (k, v) in cache.iter() {}\n\
                   let all = std::env::vars_os();\n\
                   let set: std::collections::HashSet<u8> = Default::default();\n\
                   let _ = set.into_iter();\n";
        let lines: Vec<usize> = scan(src).iter().map(|v| v.line).collect();
        assert_eq!(lines, vec![2, 3, 5]);
    }

    #[test]
    fn qualified_lookups_still_pass() {
        let src = "let mut cache = std::collections::HashMap::new();\n\
                   cache.insert(1, 2); let _ = cache.get(&1);\n";
        assert!(scan(src).is_empty());
    }

    #[test]
    fn lookups_comments_and_longer_identifiers_pass() {
        let src = "let mut cells: HashMap<u32, u32> = HashMap::new();\n\
                   cells.insert(1, 2); let _ = cells.get(&1); cells.entry(3).or_insert(4);\n\
                   // Instant and cells.iter() in a comment\n\
                   let instantiate = 1; let more_cells = vec![1]; more_cells.iter();\n";
        assert_eq!(whys(src), Vec::<String>::new());
    }

    #[test]
    fn allow_marker_with_reason_clears_the_line_or_the_next() {
        let same = "let c: HashMap<u8, u8> = HashMap::new();\nlet v: Vec<_> = c.iter().collect(); // fr008-allow: sorted below\n";
        let above = "let c: HashMap<u8, u8> = HashMap::new();\n// fr008-allow: sorted below\nlet v: Vec<_> = c.iter().collect();\n";
        assert!(scan(same).is_empty() && scan(above).is_empty());
        let none =
            "let c: HashMap<u8, u8> = HashMap::new();\nlet v: Vec<_> = c.iter().collect();\n";
        assert_eq!(scan(none).len(), 1);
    }
}
