//! The builder session's gateway token (#1382 slice 2, D232).
//!
//! At launch orch mints a token with `orch-token` and writes it to
//! `<state>/tokens/<claim>/<n>/token` (0600, in a 0700 directory); the
//! `jail.json` `token` slot names that file and [`VAR`], and `lel-jail` hands
//! the value to the agent (D107). The file sits outside every jail root, which
//! `JailSpec::validate` checks again on the paths that are written. Only the
//! `jti` and `sub` are ever logged.
//!
//! When the session ends, however it ends, the guard appends
//! `{"jti":"<hex>","exp":<unix secs>}` to `<state>/tokens/revoked.jsonl`
//! before removing the file (#1382 slice 3, D249, D250). The gateway's
//! `lelPolicy.revoked` names that list; it refuses the token from then on and
//! ends its sessions. The list is only appended to: a line past its `exp`
//! names a token that is dead anyway, so nothing prunes it yet.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use orch_jail::spec::FileToken;
use orch_token::{mint, policy_digest, Claims, PolicyDigest, Role, Scope, SigningKey};
use rusty_codec::toml::TomlValue;

/// The variable the agent receives the token in: the one the Claude CLI
/// sends as `Authorization: Bearer`, which the gateway checks (D232 item 2).
pub const VAR: &str = "ANTHROPIC_AUTH_TOKEN";

/// The revoked-token list's name, in `<state>/tokens/`.
pub const REVOKED: &str = "revoked.jsonl";

/// A lens policy file as far as the token needs it: its lens and digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    lens: String,
    digest: PolicyDigest,
}

/// Read the lens out of a policy file's bytes. The lens must equal the file
/// name without `.toml`, as the gateway requires, and the role must be
/// `builder`; otherwise the gateway would deny every tool, so launch fails
/// here instead.
pub fn policy(file_name: &str, bytes: &[u8]) -> Result<Policy, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{file_name}: not UTF-8"))?;
    let doc = TomlValue::parse_str(text).map_err(|e| format!("{file_name}: {e}"))?;
    let lens = doc
        .get("lens")
        .and_then(TomlValue::as_str)
        .filter(|l| !l.is_empty())
        .ok_or_else(|| format!("{file_name}: `lens` must be a non-empty string"))?;
    if file_name.strip_suffix(".toml") != Some(lens) {
        return Err(format!(
            "{file_name}: `lens = \"{lens}\"` must match the file name"
        ));
    }
    if doc.get("role").and_then(TomlValue::as_str) != Some(Role::Builder.as_str()) {
        return Err(format!("{file_name}: a builder needs `role = \"builder\"`"));
    }
    Ok(Policy {
        lens: lens.to_owned(),
        digest: policy_digest(bytes),
    })
}

/// What every builder token is signed with and bound to.
#[derive(Debug)]
pub struct Signer {
    key: SigningKey,
    policy: Policy,
    host: String,
}

impl Signer {
    /// From already-read parts. `host` names this machine in `iss`.
    pub fn new(key: SigningKey, policy: Policy, host: &str) -> Self {
        Self {
            key,
            policy,
            host: host.to_owned(),
        }
    }

    /// Read the key and the policy file; the host is this machine's
    /// `uname` nodename.
    pub fn load(key: &Path, kid: &str, policy_path: &Path) -> Result<Self, String> {
        let pem = std::fs::read(key).map_err(|e| format!("{}: {e}", key.display()))?;
        let key = SigningKey::from_pem(&pem, kid).map_err(|e| format!("{}: {e}", key.display()))?;
        let name = policy_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{}: no file name", policy_path.display()))?;
        let bytes =
            std::fs::read(policy_path).map_err(|e| format!("{}: {e}", policy_path.display()))?;
        Ok(Self::new(key, policy(name, &bytes)?, &hostname()?))
    }
}

/// One session's place: its project (the BBP task, D232 item 3; never the
/// orch-store board key, which holds a path), task, claim and number.
#[derive(Debug, Clone, Copy)]
pub struct Seat<'a> {
    pub project: &'a str,
    pub task: &'a str,
    pub claim: &'a str,
    pub n: u32,
}

/// A minted token and what may be logged about it.
pub struct Minted {
    /// The token itself. Never logged.
    pub token: String,
    pub jti: String,
    pub sub: String,
    /// `exp`, Unix seconds: how long the revocation must be honoured.
    pub exp: u64,
}

/// Mint the token for one builder session starting at `now` (Unix seconds)
/// with a `wall` budget; `jti` is fresh random.
pub fn mint_for(
    signer: &Signer,
    seat: Seat<'_>,
    jti: [u8; 16],
    now: u64,
    wall: Duration,
) -> Result<Minted, String> {
    let scope = Scope::new(
        seat.project,
        seat.task,
        seat.claim,
        &signer.policy.lens,
        Role::Builder,
        seat.n,
    )
    .map_err(|e| format!("token: {e}"))?;
    let claims = Claims::new(
        &signer.host,
        scope,
        signer.policy.digest.clone(),
        Vec::new(),
        jti,
        now,
        wall,
    )
    .map_err(|e| format!("token: {e}"))?;
    let token = mint(&claims, &signer.key).map_err(|e| format!("token: {e}"))?;
    Ok(Minted {
        token,
        jti: claims.jti(),
        sub: claims.subject(),
        exp: claims.expires_at(),
    })
}

/// `<state>/tokens/<claim>/<n>/token`: beside, not under, the run dir and
/// the worktree.
pub fn path(state: &Path, claim: &str, n: u32) -> PathBuf {
    state
        .join(super::TOKENS_DIR)
        .join(claim)
        .join(n.to_string())
        .join("token")
}

/// A session's token directory and file, created by this process and owned
/// by it alone: dropping it revokes the token written through it, then
/// removes exactly what [`acquire`] made, and nothing that was there before.
#[derive(Debug)]
pub struct TokenFile {
    dir: PathBuf,
    file: PathBuf,
    /// `<state>/tokens/revoked.jsonl`.
    revoked: PathBuf,
    /// The `jti` and `exp` of the token written, revoked on drop.
    minted: Option<(String, u64)>,
    /// The handle `create_new` returned: writes go to the inode this guard
    /// created, never to whatever the path names later.
    handle: File,
}

impl TokenFile {
    /// The token file's path.
    pub fn path(&self) -> &Path {
        &self.file
    }

    /// Write the token through the handle this guard created. It is marked
    /// for revocation first, so even a failed write is revoked on drop.
    pub fn write(&mut self, minted: &Minted) -> Result<(), String> {
        self.minted = Some((minted.jti.clone(), minted.exp));
        self.handle
            .write_all(minted.token.as_bytes())
            .and_then(|()| self.handle.sync_all())
            .map_err(|e| format!("{}: {e}", self.file.display()))
    }
}

impl TokenFile {
    /// Revoke the token, then remove the file and directory. Both are tried
    /// whatever the other does.
    fn release(&self) -> Result<(), String> {
        let errors: Vec<String> = [self.revoke(), self.remove()]
            .into_iter()
            .filter_map(Result::err)
            .collect();
        match errors.is_empty() {
            true => Ok(()),
            false => Err(errors.join("; ")),
        }
    }

    /// Append the written token to the revoked list, in one write.
    fn revoke(&self) -> Result<(), String> {
        let Some((jti, exp)) = &self.minted else {
            return Ok(());
        };
        let line = format!("{{\"jti\":\"{jti}\",\"exp\":{exp}}}\n");
        let fail =
            |e: std::io::Error| format!("{}: jti {jti} not revoked: {e}", self.revoked.display());
        let mut list = open_revoked(&self.revoked).map_err(fail)?;
        list.write_all(line.as_bytes())
            .and_then(|()| list.sync_all())
            .map_err(fail)
    }

    /// Remove the file only if the path still names the inode this guard
    /// created, then the (then empty) directory.
    fn remove(&self) -> Result<(), String> {
        let ours = self
            .handle
            .metadata()
            .map_err(|e| format!("{}: {e}", self.file.display()))?;
        match std::fs::symlink_metadata(&self.file) {
            Ok(now) if (now.dev(), now.ino()) == (ours.dev(), ours.ino()) => {
                std::fs::remove_file(&self.file)
                    .map_err(|e| format!("{}: {e}", self.file.display()))?;
            }
            Ok(_) => {
                return Err(format!(
                    "{} no longer names the file this run created; left in place",
                    self.file.display()
                ))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", self.file.display())),
        }
        match std::fs::remove_dir(&self.dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r.map_err(|e| format!("{}: {e}", self.dir.display())),
        }
    }

    /// Revoke now and report it: the caller needs to know the token is dead
    /// before it reads anything the gateway wrote for it. A revocation that
    /// failed stays pending, so the drop tries again. The file and directory
    /// are removed whatever the revocation did.
    pub fn finish(mut self) -> Result<(), String> {
        let revoked = self.revoke();
        if revoked.is_ok() {
            self.minted = None;
        }
        let removed = self.remove();
        match (revoked, removed) {
            (Ok(()), Ok(())) => Ok(()),
            (a, b) => Err([a, b]
                .into_iter()
                .filter_map(Result::err)
                .collect::<Vec<_>>()
                .join("; ")),
        }
    }
}

impl Drop for TokenFile {
    fn drop(&mut self) {
        if let Err(e) = self.release() {
            eprintln!("rusty_orch builder: token file not removed: {e}");
        }
    }
}

/// Claim the session's token directory and create an empty 0600 file in it.
/// The revoked list beside the claim directories is created too, empty, so
/// a gateway pointed at it can start before any token is revoked.
///
/// The session directory (`<n>`, 0700) is created exclusively, so two
/// attempts can never share it. One that already exists is never removed or
/// reused: it belongs to an earlier run of the same session number, and only
/// an operator can tell whether that run is still alive, so launch is refused
/// with its path. Nothing is cleaned up unless this call created it.
pub fn acquire(file: &Path) -> Result<TokenFile, String> {
    acquire_with(file, create_token_file)
}

/// The revoked list, opened to append; created 0600 if missing.
fn open_revoked(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)
}

/// The 0600 `create_new` open [`acquire`] uses.
fn create_token_file(file: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)
}

/// [`acquire`] with the file creation passed in, so tests can make it fail
/// after the session directory exists.
fn acquire_with(
    file: &Path,
    create: impl FnOnce(&Path) -> std::io::Result<File>,
) -> Result<TokenFile, String> {
    let dir = file
        .parent()
        .ok_or_else(|| format!("{}: no directory", file.display()))?;
    let claim_dir = dir
        .parent()
        .ok_or_else(|| format!("{}: no claim directory", dir.display()))?;
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(claim_dir)
        .map_err(|e| format!("{}: {e}", claim_dir.display()))?;
    let revoked = claim_dir
        .parent()
        .ok_or_else(|| format!("{}: no tokens directory", claim_dir.display()))?
        .join(REVOKED);
    open_revoked(&revoked).map_err(|e| format!("{}: {e}", revoked.display()))?;
    DirBuilder::new()
        .mode(0o700)
        .create(dir)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!(
                "{} exists from an earlier run of this session; remove it once no session uses it",
                dir.display()
            ),
            _ => format!("{}: {e}", dir.display()),
        })?;
    let handle = match create(file) {
        Ok(handle) => handle,
        Err(e) => {
            // The directory is ours and empty; leave nothing behind, and say
            // so if that fails too.
            let cleanup = std::fs::remove_dir(dir)
                .err()
                .map(|c| format!("; {} not removed: {c}", dir.display()))
                .unwrap_or_default();
            return Err(format!("{}: {e}{cleanup}", file.display()));
        }
    };
    Ok(TokenFile {
        dir: dir.to_owned(),
        file: file.to_owned(),
        revoked,
        minted: None,
        handle,
    })
}

/// The `jail.json` slot for `file`.
pub fn slot(file: &Path) -> FileToken {
    FileToken {
        file: file.display().to_string(),
        var: VAR.to_owned(),
    }
}

/// A fresh 128-bit `jti`.
pub fn jti() -> Result<[u8; 16], String> {
    let mut id = [0u8; 16];
    rusty_rand::fill(&mut id).map_err(|e| format!("jti: {e}"))?;
    Ok(id)
}

fn hostname() -> Result<String, String> {
    let names = rusty_libc::process::uname().map_err(|e| format!("uname: {e:?}"))?;
    names
        .nodename()
        .to_str()
        .map(str::to_owned)
        .map_err(|_| "uname: hostname is not UTF-8".to_owned())
}

#[cfg(test)]
mod tests;
