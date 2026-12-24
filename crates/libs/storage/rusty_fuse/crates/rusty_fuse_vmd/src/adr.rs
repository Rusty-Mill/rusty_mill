//! Keeps `reports/adr/<project>/` current while a mount is up (card #1955).

use std::sync::Arc;
use std::time::Duration;

use rusty_vmd::{spawn_watch, sync_adr, DocStore, Error, ReportStore, Subscription, Sync, Ts, Vmd};

use crate::{VmdFs, WritableVmdFs};

/// A served store that can be reached from outside the mount's calls, under the
/// mount's own lock.
pub trait VmdAccess<D: DocStore, R: ReportStore> {
    /// Runs `f` on the store, between the mount's calls.
    ///
    /// # Errors
    /// [`Error::Io`] when a mount call panicked while holding the store.
    fn with_vmd<T>(&self, f: impl FnOnce(&mut Vmd<D, R>) -> T) -> Result<T, Error>;
}

impl<D: DocStore + Send, R: ReportStore + Send> VmdAccess<D, R> for VmdFs<D, R> {
    fn with_vmd<T>(&self, f: impl FnOnce(&mut Vmd<D, R>) -> T) -> Result<T, Error> {
        let mut vmd = self
            .vmd
            .lock()
            .map_err(|_| Error::Io("the store lock is poisoned".into()))?;
        Ok(f(&mut vmd))
    }
}

impl<D: DocStore + Send, R: ReportStore + Send> VmdAccess<D, R> for WritableVmdFs<D, R> {
    fn with_vmd<T>(&self, f: impl FnOnce(&mut Vmd<D, R>) -> T) -> Result<T, Error> {
        self.fs.with_vmd(f)
    }
}

/// Syncs `project`'s ADR export into the served store now, then every `every`
/// on a background thread, until the returned [`Subscription`] is dropped.
/// `fetch` runs outside the store lock, so a slow export never stalls the mount.
/// A failing sync is printed to stderr once per distinct message; the reports
/// keep serving their last snapshot (stale), or are absent if there never was one.
/// Drop the subscription after unmounting.
///
/// # Errors
/// [`Error::Unsupported`] if `every` is zero; [`Error::Io`] if no thread starts.
pub fn spawn_adr_sync<D, R, F>(
    fs: Arc<F>,
    project: String,
    every: Duration,
    fetch: impl Fn(&str) -> Result<String, Error> + Send + 'static,
    now: fn() -> Ts,
) -> Result<Subscription<()>, Error>
where
    D: DocStore + 'static,
    R: ReportStore + 'static,
    F: VmdAccess<D, R> + Send + std::marker::Sync + 'static,
{
    let mut last = None;
    spawn_watch(every, move || {
        let fetched = fetch(&project);
        let outcome = fs
            .with_vmd(|vmd| sync_adr(vmd, &project, |_| fetched, now()))
            .and_then(|synced| synced);
        let problem = match outcome {
            Ok(Sync::Stale { why, .. }) => Some(format!("serving the last snapshot: {why}")),
            Err(e) => Some(e.to_string()),
            Ok(Sync::Fresh { .. }) => None,
        };
        if problem != last {
            if let Some(p) = &problem {
                eprintln!("rusty_fuse_vmd: adr sync of {project:?}: {p}");
            }
            last = problem;
        }
        Ok(Vec::new())
    })
}
