//! The audit trail: one JSON line per mint or refusal. The token and the
//! bearer are never written; only the bearer's configured name and the first
//! 8 hex characters of the token's SHA-256.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// One audit line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    /// RFC 3339 UTC time.
    pub ts: String,
    /// The bearer's configured name, or `unknown`.
    pub bearer: String,
    /// The requested repo, when the body parsed.
    pub repo: Option<String>,
    /// The agent label, when the body parsed.
    pub agent: Option<String>,
    /// `ok` or the refusal code.
    pub result: String,
    /// First 8 hex characters of SHA-256 of the token (success only).
    pub token_sha256_8: Option<String>,
}

impl AuditRecord {
    /// The record as one JSON line without the trailing newline.
    pub fn to_json_line(&self) -> String {
        serde_json::json!({
            "ts": self.ts,
            "bearer": self.bearer,
            "repo": self.repo,
            "agent": self.agent,
            "result": self.result,
            "token_sha256_8": self.token_sha256_8,
        })
        .to_string()
    }
}

/// Where audit records go. A failure makes the broker fail closed.
pub trait AuditSink: Send + Sync {
    /// Whether a record could be written now. Checked before GitHub is
    /// called, so an unwritable log means no token is minted.
    ///
    /// # Errors
    /// The I/O error that would stop a write.
    fn ready(&self) -> std::io::Result<()>;

    /// Append one record durably.
    ///
    /// # Errors
    /// The I/O error from the write.
    fn record(&self, record: &AuditRecord) -> std::io::Result<()>;
}

/// An append-only JSON-lines file (mode 0600 when created on Unix).
pub struct FileAudit {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileAudit {
    /// An audit log at `path`; the file is created on first use.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    fn open(&self) -> std::io::Result<std::fs::File> {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&self.path)
    }
}

impl AuditSink for FileAudit {
    fn ready(&self) -> std::io::Result<()> {
        self.open().map(|_| ())
    }

    fn record(&self, record: &AuditRecord) -> std::io::Result<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| std::io::Error::other("audit lock poisoned"))?;
        let mut file = self.open()?;
        let mut line = record.to_json_line();
        line.push('\n');
        file.write_all(line.as_bytes())?;
        file.sync_data()
    }
}
