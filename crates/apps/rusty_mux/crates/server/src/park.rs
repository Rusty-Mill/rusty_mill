//! C28: screens sealed at rest. A saved screen (the RTCP checkpoint the store
//! writes, and the one a parked block keeps) is ChaCha20-Poly1305 under a
//! random key held in `keys/parking.key` beside the store, owner-only. A
//! file is `RMPK`, version 1, the key's id, a 12-byte random nonce, then the
//! ciphertext and its 16-byte tag, with the magic, key id and block id as
//! associated data: a file moved to another block, or edited, does not open.
//! The key sits beside the data it protects, so this defends a copied or
//! backed-up screen file, not a reader of the whole state directory.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use rusty_aead::ChaCha20Poly1305;
use rusty_mux_core::BlockId;

const MAGIC: &[u8; 5] = b"RMPK\x01";
const KEY_FILE: &[u8; 5] = b"RMKY\x01";
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
/// Magic, key id, nonce: the bytes before the ciphertext.
const HEAD: usize = MAGIC.len() + 1 + NONCE_LEN;

/// Why a sealed screen did not open.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unsealed {
    /// Not sealed at all (a screen from before C28): the plain bytes.
    Plain,
    /// The key it names is not held.
    NoKey(u8),
    /// Damaged, edited, or another block's.
    Damaged,
}

/// The keys of a store: the current one seals, any held one opens.
pub(crate) struct Keys {
    /// Newest first: `(id, cipher)`.
    held: Vec<(u8, ChaCha20Poly1305)>,
}

impl Keys {
    /// The keys in `dir`, made (one fresh key) when none is there. `dir`
    /// is made owner-only; a key file that is damaged is an error, never
    /// replaced, since that would strand every screen sealed under it.
    pub(crate) fn open(dir: &Path) -> io::Result<Self> {
        Self::open_with(dir, sync_entry)
    }

    /// `open` with the durability step injectable, for tests. Every opener,
    /// the one that made the key, one that lost the race to publish it, and
    /// one finding a key a failed run left, runs `sync` on the key's path
    /// before it may seal anything, so no write relies on an unsynced name.
    fn open_with(dir: &Path, sync: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<Self> {
        let dir = crate::store::make_private_dir(dir)?;
        let path = dir.join("parking.key");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let bytes = fresh_file()?;
                match create(&path, &bytes) {
                    Ok(()) => bytes,
                    // Another opener published first: use its key, never replace it.
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => fs::read(&path)?,
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        };
        let keys = parse(&bytes)?;
        sync(&path)?;
        Ok(keys)
    }

    /// `plain` sealed for `block` under the current key.
    pub(crate) fn seal(&self, block: BlockId, plain: &[u8]) -> io::Result<Vec<u8>> {
        let (id, cipher) = &self.held[0];
        let mut nonce = [0u8; NONCE_LEN];
        rusty_rand::fill(&mut nonce).map_err(io::Error::other)?;
        let mut out = Vec::with_capacity(HEAD + plain.len() + TAG_LEN);
        out.extend_from_slice(MAGIC);
        out.push(*id);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(plain);
        let aad = aad(*id, block);
        let tag = cipher
            .seal_in_place(&nonce, &aad, &mut out[HEAD..])
            .map_err(|e| io::Error::other(e.to_string()))?;
        out.extend_from_slice(&tag);
        Ok(out)
    }

    /// The plain bytes of `data` as sealed for `block`; `Plain` for a file
    /// that was never sealed, so a store from before C28 still loads.
    pub(crate) fn open_sealed(&self, block: BlockId, data: &[u8]) -> Result<Vec<u8>, Unsealed> {
        if !data.starts_with(MAGIC) {
            return Err(Unsealed::Plain);
        }
        if data.len() < HEAD + TAG_LEN {
            return Err(Unsealed::Damaged);
        }
        let id = data[MAGIC.len()];
        let (_, cipher) = self
            .held
            .iter()
            .find(|(held, _)| *held == id)
            .ok_or(Unsealed::NoKey(id))?;
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&data[MAGIC.len() + 1..HEAD]);
        let (body, tag) = data[HEAD..].split_at(data.len() - HEAD - TAG_LEN);
        let mut plain = body.to_vec();
        cipher
            .open_in_place(&nonce, &aad(id, block), &mut plain, tag)
            .map_err(|_| Unsealed::Damaged)?;
        Ok(plain)
    }
}

fn aad(id: u8, block: BlockId) -> Vec<u8> {
    let mut aad = MAGIC.to_vec();
    aad.push(id);
    aad.extend_from_slice(block.uuid().as_bytes());
    aad
}

/// A key file holding one new key, id 1.
fn fresh_file() -> io::Result<Vec<u8>> {
    let mut bytes = KEY_FILE.to_vec();
    bytes.push(1);
    let mut key = [0u8; KEY_LEN];
    rusty_rand::fill(&mut key).map_err(io::Error::other)?;
    bytes.extend_from_slice(&key);
    Ok(bytes)
}

fn parse(bytes: &[u8]) -> io::Result<Keys> {
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, format!("parking.key: {why}"));
    let body = bytes
        .strip_prefix(KEY_FILE)
        .ok_or_else(|| bad("not a key file"))?;
    if body.is_empty() || body.len() % (1 + KEY_LEN) != 0 {
        return Err(bad("wrong length"));
    }
    let (entries, _) = body.as_chunks::<{ 1 + KEY_LEN }>();
    let held = entries
        .iter()
        .map(|c| {
            let mut key = [0u8; KEY_LEN];
            key.copy_from_slice(&c[1..]);
            (c[0], ChaCha20Poly1305::new(&key))
        })
        .collect();
    Ok(Keys { held })
}

/// Publish `bytes` at `path` only once whole: written and synced to a private
/// temp file, then hard-linked into place, which fails if `path` exists, so a
/// short write or crash leaves no partial key and a racing key is never
/// replaced. A stale temp from an earlier crash is cleared first. Making the
/// new name durable is the opener's `sync_entry`, run on every open.
fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let staged = stage(&tmp, bytes).and_then(|()| fs::hard_link(&tmp, path));
    let _ = fs::remove_file(&tmp);
    staged
}

/// Make the key file, the `keys` directory and the store directory's entry
/// for it durable, or say why not. Unix fsyncs each. Windows flushes a write
/// handle to the file and to each directory (backup semantics); any failure
/// is an error, so a platform that cannot do it fails closed. Not exercised on
/// Windows hardware by this change's tests.
fn sync_entry(path: &Path) -> io::Result<()> {
    open_for_sync(path)?.sync_all()?;
    for dir in ancestors_to_sync(path) {
        open_dir_for_sync(dir)?.sync_all()?;
    }
    Ok(())
}

/// The directories whose entries name the key: its own, and the one holding
/// that (a `keys` directory this run made is only reachable through it).
fn ancestors_to_sync(path: &Path) -> impl Iterator<Item = &Path> {
    path.ancestors()
        .skip(1)
        .take(2)
        .filter(|d| !d.as_os_str().is_empty())
}

#[cfg(unix)]
fn open_for_sync(path: &Path) -> io::Result<fs::File> {
    fs::File::open(path)
}

#[cfg(unix)]
fn open_dir_for_sync(dir: &Path) -> io::Result<fs::File> {
    fs::File::open(dir)
}

#[cfg(windows)]
fn open_for_sync(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new().write(true).open(path)
}

#[cfg(windows)]
fn open_dir_for_sync(dir: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    fs::OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)
}

#[cfg(not(any(unix, windows)))]
fn open_for_sync(_: &Path) -> io::Result<fs::File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "no durable key publication on this platform",
    ))
}

#[cfg(not(any(unix, windows)))]
fn open_dir_for_sync(_: &Path) -> io::Result<fs::File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "no durable key publication on this platform",
    ))
}

#[cfg(unix)]
fn stage(tmp: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn stage(tmp: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests;
