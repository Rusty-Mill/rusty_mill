use rusty_vmd::{spawn_watch, ChangeKind, Differ, DocPath, DocStore, Error, MemStore};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_millis(5);
const PATIENCE: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(100);

#[test]
fn a_write_after_subscribing_arrives_and_the_baseline_does_not() {
    let store = Arc::new(Mutex::new(MemStore::new()));
    let write = |path: &str| {
        let path = DocPath::parse(path).unwrap();
        store.lock().unwrap().write(&path, "x", None, 1).unwrap();
    };
    write("old.md");
    let (watched, mut differ) = (store.clone(), Differ::new());
    let sub = spawn_watch(EVERY, move || differ.poll(&*watched.lock().unwrap())).unwrap();
    write("new.md");
    let change = sub.changes().recv_timeout(PATIENCE).unwrap().unwrap();
    assert_eq!(change.path.as_str(), "new.md");
    assert_eq!(change.kind, ChangeKind::Created);
    assert_eq!(
        sub.changes().recv_timeout(QUIET),
        Err(RecvTimeoutError::Timeout)
    );
}

#[test]
fn a_failure_is_sent_once_and_again_after_recovering() {
    let next: Arc<Mutex<Result<Vec<u8>, Error>>> = Arc::new(Mutex::new(Ok(vec![])));
    let source = next.clone();
    let sub = spawn_watch(EVERY, move || source.lock().unwrap().clone()).unwrap();
    let gone = Error::Io("gone".into());
    for _ in 0..2 {
        *next.lock().unwrap() = Err(gone.clone());
        assert_eq!(sub.changes().recv_timeout(PATIENCE), Ok(Err(gone.clone())));
        assert!(sub.changes().recv_timeout(QUIET).is_err(), "not repeated");
        *next.lock().unwrap() = Ok(vec![]);
        std::thread::sleep(QUIET);
    }
}

#[test]
fn a_bad_baseline_or_zero_interval_is_refused() {
    let zero = spawn_watch::<u8>(Duration::ZERO, || Ok(vec![]));
    assert!(matches!(zero, Err(Error::Unsupported(_))));
    let broken = spawn_watch::<u8>(EVERY, || Err(Error::Io("gone".into())));
    assert_eq!(broken.unwrap_err(), Error::Io("gone".into()));
}

#[test]
fn dropping_stops_the_thread_without_waiting_out_the_interval() {
    let held = Arc::new(());
    let inside = held.clone();
    let poll = move || {
        let _keep = &inside;
        Ok(Vec::<u8>::new())
    };
    let sub = spawn_watch(Duration::from_secs(3600), poll).unwrap();
    let started = Instant::now();
    drop(sub);
    assert!(started.elapsed() < PATIENCE);
    assert_eq!(Arc::strong_count(&held), 1, "the thread has finished");
}

#[test]
fn a_panicking_poll_disconnects_the_channel() {
    let mut first = true;
    let sub = spawn_watch::<u8>(EVERY, move || {
        assert!(std::mem::take(&mut first), "boom");
        Ok(vec![])
    })
    .unwrap();
    assert_eq!(
        sub.changes().recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected)
    );
}
