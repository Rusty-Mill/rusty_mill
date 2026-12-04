//! `do` and `config`: actions and key bindings from the config file (see
//! [`rusty_mux_script`]). The file is read by each command, so an edit
//! takes effect at once here; only the server's `server` section waits
//! for `reload-config`.

use std::path::{Path, PathBuf};

use rusty_json::{Map, Value};
use rusty_mux_script::hosts::{Address, Host};
use rusty_mux_script::{Action, Call, Config, Rule, Run};

/// The config file, as [`rusty_mux_script::default_path`] finds it.
pub(crate) fn default_path() -> Option<PathBuf> {
    rusty_mux_script::default_path(|name| std::env::var_os(name))
}

/// The overlay file beside the config file `config` (C59).
pub(crate) fn overlay_path(config: Option<&Path>) -> Option<PathBuf> {
    rusty_mux_script::overlay::path(|name| std::env::var_os(name), config)
}

/// The text of `path`; empty when it is not there.
fn read_or_empty(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The overlay's text for the config at `config`; empty when there is none.
pub(crate) fn read_overlay(config: Option<&Path>) -> Result<String, String> {
    overlay_path(config).map_or(Ok(String::new()), |p| read_or_empty(&p))
}

/// The checked config at `path` with its overlay laid over it. A missing
/// config file is an error unless an overlay supplies the config.
pub(crate) fn load_layered(path: Option<&Path>) -> Result<Config, String> {
    let file = path.ok_or("no config file: set RUSTY_MUX_CONFIG")?;
    let overlay = read_overlay(path)?;
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !overlay.trim().is_empty() => {
            String::new()
        }
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let merged = rusty_mux_script::overlay::merge(&text, &overlay)?;
    check(file, &merged)
}

/// The checked config at `path` alone; the error names the file and lists
/// every problem, one per line.
pub(crate) fn load(path: Option<&Path>) -> Result<Config, String> {
    let path = path.ok_or("no config file: set RUSTY_MUX_CONFIG")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    check(path, &text)
}

fn check(path: &Path, text: &str) -> Result<Config, String> {
    rusty_mux_script::parse(text).map_err(|problems| {
        let lines: Vec<String> = problems
            .iter()
            .map(|p| format!("{}: {p}", path.display()))
            .collect();
        lines.join("\n")
    })
}

/// The command line that runs `calls` in order on one connection.
pub(crate) fn chain(calls: &[Call]) -> Vec<String> {
    let requests: Vec<Vec<String>> = calls
        .iter()
        .map(|call| {
            std::iter::once(call.method.to_owned())
                .chain(
                    call.params
                        .iter()
                        .map(|(name, value)| format!("--{name}={value}")),
                )
                .collect()
        })
        .collect();
    requests.join(&"+".to_owned())
}

/// What `config check` prints for a valid config; declared hosts and the
/// home are named only when there are some.
pub(crate) fn summary(config: &Config) -> String {
    let mut line = format!(
        "ok: {} actions, {} bindings, {} rules",
        config.actions.len(),
        config.binds.len(),
        config.rules.len()
    );
    let declared = &config.declared;
    if !declared.hosts.is_empty() {
        line.push_str(&format!(", {} hosts", declared.hosts.len()));
    }
    if let Some(home) = &declared.home {
        line.push_str(&format!(", home `{home}`"));
    }
    line
}

/// One line per action, then per binding, then per rule, then per
/// declared host and the home, or a JSON object of each.
pub(crate) fn list(config: &Config, json: bool) -> String {
    let actions = config.actions.iter().map(|a| action_line(a, json));
    let binds = config.binds.iter().map(|b| {
        let args: Vec<String> = b.args.iter().map(|(k, v)| format!("--{k}={v}")).collect();
        match json {
            true => object([
                ("bind", b.keys.as_str().into()),
                ("table", b.table.as_str().into()),
                ("action", b.action.as_str().into()),
                ("args", pairs(&b.args)),
            ]),
            false => format!(
                "bind   {:<16} {} {}",
                if b.table == rusty_mux_script::ROOT {
                    b.keys.clone()
                } else {
                    format!("{} @{}", b.keys, b.table)
                },
                b.action,
                args.join(" ")
            )
            .trim_end()
            .to_owned(),
        }
    });
    let rules = config.rules.iter().map(|r| rule_line(r, json));
    let hosts = config.declared.hosts.iter().map(|h| host_line(h, json));
    let home = config.declared.home.iter().map(|name| match json {
        true => object([("home", name.as_str().into())]),
        false => format!("home   {name}"),
    });
    actions
        .chain(binds)
        .chain(rules)
        .chain(hosts)
        .chain(home)
        .collect::<Vec<_>>()
        .join("\n")
}

fn host_line(host: &Host, json: bool) -> String {
    if json {
        let addresses = host.addresses.iter().map(Address::to_value).collect();
        return object([
            ("host", host.name.as_str().into()),
            ("addresses", Value::Array(addresses)),
        ]);
    }
    let addresses: Vec<String> = host.addresses.iter().map(Address::describe).collect();
    format!("host   {:<16} {}", host.name, addresses.join("  "))
}

fn rule_line(rule: &Rule, json: bool) -> String {
    let (name, args): (&str, Vec<(String, String)>) = match &rule.run {
        Run::Action { name, args } => (name, args.clone()),
        Run::Request(call) => (
            call.method,
            call.params
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        ),
    };
    if json {
        return object([
            ("on", rule.event.into()),
            ("action", name.into()),
            ("args", pairs(&args)),
        ]);
    }
    let flags: Vec<String> = args.iter().map(|(k, v)| format!("--{k}={v}")).collect();
    format!("on     {:<16} {name} {}", rule.event, flags.join(" "))
        .trim_end()
        .to_owned()
}

fn action_line(action: &Action, json: bool) -> String {
    let title = action.title.as_deref().unwrap_or("");
    if json {
        let args = action.args.iter().map(|a| a.as_str().into()).collect();
        return object([
            ("action", action.name.as_str().into()),
            ("title", title.into()),
            ("args", Value::Array(args)),
        ]);
    }
    let args: Vec<String> = action.args.iter().map(|a| format!("--{a}")).collect();
    format!("action {:<16} {} {}", action.name, args.join(" "), title)
        .trim_end()
        .to_owned()
}

fn pairs(args: &[(String, String)]) -> Value {
    let mut map = Map::new();
    for (key, value) in args {
        map.insert(key.clone(), value.as_str().into());
    }
    Value::Object(map)
}

fn object<'a>(fields: impl IntoIterator<Item = (&'a str, Value)>) -> String {
    let mut map = Map::new();
    for (key, value) in fields {
        map.insert(key.into(), value);
    }
    Value::Object(map).to_json_string()
}

/// Where each overlay key shows in `config list`: one line per key.
pub(crate) fn overlay_lines(keys: &[String], json: bool) -> String {
    let line = |k: &String| match json {
        true => object([("overlay", k.as_str().into())]),
        false => format!("overlay {k}"),
    };
    keys.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Whether `a` and `b` are one file: the same path, or the same file by
/// canonical path (links and `..`) when both exist.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// `text` as the file `path`, whole or not at all: written to a temporary
/// file of its own (exclusive, so concurrent writers never share one),
/// then renamed over it. Two writers race to last-wins, never to a mix.
fn publish(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}.{n}.tmp", std::process::id()));
    // Only a file this call created is ever removed: a failed open means
    // the name was someone else's.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        // Best effort: the error being returned is the one that matters.
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Writes the overlay `text` beside the config: whole or not at all, and
/// only after the config it makes checks. The user's own file is never
/// opened for writing.
pub(crate) fn write_overlay(config: Option<&Path>, text: &str) -> Result<(), String> {
    let file = config.ok_or("no config file: set RUSTY_MUX_CONFIG")?;
    let path = overlay_path(config).ok_or("no overlay file")?;
    let base = read_or_empty(file)?;
    let limit = rusty_mux_script::overlay::MAX_BYTES;
    if text.len() as u64 > limit {
        return Err(format!(
            "{}: the overlay would be {} bytes, over the {limit} the server reads; nothing was written",
            path.display(),
            text.len()
        ));
    }
    let merged = rusty_mux_script::overlay::merge(&base, text)?;
    check(file, &merged)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if same_file(file, &path) {
        return Err(format!(
            "{}: the overlay is the config file; set RUSTY_MUX_OVERLAY to another file",
            path.display()
        ));
    }
    publish(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"{
      "actions": [{"name": "scratch", "title": "Scratch", "args": ["name"], "run": [
        {"call": "create-window", "args": {"name": "${name}"}},
        {"call": "input", "args": {"data": "a + b=c"}}
      ]}],
      "binds": [{"keys": "ctrl+b>c", "action": "scratch", "args": {"name": "x"}}],
      "on": [{"event": "pwd-changed", "action": "scratch", "args": {"name": "${pwd}"}}]
    }"#;

    #[test]
    fn a_chain_joins_requests_with_plus() {
        let config = rusty_mux_script::parse(CONFIG).expect("valid");
        let calls = config.actions[0]
            .expand(&[("name".into(), "logs".into())])
            .expect("expands");
        assert_eq!(
            chain(&calls),
            [
                "create-window",
                "--name=logs",
                "+",
                "input",
                "--data=a + b=c"
            ]
        );
    }

    #[test]
    fn listing_shows_actions_then_bindings() {
        let config = rusty_mux_script::parse(CONFIG).expect("valid");
        assert_eq!(
            list(&config, false),
            "action scratch          --name Scratch\n\
             bind   ctrl+b>c         scratch --name=x\n\
             on     pwd-changed      scratch --name=${pwd}"
        );
        let json: Vec<Value> = list(&config, true)
            .lines()
            .map(|l| Value::from_json_str(l).expect("JSON"))
            .collect();
        assert_eq!(
            json[0].get("action").and_then(Value::as_str),
            Some("scratch")
        );
        assert_eq!(
            json[1]
                .get("args")
                .and_then(|a| a.get("name"))
                .and_then(Value::as_str),
            Some("x")
        );
        assert_eq!(
            json[2].get("on").and_then(Value::as_str),
            Some("pwd-changed")
        );
        assert_eq!(summary(&config), "ok: 1 actions, 1 bindings, 1 rules");
    }

    #[test]
    fn loading_names_the_file_in_every_problem() {
        let dir = std::env::temp_dir().join(format!("rusty-mux-ctl-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"actions": [{"name": "x"}], "extra": 1}"#).expect("write");
        let problems = load(Some(&path)).expect_err("invalid");
        assert_eq!(problems.lines().count(), 2, "{problems}");
        assert!(
            problems
                .lines()
                .all(|l| l.starts_with(&path.display().to_string()))
        );
        assert!(load(Some(&dir.join("absent.json"))).is_err());
        assert_eq!(
            load(None),
            Err("no config file: set RUSTY_MUX_CONFIG".into())
        );
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn declared_hosts_and_the_home_are_listed() {
        let config = rusty_mux_script::parse(
            r#"{"hosts": [{"name": "box", "addresses": [{"socket": "/b.sock"}]}], "home": "box"}"#,
        )
        .expect("valid");
        assert_eq!(
            list(&config, false),
            "host   box              socket /b.sock\nhome   box"
        );
        let json = list(&config, true);
        assert!(json.contains("\"host\":\"box\""), "{json}");
        assert!(json.ends_with("{\"home\":\"box\"}"), "{json}");
        assert_eq!(
            summary(&config),
            "ok: 0 actions, 0 bindings, 0 rules, 1 hosts, home `box`"
        );
    }

    #[test]
    fn an_overlay_is_laid_over_the_file_and_never_written_into_it() {
        let dir =
            std::env::temp_dir().join(format!("rusty-mux-ctl-overlay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.json");
        std::fs::write(&file, CONFIG).unwrap();
        let path = Some(file.as_path());
        let before = std::fs::read_to_string(&file).unwrap();

        let one = rusty_mux_script::overlay::set("", "home", "\"lap\"").unwrap();
        // `home` names a host the hosts file need not have: parse accepts it.
        write_overlay(path, &one).unwrap();
        assert_eq!(
            load_layered(path).unwrap().declared.home.as_deref(),
            Some("lap")
        );
        assert_eq!(load(path).unwrap().declared.home, None);
        assert_eq!(overlay_lines(&["home".into()], false), "overlay home");

        // A value that breaks the config is refused and nothing is written.
        let bad = rusty_mux_script::overlay::set(&one, "binds", "[1]").unwrap();
        assert!(write_overlay(path, &bad).is_err());
        assert_eq!(read_overlay(path).unwrap(), one);

        // Reset goes back to the file; the file never changed.
        write_overlay(path, &rusty_mux_script::overlay::reset(&one, None).unwrap()).unwrap();
        assert_eq!(load_layered(path).unwrap().declared.home, None);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_overlay_that_is_the_config_file_is_refused_and_nothing_is_lost() {
        let dir = std::env::temp_dir().join(format!("rusty-mux-alias-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A config file that is itself called overlay.json.
        let file = dir.join("overlay.json");
        std::fs::write(&file, CONFIG).unwrap();
        let err = write_overlay(Some(&file), "{}").unwrap_err();
        assert!(err.contains("is the config file"), "{err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), CONFIG);
        // No stray temporary file either.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_overlay_over_the_server_limit_is_refused_and_the_old_one_kept() {
        let dir = std::env::temp_dir().join(format!("rusty-mux-limit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.json");
        std::fs::write(&file, CONFIG).unwrap();
        let path = Some(file.as_path());
        let small = rusty_mux_script::overlay::set("", "home", "\"lap\"").unwrap();
        write_overlay(path, &small).unwrap();
        let before = std::fs::read(dir.join("overlay.json")).unwrap();

        // A valid config, but its overlay is a byte too many for the reader.
        let limit = rusty_mux_script::overlay::MAX_BYTES as usize;
        let pad = "x".repeat(limit);
        let huge = rusty_mux_script::overlay::set("", "home", &format!("\"{pad}\"")).unwrap();
        assert!(huge.len() > limit);
        let err = write_overlay(path, &huge).unwrap_err();
        assert!(err.contains("over the"), "{err}");
        assert_eq!(std::fs::read(dir.join("overlay.json")).unwrap(), before);
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            2,
            "no temp file left"
        );

        // The limit counts UTF-8 bytes, not characters.
        let wide = "é".repeat(limit / 2);
        let multibyte = format!("{{\"home\":\"{wide}\"}}");
        assert!(multibyte.chars().count() < limit && multibyte.len() > limit);
        assert!(write_overlay(path, &multibyte).is_err());
        assert_eq!(std::fs::read(dir.join("overlay.json")).unwrap(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn publishing_never_removes_a_file_it_did_not_create() {
        let dir = std::env::temp_dir().join(format!("rusty-mux-owned-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("overlay.json");
        // The name its first temporary file would get already exists.
        let squatter = dir.join(format!("overlay.json.{}.0.tmp", std::process::id()));
        std::fs::write(&squatter, "keep").unwrap();
        // The counter is shared by the process; make every plausible name taken.
        for n in 0..64 {
            let p = dir.join(format!("overlay.json.{}.{n}.tmp", std::process::id()));
            std::fs::write(p, "keep").unwrap();
        }
        let _ = publish(&path, "{}");
        for n in 0..64 {
            let p = dir.join(format!("overlay.json.{}.{n}.tmp", std::process::id()));
            if p.exists() {
                assert_eq!(std::fs::read_to_string(p).unwrap(), "keep");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn publishing_leaves_no_temporary_file_behind() {
        let dir = std::env::temp_dir().join(format!("rusty-mux-publish-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("overlay.json");
        publish(&path, "{\"a\":1}").unwrap();
        publish(&path, "{\"a\":2}").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":2}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
