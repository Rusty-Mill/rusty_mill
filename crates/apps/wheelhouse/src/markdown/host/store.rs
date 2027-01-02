//! One fixed logical path per host. At most one worker is outstanding;
//! a newer request supersedes its answer without spawning a queue of reads.
use super::{Snapshot, project};
use rusty_vmd::{DocPath, DocStore, RevId};
use std::sync::Arc;

type Port = Arc<dyn DocStore + Send + Sync>;
#[derive(Clone)]
struct Version(RevId, String, Snapshot);

#[derive(Clone)]
pub(super) struct Request {
    port: Port,
    path: DocPath,
    cached: Option<Version>,
}

pub(super) struct Reply(Option<Version>);

impl Reply {
    pub fn failed() -> Self {
        Self(None)
    }
}

impl Request {
    pub fn run(self) -> Reply {
        Reply(self.load())
    }

    fn load(self) -> Option<Version> {
        let path = self.path.as_str();
        if !self.port.list(path).ok()?.contains(&self.path) {
            return None;
        }
        let doc = self.port.read(&self.path, None).ok()?;
        if doc.path != self.path {
            return None;
        }
        if let Some(old) = self.cached
            && (old.0, &old.1) == (doc.rev.id, &doc.rev.hash)
        {
            return Some(old);
        }
        Some(Version(
            doc.rev.id,
            doc.rev.hash,
            Snapshot(project(path, &doc.body).into()),
        ))
    }
}

pub(super) struct Source {
    request: Request,
    busy: bool,
    superseded: bool,
}

impl Source {
    pub fn new(port: Port, path: DocPath) -> Self {
        Self {
            request: Request {
                port,
                path,
                cached: None,
            },
            busy: false,
            superseded: false,
        }
    }
    pub fn request(&mut self) -> Option<Request> {
        self.superseded = self.busy;
        if self.busy {
            return None;
        }
        self.busy = true;
        Some(self.request.clone())
    }
    pub fn cancel(&mut self) {
        self.superseded = true;
    }
    pub fn accept(&mut self, reply: Reply) -> Option<Snapshot> {
        self.busy = false;
        if self.superseded {
            return None;
        }
        self.request.cached = reply.0;
        Some(
            self.request
                .cached
                .as_ref()
                .map_or_else(Snapshot::failed, |v| v.2.clone()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_vmd::{Document, Error, Rev, RevId, Ts};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Port(Mutex<Vec<String>>);
    impl DocStore for Port {
        fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
            self.0.lock().unwrap().push(format!("list {prefix}"));
            Ok(vec![DocPath::parse("a.md")?, DocPath::parse("bad.md")?])
        }
        fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
            assert_eq!(ts, None);
            self.0.lock().unwrap().push(format!("read {path}"));
            if path.as_str() == "bad.md" {
                return Err(Error::Unsupported("read"));
            }
            Ok(Document {
                path: path.clone(),
                body: "# Test".into(),
                rev: Rev::derived("# Test", 0),
            })
        }
        fn write(&mut self, _: &DocPath, _: &str, _: Option<RevId>, _: Ts) -> Result<Rev, Error> {
            panic!("read only")
        }
        fn history(&self, _: &DocPath) -> Result<Vec<Rev>, Error> {
            panic!("head only")
        }
    }

    #[test]
    fn list_then_head_only_and_reuse_the_same_revision() {
        let port = Arc::new(Port::default());
        let mut source = Source::new(port.clone(), DocPath::parse("a.md").unwrap());
        let first = source.request().unwrap().run();
        let page = source.accept(first).unwrap();
        let second = source.request().unwrap().run();
        assert!(Arc::ptr_eq(&page.0, &source.accept(second).unwrap().0));
        for path in ["missing.md", "bad.md"] {
            let mut s = Source::new(port.clone(), DocPath::parse(path).unwrap());
            let result = s.request().unwrap().run();
            assert!(result.0.is_none());
        }
        assert_eq!(
            *port.0.lock().unwrap(),
            [
                "list a.md",
                "read a.md",
                "list a.md",
                "read a.md",
                "list missing.md",
                "list bad.md",
                "read bad.md"
            ]
        );
    }

    #[test]
    fn refresh_coalesces_and_close_invalidates_the_worker() {
        let mut s = Source::new(Arc::new(Port::default()), DocPath::parse("a.md").unwrap());
        let request = s.request().unwrap();
        assert!(s.request().is_none());
        assert!(s.request().is_none());
        assert!(s.accept(request.run()).is_none());
        let new = s.request().unwrap();
        s.cancel();
        assert!(s.accept(new.run()).is_none());
    }
}
