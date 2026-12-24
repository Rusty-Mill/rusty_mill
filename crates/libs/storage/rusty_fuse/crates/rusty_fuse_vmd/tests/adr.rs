//! The ADR sync driver over a served store: files appear, change and disappear while
//! the mount's store stays the one a mount reads.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusty_fuse_vmd::{spawn_adr_sync, VmdAccess, VmdFs};
use rusty_json::Value;
use rusty_vmd::{Error, MemStore, Vmd};

fn export(files: &[(&str, &str)]) -> String {
    let mut list = Value::array();
    for (name, text) in files {
        let mut o = Value::object();
        o.insert("name", *name);
        o.insert("text", *text);
        list.push(o);
    }
    list.to_json_string()
}

fn opened(fs: &VmdFs<MemStore, MemStore>, path: &str) -> Result<String, Error> {
    fs.with_vmd(|v| v.open(path))?
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn files_appear_change_and_disappear_with_the_export() {
    let fs = Arc::new(VmdFs::new(Vmd::new(MemStore::new(), MemStore::new())));
    let upstream = Arc::new(Mutex::new(Ok(export(&[
        ("a.md", "one\n"),
        ("b.md", "two\n"),
    ]))));
    let source = upstream.clone();
    let fetch = move |_: &str| source.lock().expect("lock").clone();
    let _sync = spawn_adr_sync(
        fs.clone(),
        "p".into(),
        Duration::from_millis(20),
        fetch,
        || 1,
    )
    .expect("spawns");
    // The first sync ran before spawn returned: on open.
    assert_eq!(opened(&fs, "reports/adr/p/a.md").as_deref(), Ok("one\n"));
    assert_eq!(opened(&fs, "reports/adr/p/b.md").as_deref(), Ok("two\n"));

    *upstream.lock().expect("lock") = Ok(export(&[("a.md", "uno\n")]));
    wait_for("b.md to go", || opened(&fs, "reports/adr/p/b.md").is_err());
    wait_for("a.md to change", || {
        opened(&fs, "reports/adr/p/a.md").as_deref() == Ok("uno\n")
    });

    // An export that cannot be read keeps what is served.
    *upstream.lock().expect("lock") = Err(Error::Source("database locked".into()));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(opened(&fs, "reports/adr/p/a.md").as_deref(), Ok("uno\n"));
}

#[test]
fn dropping_the_subscription_stops_the_sync() {
    let fs = Arc::new(VmdFs::new(Vmd::new(MemStore::new(), MemStore::new())));
    let calls = Arc::new(Mutex::new(0_u32));
    let counted = calls.clone();
    let fetch = move |_: &str| {
        *counted.lock().expect("lock") += 1;
        Ok(export(&[]))
    };
    let sync =
        spawn_adr_sync(fs, "p".into(), Duration::from_millis(10), fetch, || 1).expect("spawns");
    std::thread::sleep(Duration::from_millis(60));
    drop(sync);
    let after = *calls.lock().expect("lock");
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(*calls.lock().expect("lock"), after);
    assert!(after >= 2);
}
