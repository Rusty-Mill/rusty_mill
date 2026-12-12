//! The shell's behaviour with no Tauri in it: what to do with a pasted link,
//! a navigation and a title, over the core's two ports. The Tauri layer only
//! calls these and shows the result, so every rule here has a plain test.

use std::sync::{Mutex, MutexGuard};

use doc_view_app::{
    decide, parse_link, DocRef, Library, LibraryError, LibraryStore, LinkError, NavDecision,
    NavPolicy, Opener, StoreError,
};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Link(#[from] LinkError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Library(#[from] LibraryError),
}

/// A URL safe to log: scheme and host, plus the path on claude.ai only. Query
/// and fragment are dropped (sign-in URLs can carry codes), as are other hosts' paths.
pub fn redact(url: &Url) -> String {
    let host = url.host_str().unwrap_or("?");
    let path = if host == "claude.ai" {
        url.path()
    } else {
        "/..."
    };
    format!("{}://{host}{path}", url.scheme())
}

pub struct Service<S: LibraryStore, O: Opener> {
    store: S,
    opener: O,
    policy: NavPolicy,
    library: Mutex<Library>,
}

impl<S: LibraryStore, O: Opener> Service<S, O> {
    /// Loads the saved library; a corrupt file is an error, not a silent reset.
    pub fn new(store: S, opener: O, policy: NavPolicy) -> Result<Self, StoreError> {
        let library = Mutex::new(store.load()?);
        Ok(Self {
            store,
            opener,
            policy,
            library,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Library> {
        self.library.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn library(&self) -> Library {
        self.lock().clone()
    }

    /// Parses a pasted link and records the doc as opened. The library only
    /// changes in memory once the save has succeeded.
    pub fn open(&self, input: &str, now: u64) -> Result<DocRef, ServiceError> {
        let doc = parse_link(input)?;
        self.update(|lib| Ok(lib.opened(&doc, "", now)))?;
        Ok(doc)
    }

    /// Records the page title a doc window reported.
    /// A doc removed while its window is open is not re-added: the title is dropped.
    pub fn retitle(&self, doc: &DocRef, title: &str) -> Result<(), ServiceError> {
        match self.update(|lib| Ok(lib.retitled(doc, title)?)) {
            Err(ServiceError::Library(_)) => Ok(()),
            other => other,
        }
    }

    /// Records that a doc window opened or closed, for restore on next start.
    pub fn set_open(&self, doc: &DocRef, open: bool) -> Result<(), ServiceError> {
        match self.update(|lib| Ok(lib.set_open(doc, open)?)) {
            Err(ServiceError::Library(_)) => Ok(()),
            other => other,
        }
    }

    /// The docs whose windows were open at the last quit.
    pub fn to_restore(&self) -> Vec<DocRef> {
        self.lock().open_docs()
    }

    pub fn pin(&self, doc: &DocRef, pinned: bool) -> Result<(), ServiceError> {
        self.update(|lib| Ok(lib.pin(doc, pinned)?))
    }

    pub fn remove(&self, doc: &DocRef) -> Result<(), ServiceError> {
        self.update(|lib| Ok(lib.remove(doc)?))
    }

    /// The navigation hook: true loads the URL in the doc window. Off-site https
    /// goes to the system browser; everything else is refused. An opener
    /// failure is logged and the navigation is still refused.
    pub fn navigate(&self, url: &Url) -> bool {
        let verdict = decide(url, &self.policy);
        eprintln!("doc-view-gui: nav {verdict:?} {}", redact(url));
        match verdict {
            NavDecision::Allow => true,
            NavDecision::OpenExternal => {
                // Log the redacted URL and the reason only: the error's own
                // text carries the full URL, which may hold a sign-in code.
                if let Err(e) = self.opener.open_external(url) {
                    eprintln!("doc-view-gui: open {} failed: {}", redact(url), e.reason);
                }
                false
            }
            NavDecision::Deny => false,
        }
    }

    fn update(
        &self,
        f: impl FnOnce(&Library) -> Result<Library, ServiceError>,
    ) -> Result<(), ServiceError> {
        let mut guard = self.lock();
        let next = f(&guard)?;
        self.store.save(&next)?;
        *guard = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doc_view_app::{ArtifactId, OpenError};
    use std::cell::RefCell;

    const LINK: &str = "https://claude.ai/artifact/Ef5tMy6SsCxptofHMXDPwA";

    #[derive(Default)]
    struct MemStore {
        saved: RefCell<Option<Library>>,
        fail_save: bool,
        initial: Option<Result<Library, StoreError>>,
    }
    impl LibraryStore for &MemStore {
        fn load(&self) -> Result<Library, StoreError> {
            self.initial
                .clone()
                .unwrap_or_else(|| Ok(Library::default()))
        }
        fn save(&self, library: &Library) -> Result<(), StoreError> {
            if self.fail_save {
                return Err(StoreError::Io("disk full".into()));
            }
            *self.saved.borrow_mut() = Some(library.clone());
            Ok(())
        }
    }

    #[derive(Default)]
    struct Spy {
        opened: RefCell<Vec<String>>,
        fail: bool,
    }
    impl Opener for &Spy {
        fn open_external(&self, url: &Url) -> Result<(), OpenError> {
            self.opened.borrow_mut().push(url.to_string());
            if self.fail {
                return Err(OpenError {
                    url: url.to_string(),
                    reason: "no browser".into(),
                });
            }
            Ok(())
        }
    }

    fn policy() -> NavPolicy {
        NavPolicy::new(["claude.ai", "*.claude.ai"]).expect("policy")
    }

    fn doc() -> DocRef {
        DocRef::Live(ArtifactId::Short("Ef5tMy6SsCxptofHMXDPwA".into()))
    }

    fn url(s: &str) -> Url {
        Url::parse(s).expect("url")
    }

    // `Service` holds the ports by value; tests pass references to inspect them afterwards.
    fn service<'a>(
        store: &'a MemStore,
        spy: &'a Spy,
    ) -> Result<Service<&'a MemStore, &'a Spy>, StoreError> {
        Service::new(store, spy, policy())
    }

    #[test]
    fn redact_drops_query_fragment_and_foreign_paths() {
        assert_eq!(
            redact(&url("https://claude.ai/login?code=SECRET#frag")),
            "https://claude.ai/login"
        );
        assert_eq!(
            redact(&url("https://accounts.example.com/cb?token=SECRET")),
            "https://accounts.example.com/..."
        );
    }

    #[test]
    fn open_parses_records_and_saves() {
        let (store, spy) = (MemStore::default(), Spy::default());
        let svc = service(&store, &spy).expect("new");
        assert_eq!(svc.open(LINK, 5), Ok(doc()));
        assert_eq!(svc.library().entries().len(), 1);
        assert_eq!(store.saved.borrow().as_ref(), Some(&svc.library()));
    }

    #[test]
    fn open_rejects_bad_links_without_touching_the_library() {
        let (store, spy) = (MemStore::default(), Spy::default());
        let svc = service(&store, &spy).expect("new");
        assert!(matches!(
            svc.open("https://evil.com/artifact/Ef5tMy6SsCxptofHMXDPwA", 1),
            Err(ServiceError::Link(_))
        ));
        assert!(svc.library().entries().is_empty());
        assert!(store.saved.borrow().is_none());
    }

    #[test]
    fn failed_save_leaves_memory_unchanged() {
        let (store, spy) = (
            MemStore {
                fail_save: true,
                ..MemStore::default()
            },
            Spy::default(),
        );
        let svc = service(&store, &spy).expect("new");
        assert!(matches!(svc.open(LINK, 1), Err(ServiceError::Store(_))));
        assert!(svc.library().entries().is_empty());
    }

    #[test]
    fn corrupt_store_fails_startup() {
        let store = MemStore {
            initial: Some(Err(StoreError::Corrupt("x".into()))),
            ..MemStore::default()
        };
        assert!(service(&store, &Spy::default()).is_err());
    }

    #[test]
    fn retitle_pin_and_remove() {
        let (store, spy) = (MemStore::default(), Spy::default());
        let svc = service(&store, &spy).expect("new");
        svc.open(LINK, 1).expect("open");
        svc.retitle(&doc(), "Design").expect("retitle");
        assert_eq!(svc.library().entries()[0].title, "Design");
        svc.pin(&doc(), true).expect("pin");
        assert!(svc.library().entries()[0].pinned);
        svc.remove(&doc()).expect("remove");
        assert!(svc.library().entries().is_empty());
        svc.retitle(&doc(), "Late title")
            .expect("ignored, not an error");
        assert!(
            svc.library().entries().is_empty(),
            "removed doc is not resurrected by a title change"
        );
        assert!(matches!(svc.remove(&doc()), Err(ServiceError::Library(_))));
        assert!(matches!(
            svc.pin(&doc(), true),
            Err(ServiceError::Library(_))
        ));
    }

    #[test]
    fn open_flags_drive_restore_and_removed_docs_are_ignored() {
        let (store, spy) = (MemStore::default(), Spy::default());
        let svc = service(&store, &spy).expect("new");
        svc.open(LINK, 1).expect("open");
        assert!(svc.to_restore().is_empty());
        svc.set_open(&doc(), true).expect("set");
        assert_eq!(svc.to_restore(), vec![doc()]);
        svc.set_open(&doc(), false).expect("clear");
        assert!(svc.to_restore().is_empty());
        svc.remove(&doc()).expect("remove");
        svc.set_open(&doc(), true)
            .expect("removed doc: ignored, not an error");
        assert!(svc.library().entries().is_empty());
    }

    #[test]
    fn reopening_a_removed_docs_visible_window_restores_it() {
        let (store, spy) = (MemStore::default(), Spy::default());
        let svc = service(&store, &spy).expect("new");
        svc.open(LINK, 1).expect("open");
        svc.set_open(&doc(), true).expect("window opened");
        svc.remove(&doc())
            .expect("removed while its window is visible");
        assert!(svc.to_restore().is_empty(), "no row, nothing to restore");
        // The same link is opened again: the window is focused and re-marked open.
        svc.open(LINK, 2).expect("reopen");
        svc.set_open(&doc(), true).expect("focus re-marks open");
        assert_eq!(svc.to_restore(), vec![doc()]);
        assert_eq!(svc.library().entries().len(), 1);
    }

    #[test]
    fn navigation_allows_claude_and_sends_other_https_to_the_browser() {
        let (store, spy) = (MemStore::default(), Spy::default());
        let svc = service(&store, &spy).expect("new");
        assert!(svc.navigate(&url("https://claude.ai/artifact/x")));
        assert!(spy.opened.borrow().is_empty());
        assert!(!svc.navigate(&url("https://example.org/page")));
        assert_eq!(*spy.opened.borrow(), ["https://example.org/page"]);
    }

    #[test]
    fn denied_navigation_never_reaches_the_opener() {
        let (store, spy) = (MemStore::default(), Spy::default());
        let svc = service(&store, &spy).expect("new");
        for u in [
            "http://claude.ai/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://u:p@claude.ai/",
        ] {
            assert!(!svc.navigate(&url(u)), "{u}");
        }
        assert!(spy.opened.borrow().is_empty());
    }

    #[test]
    fn opener_failure_still_refuses_the_navigation() {
        let (store, spy) = (
            MemStore::default(),
            Spy {
                fail: true,
                ..Spy::default()
            },
        );
        let svc = service(&store, &spy).expect("new");
        assert!(!svc.navigate(&url("https://example.org/")));
    }
}
