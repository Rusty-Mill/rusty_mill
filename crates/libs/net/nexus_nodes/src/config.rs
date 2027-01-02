//! The host names an OpenSSH client config gives: every `Host` pattern
//! without a wildcard, in file order, `Include`d files too. What a name means
//! is left to `ssh -G` ([`crate::Resolved`]).

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::{Error, Target};

/// How deep `Include`s may nest: OpenSSH's own limit (`READCONF_MAX_DEPTH`).
const INCLUDE_DEPTH: u8 = 16;

/// The hosts `config` names, each once. `home` is what `~` stands for, and
/// relative `Include`s are read from its `.ssh`, as `ssh` does. A missing
/// file names nothing; one that can't be read is an error. A name that
/// [`Target`] refuses is left out, since `ssh NAME` could not reach it.
pub fn hosts(config: &Path, home: &Path) -> Result<Vec<Target>, Error> {
    let mut found = Found::default();
    read(config, home, 0, &mut found)?;
    Ok(found.hosts)
}

#[derive(Default)]
struct Found {
    hosts: Vec<Target>,
    seen: HashSet<Target>,
}

impl Found {
    /// `ssh` minds case here: `Box` and `box` are two hosts.
    fn add(&mut self, pattern: &str) {
        if pattern.contains(['*', '?']) || pattern.starts_with('!') {
            return;
        }
        let Ok(target) = Target::new(pattern) else {
            return;
        };
        if self.seen.insert(target.clone()) {
            self.hosts.push(target);
        }
    }
}

fn read(file: &Path, home: &Path, depth: u8, found: &mut Found) -> Result<(), Error> {
    if depth > INCLUDE_DEPTH {
        return Err(Error::Config(format!(
            "{}: Includes nest too deep",
            file.display()
        )));
    }
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error::Config(format!("{}: {e}", file.display()))),
    };
    for line in text.lines() {
        let (key, value) = split_key(line);
        let include = key.eq_ignore_ascii_case("include");
        if !include && !key.eq_ignore_ascii_case("host") {
            continue;
        }
        let words = words(value).ok_or_else(|| {
            Error::Config(format!(
                "{}: a quote is left open in a {key} line",
                file.display()
            ))
        })?;
        if !include {
            words.iter().for_each(|word| found.add(word));
            continue;
        }
        for word in words {
            for file in included(&word, home)? {
                read(&file, home, depth + 1, found)?;
            }
        }
    }
    Ok(())
}

/// `Key value`, `Key=value` and `Key = value`, all of which `ssh` takes.
fn split_key(line: &str) -> (&str, &str) {
    let line = line.trim();
    line.split_once(|c: char| c == '=' || c.is_whitespace())
        .map_or((line, ""), |(key, value)| {
            (
                key,
                value.trim_start_matches(|c: char| c == '=' || c.is_whitespace()),
            )
        })
}

/// The words of a value, split as OpenSSH's `argv_split` does: single or
/// double quotes hold a word together, `\\` takes the meaning from a quote, a
/// backslash or an unquoted space, and a word that starts with `#` begins a
/// comment. `None` if a quote is left open, which `ssh` refuses.
fn words(value: &str) -> Option<Vec<String>> {
    let (mut words, mut word) = (Vec::new(), None::<String>);
    let mut quote = None;
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        let blank = quote.is_none() && c.is_whitespace();
        if blank {
            words.extend(word.take());
            continue;
        }
        if c == '#' && word.is_none() {
            break;
        }
        let word = word.get_or_insert_default();
        match c {
            '\\' => {
                let bare = quote.is_none();
                let escaped =
                    chars.next_if(|n| matches!(n, '\'' | '"' | '\\') || (bare && *n == ' '));
                word.push(escaped.unwrap_or(c));
            }
            '\'' | '"' if quote.is_none() => quote = Some(c),
            c if quote == Some(c) => quote = None,
            c => word.push(c),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// The files `Include word` reads, sorted. `*` and `?` match in any part of
/// the path; a `[` set or another user's `~name` is an error, not a guess.
fn included(word: &str, home: &Path) -> Result<Vec<PathBuf>, Error> {
    let in_home = word.strip_prefix("~/").or_else(|| word.strip_prefix("~\\"));
    if word.contains('[') || (word.starts_with('~') && in_home.is_none()) {
        return Err(Error::Config(format!("can't follow `Include {word}`")));
    }
    // `join` keeps an absolute `word` as it is.
    let pattern = in_home.map_or_else(|| home.join(".ssh").join(word), |rest| home.join(rest));
    let mut paths = vec![PathBuf::new()];
    for part in pattern.components() {
        let name = part.as_os_str().to_string_lossy();
        if !name.contains(['*', '?']) {
            paths.iter_mut().for_each(|path| path.push(part));
            continue;
        }
        let mut next = Vec::new();
        for dir in &paths {
            next.extend(matching(dir, &name)?);
        }
        paths = next;
    }
    paths.sort();
    Ok(paths)
}

/// The entries of `dir` that match `pattern`; hidden ones only if it starts
/// with a dot. A `dir` that isn't a directory has none.
fn matching(dir: &Path, pattern: &str) -> Result<Vec<PathBuf>, Error> {
    let failed = |e: io::Error| Error::Config(format!("{}: {e}", dir.display()));
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(Vec::new());
        }
        Err(e) => return Err(failed(e)),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if (pattern.starts_with('.') || !name.starts_with('.')) && glob(pattern, &name) {
            paths.push(entry.path());
        }
    }
    Ok(paths)
}

/// Whether `name` matches `pattern`: `*` is any run, `?` any one character.
fn glob(pattern: &str, name: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    // `reach[j]`: the pattern so far matches the first `j` characters.
    let mut reach = vec![false; name.len() + 1];
    reach[0] = true;
    for p in pattern.chars() {
        if p == '*' {
            for j in 1..reach.len() {
                reach[j] |= reach[j - 1];
            }
            continue;
        }
        for j in (1..reach.len()).rev() {
            reach[j] = reach[j - 1] && (p == '?' || p == name[j - 1]);
        }
        reach[0] = false;
    }
    reach[name.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home of its own, removed on drop.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("nexus-nodes-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join(".ssh/conf.d")).expect("home");
            Self(dir)
        }

        fn file(&self, name: &str, text: &str) -> &Self {
            std::fs::write(self.0.join(".ssh").join(name), text).expect("write");
            self
        }

        fn hosts(&self) -> Result<Vec<String>, Error> {
            let hosts = hosts(&self.0.join(".ssh/config"), &self.0)?;
            Ok(hosts.iter().map(Target::to_string).collect())
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn hosts_are_listed_once_in_file_order_without_patterns() {
        let home = Home::new("order");
        home.file(
            "config",
            "# Host no\nHost web db # old\n  HostName 10.0.0.1\nHost=nas\nhost = \"pi\"\n\
             Host *.lan !web -oops\nHost WEB web *\nMatch host gone\n",
        );
        assert_eq!(
            home.hosts(),
            Ok(vec![
                "web".into(),
                "db".into(),
                "nas".into(),
                "pi".into(),
                "WEB".into()
            ])
        );
    }

    #[test]
    fn includes_are_followed_relative_to_ssh_and_home() {
        let home = Home::new("include");
        home.file(
            "config",
            "Include conf.d/*.conf ~/.ssh/more missing\nHost last\n",
        )
        .file("conf.d/b.conf", "Host b\n")
        .file("conf.d/a.conf", "Host a\n")
        .file("conf.d/.hidden.conf", "Host hidden\n")
        .file("conf.d/note.txt", "Host note\n")
        .file("more", "Host more\n");
        let expected: Vec<String> = ["a", "b", "more", "last"].map(String::from).into();
        assert_eq!(home.hosts(), Ok(expected));
    }

    #[test]
    fn a_missing_config_names_nothing() {
        assert_eq!(Home::new("missing").hosts(), Ok(Vec::new()));
    }

    #[test]
    fn an_include_loop_and_an_unsupported_pattern_are_errors() {
        let home = Home::new("loop");
        home.file("config", "Include config\n");
        assert!(matches!(home.hosts(), Err(Error::Config(e)) if e.contains("too deep")));
        home.file("config", "Include [ab].conf\n");
        assert!(matches!(home.hosts(), Err(Error::Config(e)) if e.contains("can't follow")));
    }

    #[test]
    fn words_split_as_openssh_splits_them() {
        for (value, want) in [
            (
                r#"'box' "two words" a"b c"d"#,
                vec!["box", "two words", "ab cd"],
            ),
            (
                r#"my\ conf 'it"s' "it's" \"q"#,
                vec!["my conf", "it\"s", "it's", "\"q"],
            ),
            (
                r"conf.d\hosts a\\b 'a\ b'",
                vec![r"conf.d\hosts", r"a\b", r"a\ b"],
            ),
            ("a#b '#c' # d", vec!["a#b", "#c"]),
            ("'' ", vec![""]),
        ] {
            let want: Vec<String> = want.into_iter().map(String::from).collect();
            assert_eq!(words(value), Some(want), "{value}");
        }
        assert_eq!(words("'open"), None);
    }

    #[test]
    fn a_quoted_include_is_followed_and_an_open_quote_is_an_error() {
        let home = Home::new("quotes");
        home.file("config", "Include 'conf.d/my hosts'\nHost 'box'\n")
            .file("conf.d/my hosts", "Host inner\n");
        assert_eq!(home.hosts(), Ok(vec!["inner".into(), "box".into()]));
        home.file("config", "Host 'box\n");
        assert!(matches!(home.hosts(), Err(Error::Config(e)) if e.contains("quote")));
    }

    #[test]
    fn globs_match_runs_and_single_characters() {
        for (pattern, name, want) in [
            ("*", "", true),
            ("*.conf", "a.conf", true),
            ("*.conf", "a.config", false),
            ("a?c*", "abcdef", true),
            ("a?c", "ac", false),
            ("*a*b", "xaxxb", true),
        ] {
            assert_eq!(glob(pattern, name), want, "{pattern} {name}");
        }
    }
}
