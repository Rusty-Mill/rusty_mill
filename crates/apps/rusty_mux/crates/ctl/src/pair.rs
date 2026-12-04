//! `pair` and `paired` (C57, docs/projects/mux/PAIRING.md): make a pairing
//! token for a tailnet peer and show it as a QR code and a link, or list and
//! revoke what the pairing file holds. Like `token`, a pure edit of a file
//! with no server running or asked; the token is shown once, only its
//! SHA-256 is kept.
//!
//! ```text
//! pair NAME --for PRINCIPAL --address HOST:PORT --file PAIRING
//!      [--ttl 5m] [--fingerprint HEX] [--yes]
//! pair list|revoke [NAME] --file PAIRING        pending tokens
//! paired list|revoke [PRINCIPAL] --file PAIRING principals a token admitted
//! ```

use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusty_mux_script::pairing::{self, State};
use rusty_mux_script::{qr, token};

use crate::Exit;
use crate::cli::flags;

/// What a `pair` or `paired` command does to the pairing file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairVerb {
    /// Makes a token named `name` for `principal`, to be shown as a link to `address`.
    Make {
        name: String,
        principal: String,
        address: String,
        ttl: u64,
        fingerprint: Option<String>,
        yes: bool,
    },
    /// Lists the pending tokens.
    List,
    /// Removes the pending token `name`.
    Revoke(String),
    /// Lists the paired principals.
    PairedList,
    /// Removes the paired principal.
    PairedRevoke(String),
}

/// A `pair` or `paired` command and the file it edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairCommand {
    pub verb: PairVerb,
    pub file: String,
}

const USAGE: &str = "usage: pair NAME --for PRINCIPAL --address HOST:PORT --file PAIRING \
                     [--ttl 5m] [--fingerprint HEX] [--yes] | pair list|revoke [NAME] --file PAIRING \
                     | paired list|revoke [PRINCIPAL] --file PAIRING";

/// `5m`, `90s`, `1h`, or bare seconds.
fn ttl(text: &str) -> Result<u64, String> {
    let (digits, unit) = match text.char_indices().last() {
        Some((i, c @ ('s' | 'm' | 'h'))) => (&text[..i], c),
        _ => (text, 's'),
    };
    let scale = match unit {
        'h' => 3600,
        'm' => 60,
        _ => 1,
    };
    digits
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .ok_or_else(|| format!("`{text}` is not a lifetime (5m, 90s, 1h)"))
}

/// A `HOST:PORT` safe to put in the link.
fn address(text: &str) -> Result<(), String> {
    let ok = text.contains(':')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:[]_".contains(&b));
    ok.then_some(())
        .ok_or_else(|| format!("`{text}` is not HOST:PORT"))
}

/// What the first words say: a whole verb, or the name of a token to make.
enum Head {
    Verb(PairVerb),
    Make(String),
}

/// Parses the words after `pair` (after `paired` when `paired`).
pub(crate) fn parse(args: &[String], paired: bool) -> Result<PairCommand, String> {
    let [first, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    let (head, flag) = match (paired, first.as_str(), rest) {
        (true, "list", flag) => (Head::Verb(PairVerb::PairedList), flag),
        (true, "revoke", [who, flag @ ..]) => {
            (Head::Verb(PairVerb::PairedRevoke(who.clone())), flag)
        }
        (false, "list", flag) => (Head::Verb(PairVerb::List), flag),
        (false, "revoke", [name, flag @ ..]) => (Head::Verb(PairVerb::Revoke(name.clone())), flag),
        (false, "revoke", []) | (true, _, _) => return Err(USAGE.into()),
        (false, name, flag) => (Head::Make(name.to_owned()), flag),
    };
    let found = flags("pair", flag, |f| f == "yes")?;
    if let Some((bad, _)) = found
        .iter()
        .find(|(k, _)| !["file", "for", "address", "ttl", "fingerprint", "yes"].contains(k))
    {
        return Err(format!("pair: unknown flag --{bad}"));
    }
    if let Some((_, (dup, _))) = found
        .iter()
        .enumerate()
        .find(|(i, (k, _))| found[..*i].iter().any(|(j, _)| j == k))
    {
        return Err(format!("pair: --{dup} given twice"));
    }
    let get = |key: &str| found.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let file = get("file").ok_or(USAGE)?.to_owned();
    let verb = match head {
        Head::Verb(verb) => verb,
        Head::Make(name) => {
            let at = get("address").ok_or(USAGE)?;
            address(at)?;
            let fingerprint = get("fingerprint")
                .map(|f| {
                    let hex = f.len() == 64 && f.bytes().all(|b| b.is_ascii_hexdigit());
                    hex.then(|| f.to_ascii_lowercase())
                        .ok_or_else(|| "pair: --fingerprint is 64 hex digits".to_owned())
                })
                .transpose()?;
            PairVerb::Make {
                name,
                principal: get("for").ok_or(USAGE)?.to_owned(),
                address: at.to_owned(),
                ttl: get("ttl").map_or(Ok(pairing::DEFAULT_TTL), ttl)?,
                fingerprint,
                yes: match get("yes") {
                    None => false,
                    Some("true") => true,
                    Some(v) => return Err(format!("pair: --yes takes no value, not `{v}`")),
                },
            }
        }
    };
    Ok(PairCommand { verb, file })
}

pub(crate) fn run(
    command: &PairCommand,
    json: bool,
    out: &mut dyn Write,
) -> Result<(), (Exit, String)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    run_at(command, json, now, out)
}

fn run_at(
    command: &PairCommand,
    json: bool,
    now: u64,
    out: &mut dyn Write,
) -> Result<(), (Exit, String)> {
    let failed = |e: String| (Exit::Failed, e);
    let file = Path::new(&command.file);
    // One writer from read to save: a second `pair` refuses rather than
    // commit a stale snapshot over the first one's change.
    let _lock = match command.verb {
        PairVerb::List | PairVerb::PairedList => None,
        _ => Some(Lock::take(file).map_err(failed)?),
    };
    let missing_ok = matches!(command.verb, PairVerb::Make { .. });
    let mut state = match std::fs::read_to_string(file) {
        Ok(text) => State::parse(&text).map_err(|e| failed(format!("{}: {e}", command.file)))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && missing_ok => State::default(),
        Err(e) => return Err(failed(format!("{}: {e}", command.file))),
    };
    state.purge(now);
    let say = |out: &mut dyn Write, line: String| {
        writeln!(out, "{line}").map_err(|e| failed(e.to_string()))
    };
    let revoked = match &command.verb {
        PairVerb::List => {
            for (name, p) in state.pending() {
                say(out, format!("{name} {} expires {}", p.principal, p.expires))?;
            }
            return Ok(());
        }
        PairVerb::PairedList => {
            for (who, p) in state.paired() {
                say(out, format!("{who} {} since {}", p.name, p.since))?;
            }
            return Ok(());
        }
        PairVerb::Revoke(name) => {
            state.revoke_pending(name).map_err(failed)?;
            name
        }
        PairVerb::PairedRevoke(who) => {
            state.revoke_paired(who).map_err(failed)?;
            who
        }
        PairVerb::Make {
            name,
            principal,
            address,
            ttl,
            fingerprint,
            yes,
        } => {
            pairing::check_principal(principal).map_err(failed)?;
            if !yes {
                return Err((Exit::Usage, consent(principal)));
            }
            let (bytes, shown) = token::generate().map_err(failed)?;
            let expires = state
                .add(name, &bytes, principal, now, *ttl)
                .map_err(failed)?;
            // Render before saving: a link that cannot be drawn must not
            // leave a token behind.
            let link = link(address, &shown, fingerprint.as_deref());
            let text = render(json, name, principal, expires, &link)?;
            save(file, &state).map_err(|e| failed(format!("{}: {e}", command.file)))?;
            return writeln!(out, "{text}").map_err(|e| failed(e.to_string()));
        }
    };
    save(file, &state).map_err(|e| failed(format!("{}: {e}", command.file)))?;
    say(out, format!("revoked {revoked}"))
}

/// What admitting `principal` grants, for the owner to confirm with `--yes`.
fn consent(principal: &str) -> String {
    let scope = if principal.starts_with("ts-node:") {
        "this node only"
    } else {
        "all devices of this login"
    };
    format!(
        "pair would admit {principal} ({scope}), with account-level power: its blocks run as the server's account. Add --yes to confirm"
    )
}

/// The pairing link: `rustymux://pair?h=HOST:PORT&t=TOKEN[&f=FINGERPRINT]`.
fn link(address: &str, token: &str, fingerprint: Option<&str>) -> String {
    let mut link = format!("rustymux://pair?h={address}&t={token}");
    if let Some(f) = fingerprint {
        link.push_str("&f=");
        link.push_str(f);
    }
    link
}

fn render(
    json: bool,
    name: &str,
    principal: &str,
    expires: u64,
    link: &str,
) -> Result<String, (Exit, String)> {
    let failed = |e: String| (Exit::Failed, e);
    Ok(if json {
        format!(
            r#"{{"name":"{name}","principal":"{principal}","expires":{expires},"link":"{link}"}}"#
        )
    } else {
        let code = qr::encode(link.as_bytes()).map_err(|e| failed(e.to_string()))?;
        format!(
            "{}{link}\nvalid until {expires}, once, for {principal}",
            code.half_blocks()
        )
    })
}

/// The right to edit the pairing file: a `FILE.lock` made by one process and
/// removed when it is done. A lock left by a crash is removed by hand; until
/// then every edit is refused (fail closed), never merged.
struct Lock(std::path::PathBuf);

impl Lock {
    fn take(file: &Path) -> Result<Self, String> {
        let mut name = file.as_os_str().to_owned();
        name.push(".lock");
        let path = std::path::PathBuf::from(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&path) {
            Ok(_) => Ok(Self(path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(format!(
                "another pair command is editing {}; if none is running, remove {}",
                file.display(),
                path.display()
            )),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Nothing to do if it is already gone; a lock that cannot be removed
        // stays and refuses the next edit, which is the safe side.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Writes the state whole, as the token file is.
fn save(file: &Path, state: &State) -> std::io::Result<()> {
    crate::token::save(file, &state.text())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "ts:me@example.com";

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rusty-mux-ctl-pair-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn make(file: &Path, yes: bool, now: u64) -> Result<String, (Exit, String)> {
        let verb = PairVerb::Make {
            name: "phone".into(),
            principal: ME.into(),
            address: "host.tail.ts.net:7700".into(),
            ttl: 300,
            fingerprint: None,
            yes,
        };
        run_in(file, verb, now)
    }

    fn run_in(file: &Path, verb: PairVerb, now: u64) -> Result<String, (Exit, String)> {
        let command = PairCommand {
            verb,
            file: file.display().to_string(),
        };
        let mut out = Vec::new();
        run_at(&command, false, now, &mut out)?;
        Ok(String::from_utf8(out).expect("utf8"))
    }

    fn token_of(shown: &str) -> [u8; token::LEN] {
        let link = shown
            .lines()
            .find(|l| l.starts_with("rustymux://"))
            .expect("link");
        let hex = link
            .split("&t=")
            .nth(1)
            .expect("token")
            .split('&')
            .next()
            .expect("end");
        token::from_hex(hex).expect("64 hex digits")
    }

    #[test]
    fn parses_every_form() {
        let cmd = |line: &str, paired| parse(&words(line), paired);
        assert_eq!(cmd("list --file f", false).unwrap().verb, PairVerb::List);
        assert_eq!(
            cmd("revoke a --file f", false).unwrap().verb,
            PairVerb::Revoke("a".into())
        );
        assert_eq!(
            cmd("list --file f", true).unwrap().verb,
            PairVerb::PairedList
        );
        assert_eq!(
            cmd("revoke ts:a --file f", true).unwrap().verb,
            PairVerb::PairedRevoke("ts:a".into())
        );
        let fp = "AB".repeat(32);
        let make = cmd(
            &format!(
                "phone --for ts:me@x --address h:1 --file f --ttl 90s --fingerprint {fp} --yes"
            ),
            false,
        )
        .unwrap();
        assert_eq!(
            make.verb,
            PairVerb::Make {
                name: "phone".into(),
                principal: "ts:me@x".into(),
                address: "h:1".into(),
                ttl: 90,
                fingerprint: Some(fp.to_lowercase()),
                yes: true,
            }
        );
        let default = cmd("p --for ts:a --address h:1 --file f", false).unwrap();
        assert!(matches!(
            default.verb,
            PairVerb::Make {
                ttl: 300,
                yes: false,
                ..
            }
        ));
    }

    #[test]
    fn refuses_a_bad_command_line() {
        for (line, paired) in [
            ("", false),
            ("phone --address h:1 --file f", false),
            ("phone --for ts:a --file f", false),
            ("phone --for ts:a --address h:1", false),
            ("phone --for ts:a --address h --file f", false),
            ("phone --for ts:a --address h:1/x --file f", false),
            ("phone --for ts:a --address h:1 --file f --ttl soon", false),
            (
                "phone --for ts:a --address h:1 --file f --fingerprint abc",
                false,
            ),
            ("phone --for ts:a --address h:1 --file f --pin x", false),
            ("phone --for ts:a --address h:1 --file f --yes=false", false),
            (
                "phone --for ts:a --address h:1 --file f --yes --yes=false",
                false,
            ),
            ("phone --for ts:a --address h:1 --file f --file g", false),
            ("phone --for ts:a --address h:1 --file f --yes=", false),
            ("revoke --file f", false),
            ("revoke --file f", true),
            ("phone --file f", true),
        ] {
            assert!(parse(&words(line), paired).is_err(), "{line:?}");
        }
    }

    #[test]
    fn a_link_too_long_for_a_qr_code_leaves_no_token_behind() {
        let file = dir().join("pairing-long");
        let _ = std::fs::remove_file(&file);
        let verb = PairVerb::Make {
            name: "phone".into(),
            principal: ME.into(),
            address: format!("{}:7700", "h".repeat(300)),
            ttl: 300,
            fingerprint: None,
            yes: true,
        };
        let (exit, why) = run_in(&file, verb, 100).expect_err("too long");
        assert_eq!(exit.code(), Exit::Failed.code());
        assert!(why.contains("QR"), "{why}");
        assert!(!file.exists());
        make(&file, true, 100).expect("the name is still free");
    }

    #[test]
    fn an_edit_during_another_edit_is_refused_and_a_revoke_stays_revoked() {
        let file = dir().join("pairing-lock");
        let _ = std::fs::remove_file(&file);
        make(&file, true, 100).expect("made");
        let held = Lock::take(&file).expect("the first writer");
        // A second writer holding an older snapshot is refused, not merged.
        let (exit, why) = make(&file, true, 100).expect_err("locked");
        assert_eq!(exit.code(), Exit::Failed.code());
        assert!(why.contains("another pair command"), "{why}");
        run_in(&file, PairVerb::Revoke("phone".into()), 101).expect_err("locked");
        // Reads need no lock.
        assert!(
            run_in(&file, PairVerb::List, 101)
                .unwrap()
                .contains("phone")
        );
        drop(held);
        assert_eq!(
            run_in(&file, PairVerb::Revoke("phone".into()), 102).unwrap(),
            "revoked phone\n"
        );
        assert_eq!(
            run_in(&file, PairVerb::List, 103).unwrap(),
            "",
            "stays revoked"
        );
        assert!(
            !dir().join("pairing-lock.lock").exists(),
            "the lock is released"
        );
    }

    #[test]
    fn concurrent_edits_never_lose_a_committed_one() {
        let file = dir().join("pairing-race");
        let _ = std::fs::remove_file(&file);
        let done: Vec<bool> = (0..8)
            .map(|n| {
                let file = file.clone();
                std::thread::spawn(move || {
                    let verb = PairVerb::Make {
                        name: format!("p{n}"),
                        principal: format!("ts:u{n}@example.com"),
                        address: "h:1".into(),
                        ttl: 300,
                        fingerprint: None,
                        yes: true,
                    };
                    run_in(&file, verb, 100).is_ok()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().expect("thread"))
            .collect();
        let state = State::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let kept: Vec<String> = state.pending().map(|(n, _)| n.to_owned()).collect();
        assert!(done.iter().any(|&ok| ok), "someone committed");
        for (n, ok) in done.iter().enumerate() {
            assert_eq!(
                *ok,
                kept.contains(&format!("p{n}")),
                "p{n}: success means kept, refusal means absent"
            );
        }
    }

    #[test]
    fn lifetimes_are_seconds_minutes_or_hours() {
        assert_eq!(ttl("45"), Ok(45));
        assert_eq!(ttl("90s"), Ok(90));
        assert_eq!(ttl("5m"), Ok(300));
        assert_eq!(ttl("1h"), Ok(3600));
        for bad in ["", "m", "-1", "1d", "1.5m", "99999999999999999999h"] {
            assert!(ttl(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn nothing_is_made_without_consent_and_the_consent_names_the_scope() {
        let file = dir().join("pairing-consent");
        let _ = std::fs::remove_file(&file);
        let (exit, why) = make(&file, false, 100).expect_err("needs --yes");
        assert_eq!(exit.code(), Exit::Usage.code());
        assert!(why.contains("all devices of this login") && why.contains("account-level"));
        assert!(!file.exists());
        let node = PairVerb::Make {
            name: "n".into(),
            principal: "ts-node:phone".into(),
            address: "h:1".into(),
            ttl: 60,
            fingerprint: None,
            yes: false,
        };
        let (_, why) = run_in(&file, node, 100).expect_err("needs --yes");
        assert!(why.contains("this node only"));
    }

    #[test]
    fn a_pairing_shows_its_token_once_and_the_file_keeps_only_its_hash() {
        let file = dir().join("pairing-make");
        let _ = std::fs::remove_file(&file);
        let shown = make(&file, true, 100).expect("made");
        let bytes = token_of(&shown);
        assert!(shown.contains("rustymux://pair?h=host.tail.ts.net:7700&t="));
        assert!(shown.contains('\u{2588}'), "the QR code is drawn");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains(&rusty_hex_of(&bytes)));
        let mut state = State::parse(&text).unwrap();
        assert_eq!(state.redeem(&bytes, ME, 150).as_deref(), Ok("phone"));
        make(&file, true, 100).expect_err("a name pending");
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(
                &std::fs::metadata(&file).unwrap().permissions()
            ) & 0o777,
            0o600
        );
    }

    fn rusty_hex_of(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn list_and_revoke_work_on_pending_and_paired_and_expiry_clears_a_token() {
        let file = dir().join("pairing-list");
        let _ = std::fs::remove_file(&file);
        run_in(&file, PairVerb::List, 100).expect_err("no file, nothing to list");
        make(&file, true, 100).expect("made");
        assert!(
            run_in(&file, PairVerb::List, 150)
                .unwrap()
                .starts_with("phone ts:me@example.com expires 400")
        );
        assert_eq!(
            run_in(&file, PairVerb::List, 400).unwrap(),
            "",
            "expired at its deadline"
        );
        make(&file, true, 500).expect("a name freed by expiry");
        assert_eq!(
            run_in(&file, PairVerb::Revoke("phone".into()), 501).unwrap(),
            "revoked phone\n"
        );
        run_in(&file, PairVerb::Revoke("phone".into()), 502).expect_err("gone");

        std::fs::write(&file, format!("paired {ME} phone 7\n")).unwrap();
        assert_eq!(
            run_in(&file, PairVerb::PairedList, 1).unwrap(),
            format!("{ME} phone since 7\n")
        );
        let revoke = PairVerb::PairedRevoke(ME.into());
        assert_eq!(
            run_in(&file, revoke.clone(), 1).unwrap(),
            format!("revoked {ME}\n")
        );
        run_in(&file, revoke, 1).expect_err("gone");
    }
}
