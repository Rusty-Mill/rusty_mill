//! The pages of a store and the one that is open. No drawing, no windowing.

use rusty_vmd::{DocPath, DocStore, Error, RevId, Ts};

/// The page being edited, as last read or saved.
struct Open {
    path: DocPath,
    base: RevId,
    saved: String,
}

/// A store's pages.
pub struct Pages<S> {
    store: S,
    paths: Vec<DocPath>,
    open: Option<Open>,
}

impl<S: DocStore> Pages<S> {
    /// Lists `store`; nothing is open yet.
    pub fn new(store: S) -> Result<Self, Error> {
        let paths = store.list("")?;
        Ok(Self {
            store,
            paths,
            open: None,
        })
    }

    /// Every page, sorted.
    pub fn paths(&self) -> &[DocPath] {
        &self.paths
    }

    /// The open page's path.
    pub fn open(&self) -> Option<&DocPath> {
        self.open.as_ref().map(|o| &o.path)
    }

    /// The open page's line break: `\r\n` if it already uses it.
    pub fn newline(&self) -> &'static str {
        match self.open.as_ref().is_some_and(|o| o.saved.contains("\r\n")) {
            true => "\r\n",
            false => "\n",
        }
    }

    /// Whether `text` differs from the open page as last read or saved.
    pub fn dirty(&self, text: &str) -> bool {
        self.open.as_ref().is_some_and(|o| o.saved != text)
    }

    /// Opens the newest revision of `path` and returns its body. On an error
    /// the page that was open stays open.
    pub fn load(&mut self, path: &DocPath) -> Result<String, Error> {
        let paths = self.store.list("")?;
        let document = self.store.read(path, None);
        self.paths = paths;
        let document = document?;
        self.open = Some(Open {
            path: document.path,
            base: document.rev.id,
            saved: document.body.clone(),
        });
        Ok(document.body)
    }

    /// Writes `text` over the revision that was opened.
    ///
    /// # Errors
    /// [`Error::Conflict`] when the page has changed since; nothing is written.
    pub fn save(&mut self, text: &str, now: Ts) -> Result<(), Error> {
        let Some(open) = &mut self.open else {
            return Ok(());
        };
        let rev = self.store.write(&open.path, text, Some(open.base), now)?;
        open.base = rev.id;
        text.clone_into(&mut open.saved);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_vmd::MemStore;

    fn path(p: &str) -> DocPath {
        DocPath::parse(p).expect("path")
    }

    fn pages() -> Pages<MemStore> {
        let mut store = MemStore::new();
        store
            .write(&path("b.md"), "bee\r\n", None, 1)
            .expect("write");
        store.write(&path("a.md"), "ay\n", None, 1).expect("write");
        Pages::new(store).expect("list")
    }

    #[test]
    fn a_page_opens_saves_and_keeps_its_line_break() {
        let mut p = pages();
        assert_eq!(p.paths(), [path("a.md"), path("b.md")]);
        assert_eq!(p.open(), None);
        assert!(!p.dirty("anything"), "nothing is open");
        assert_eq!(p.load(&path("b.md")).expect("load"), "bee\r\n");
        assert_eq!(p.newline(), "\r\n");
        assert!(p.dirty("bee"));
        p.save("more\r\n", 2).expect("save");
        assert!(!p.dirty("more\r\n"));
        p.save("again\r\n", 3)
            .expect("the base moved with the save");
        p.load(&path("a.md")).expect("load");
        assert_eq!(p.newline(), "\n");
    }

    #[test]
    fn a_page_changed_elsewhere_is_not_overwritten() {
        let mut p = pages();
        p.load(&path("a.md")).expect("load");
        let head = p.store.read(&path("a.md"), None).expect("read").rev.id;
        p.store
            .write(&path("a.md"), "theirs", Some(head), 2)
            .expect("write");
        let refused = p.save("mine", 3);
        assert!(
            matches!(refused, Err(Error::Conflict { .. })),
            "{refused:?}"
        );
        assert!(p.dirty("mine"));
        let stored = p.store.read(&path("a.md"), None).expect("read");
        assert_eq!(stored.body, "theirs");
    }

    #[test]
    fn a_page_that_cannot_be_read_leaves_the_open_one() {
        let mut p = pages();
        p.load(&path("a.md")).expect("load");
        assert!(p.load(&path("gone.md")).is_err());
        assert_eq!(p.open(), Some(&path("a.md")));
    }
}
