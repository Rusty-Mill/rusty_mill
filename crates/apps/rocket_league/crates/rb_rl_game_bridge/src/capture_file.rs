//! A capture that only takes its final name once the run that wrote it has completed.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Writes to `<path>.partial`; [`commit`](CaptureFile::commit) renames it to `<path>`.
///
/// Dropped, killed or after a failed write, the data stays under the partial name, so nothing
/// that reads captures by name takes it for a finished one.
#[derive(Debug)]
pub struct CaptureFile<W = File> {
    out: W,
    path: PathBuf,
    failed: bool,
}

/// `<path>.partial`.
fn partial_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".partial");
    name.into()
}

impl CaptureFile {
    /// Creates `<path>.partial`. Neither it nor `path` may exist.
    pub fn create(path: impl AsRef<Path>) -> io::Result<CaptureFile> {
        CaptureFile::create_with(path, |file| file)
    }
}

impl<W: Write> CaptureFile<W> {
    /// [`create`](CaptureFile::create), writing through `wrap(file)`.
    pub fn create_with(
        path: impl AsRef<Path>,
        wrap: impl FnOnce(File) -> W,
    ) -> io::Result<CaptureFile<W>> {
        let path = path.as_ref().to_path_buf();
        if path.exists() {
            return Err(io::Error::new(
                ErrorKind::AlreadyExists,
                format!("{} already exists", path.display()),
            ));
        }
        let partial = partial_path(&path);
        let file = File::create_new(&partial)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", partial.display())))?;
        Ok(CaptureFile {
            out: wrap(file),
            path,
            failed: false,
        })
    }

    /// Call only when the capture is complete. Refused after any failed write.
    pub fn commit(mut self) -> io::Result<()> {
        if self.failed {
            return Err(io::Error::other("a write to the capture failed"));
        }
        self.out.flush()?;
        let partial = partial_path(&self.path);
        OpenOptions::new().write(true).open(&partial)?.sync_all()?;
        drop(self.out);
        fs::rename(partial, &self.path)
    }
}

impl<W: Write> Write for CaptureFile<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.out.write(buf);
        self.failed |= matches!(&written, Err(e) if e.kind() != ErrorKind::Interrupted);
        written
    }

    fn flush(&mut self) -> io::Result<()> {
        let flushed = self.out.flush();
        self.failed |= flushed.is_err();
        flushed
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Takes a few bytes, then reports a full disk.
    struct Full(File, usize);

    impl Write for Full {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.1 == 0 {
                return Err(ErrorKind::StorageFull.into());
            }
            let n = self.0.write(&buf[..buf.len().min(self.1)])?;
            self.1 -= n;
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    fn fresh(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rb_capfile_{name}_{}", std::process::id()));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(partial_path(&path));
        path
    }

    #[test]
    fn the_final_name_appears_only_on_commit() {
        let path = fresh("commit");
        let mut out = CaptureFile::create(&path).unwrap();
        out.write_all(b"frame\n").unwrap();
        assert!(!path.exists());
        out.commit().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"frame\n");
        assert!(!partial_path(&path).exists());
        assert!(CaptureFile::create(&path).is_err(), "never overwrites");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_write_error_leaves_only_the_partial_file() {
        let path = fresh("full");
        let mut out = CaptureFile::create_with(&path, |f| Full(f, 3)).unwrap();
        assert!(out.write_all(b"frame\n").is_err());
        assert!(out.commit().is_err());
        assert!(!path.exists());
        assert_eq!(fs::read(partial_path(&path)).unwrap(), b"fra");
        fs::remove_file(partial_path(&path)).unwrap();
    }
}
