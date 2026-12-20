//! Containment of sqlx's tokio requirement (ADR-0015, card #413).
//!
//! sqlx panics without a tokio `Handle`. Rather than force every caller and
//! test onto tokio, each driver runs its sqlx work on one private runtime
//! owned by this crate and hands results back over `rusty_tokio` channels.
//! Callers only ever await `rusty_tokio`-compatible futures.
//!
//! Cancellation matches an ordinary future: dropping a bridged call aborts
//! its task, which drops (and so returns or discards) the connection it held.

use std::future::Future;
use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use rusty_db_core::{
    Connection, Dialect, Driver, Error, Executor, PoolStats, Result, Row, TableSchema, Value,
};
use rusty_stream::{BoxFuture, BoxStream, StreamExt};
use rusty_tokio::sync::{mpsc, oneshot};
use tokio::runtime::{Handle, Runtime};

static RUNTIME: LazyLock<std::result::Result<Runtime, String>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("rusty-db-sqlx")
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
});

fn handle() -> Result<&'static Handle> {
    match &*RUNTIME {
        Ok(rt) => Ok(rt.handle()),
        Err(e) => Err(Error::Connection(format!(
            "database runtime failed to start: {e}"
        ))),
    }
}

/// Drops `value` with the private runtime entered: sqlx types spawn from
/// `Drop` and would panic on a caller thread with no tokio context.
fn drop_in_runtime<T>(value: T) {
    let _guard = handle().ok().map(Handle::enter);
    drop(value);
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A task result that drops with the private runtime entered, wherever it
/// is dropped: a result buffered in the channel when the caller cancels is
/// destroyed by the receiver on the caller's thread, which would otherwise
/// run sqlx destructors outside the runtime.
struct InRuntime<T>(Option<T>);

impl<T> InRuntime<T> {
    fn into_inner(mut self) -> Option<T> {
        self.0.take()
    }
}

impl<T> Drop for InRuntime<T> {
    fn drop(&mut self) {
        if let Some(value) = self.0.take() {
            drop_in_runtime(value);
        }
    }
}

type Reply<T> = oneshot::Receiver<InRuntime<Result<T>>>;

/// Spawns `fut` on the private runtime; its result arrives on the receiver.
fn dispatch<T, F>(fut: F) -> Result<(Reply<T>, tokio::task::JoinHandle<()>)>
where
    T: Send + 'static,
    F: Future<Output = Result<T>> + Send + 'static,
{
    let (tx, rx) = oneshot::channel();
    let task = handle()?.spawn(async move {
        let _ = tx.send(InRuntime(Some(fut.await)));
    });
    Ok((rx, task))
}

/// Runs `fut` on the private runtime and awaits its result from any
/// executor. Dropping the returned future aborts the task.
pub async fn run<T, F>(fut: F) -> Result<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T>> + Send + 'static,
{
    let (rx, task) = dispatch(fut)?;
    let _abort = AbortOnDrop(task.abort_handle());
    match rx.await {
        Ok(reply) => reply
            .into_inner()
            .unwrap_or_else(|| Err(Error::Connection("database reply was empty".into()))),
        Err(_) => Err(Error::Connection(
            "database task was aborted or panicked".into(),
        )),
    }
}

/// A driver whose every call runs on the private runtime.
pub struct Bridge<D: Driver + 'static>(Option<Arc<D>>);

impl<D: Driver + 'static> Bridge<D> {
    /// Builds the inner driver (e.g. opens the sqlx pool) on the runtime.
    pub async fn build<F>(fut: F) -> Result<Self>
    where
        F: Future<Output = Result<D>> + Send + 'static,
    {
        Ok(Self(Some(Arc::new(run(fut).await?))))
    }

    fn inner(&self) -> &Arc<D> {
        // `None` only after `Drop` has taken it.
        self.0
            .as_ref()
            .unwrap_or_else(|| unreachable!("bridge used after drop"))
    }

    pub async fn connect(&self) -> Result<Box<dyn Connection>> {
        let inner = Arc::clone(self.inner());
        let conn = run(async move { inner.connect().await }).await?;
        Ok(Box::new(BridgedConnection(Some(conn))))
    }

    pub fn dialect(&self) -> &dyn Dialect {
        self.inner().dialect()
    }

    pub fn pool_stats(&self) -> PoolStats {
        self.inner().pool_stats()
    }

    pub async fn list_tables(&self) -> Result<Vec<String>> {
        let inner = Arc::clone(self.inner());
        run(async move { inner.list_tables().await }).await
    }

    pub async fn table_schema(&self, table: &str) -> Result<Option<TableSchema>> {
        let inner = Arc::clone(self.inner());
        let table = table.to_owned();
        run(async move { inner.table_schema(&table).await }).await
    }
}

impl<D: Driver + 'static> Drop for Bridge<D> {
    fn drop(&mut self) {
        if let Some(inner) = self.0.take() {
            drop_in_runtime(inner);
        }
    }
}

/// Implements `Driver` for a newtype over `Bridge<_>` (field `.0`).
#[macro_export]
macro_rules! delegate_driver {
    ($ty:ty) => {
        #[$crate::__async_trait]
        impl $crate::__Driver for $ty {
            async fn connect(&self) -> $crate::__Result<Box<dyn $crate::__Connection>> {
                self.0.connect().await
            }
            fn dialect(&self) -> &dyn $crate::__Dialect {
                self.0.dialect()
            }
            fn pool_stats(&self) -> $crate::__PoolStats {
                self.0.pool_stats()
            }
            async fn list_tables(&self) -> $crate::__Result<Vec<String>> {
                self.0.list_tables().await
            }
            async fn table_schema(
                &self,
                table: &str,
            ) -> $crate::__Result<Option<$crate::__TableSchema>> {
                self.0.table_schema(table).await
            }
        }
    };
}

#[doc(hidden)]
pub use async_trait::async_trait as __async_trait;
#[doc(hidden)]
pub use rusty_db_core::{
    Connection as __Connection, Dialect as __Dialect, Driver as __Driver, PoolStats as __PoolStats,
    Result as __Result, TableSchema as __TableSchema,
};

/// Holds a connection inside a bridged task. If the task is cancelled
/// while the guard still owns it, the connection is closed, not returned to
/// the pool: it may be mid-query or inside a transaction begun with raw SQL,
/// and the next borrower must not inherit that state.
struct Discard(Option<Box<dyn Connection>>);

impl Drop for Discard {
    fn drop(&mut self) {
        let Some(conn) = self.0.take() else { return };
        match handle() {
            Ok(rt) => {
                rt.spawn(async move {
                    let _ = conn.close().await;
                });
            }
            Err(_) => drop_in_runtime(conn),
        }
    }
}

type Outcome<T> = (Option<Box<dyn Connection>>, Result<T>);

/// Runs `op` on the connection, handing it back unless `op` is cancelled.
async fn guarded<T, Op>(conn: Box<dyn Connection>, op: Op) -> Outcome<T>
where
    Op: for<'a> FnOnce(&'a mut Box<dyn Connection>) -> BoxFuture<'a, Result<T>>,
{
    let mut guard = Discard(Some(conn));
    let result = match guard.0.as_mut() {
        Some(conn) => op(conn).await,
        None => Err(lost()),
    };
    (guard.0.take(), result)
}

/// A connection whose calls run on the private runtime. The inner
/// connection moves into the task per call; a cancelled call drops it, so
/// later calls fail instead of reusing a connection left mid-query.
struct BridgedConnection(Option<Box<dyn Connection>>);

impl BridgedConnection {
    async fn with<T, Op>(&mut self, op: Op) -> Result<T>
    where
        T: Send + 'static,
        Op: for<'a> FnOnce(&'a mut Box<dyn Connection>) -> BoxFuture<'a, Result<T>>
            + Send
            + 'static,
    {
        let conn = self.0.take().ok_or_else(lost)?;
        let (conn, result) = run_outcome(guarded(conn, op)).await?;
        self.0 = conn;
        result
    }
}

/// Like `run`, for a task that hands the connection back with its result.
async fn run_outcome<T, F>(fut: F) -> Result<Outcome<T>>
where
    T: Send + 'static,
    F: Future<Output = Outcome<T>> + Send + 'static,
{
    run(async move { Ok(fut.await) }).await
}

impl Drop for BridgedConnection {
    fn drop(&mut self) {
        if let Some(conn) = self.0.take() {
            drop_in_runtime(conn);
        }
    }
}

#[async_trait]
impl Executor for BridgedConnection {
    async fn execute(&mut self, sql: &str, params: &[Value]) -> Result<u64> {
        let (sql, params) = (sql.to_owned(), params.to_vec());
        self.with(move |c| Box::pin(async move { c.execute(&sql, &params).await }))
            .await
    }

    async fn fetch_all(&mut self, sql: &str, params: &[Value]) -> Result<Vec<Row>> {
        let (sql, params) = (sql.to_owned(), params.to_vec());
        self.with(move |c| Box::pin(async move { c.fetch_all(&sql, &params).await }))
            .await
    }

    async fn fetch_optional(&mut self, sql: &str, params: &[Value]) -> Result<Option<Row>> {
        let (sql, params) = (sql.to_owned(), params.to_vec());
        self.with(move |c| Box::pin(async move { c.fetch_optional(&sql, &params).await }))
            .await
    }

    async fn execute_unprepared(&mut self, sql: &str) -> Result<u64> {
        let sql = sql.to_owned();
        self.with(move |c| Box::pin(async move { c.execute_unprepared(&sql).await }))
            .await
    }
}

fn lost() -> Error {
    Error::Connection("connection lost after a cancelled operation".into())
}

fn failed(err: Error) -> BoxStream<'static, Result<Row>> {
    let never: Option<Row> = None;
    rusty_stream::try_stream! {
        Err(err)?;
        if let Some(row) = never {
            yield row;
        }
    }
    .boxed()
}

/// Rows buffered between the runtime and the caller of a bridged stream.
const STREAM_BUFFER: usize = 32;

#[async_trait]
impl Connection for BridgedConnection {
    async fn close(mut self: Box<Self>) -> Result<()> {
        let Some(conn) = self.0.take() else {
            return Ok(());
        };
        run(async move { conn.close().await }).await
    }

    fn cached_statement_count(&self) -> usize {
        self.0.as_ref().map_or(0, |c| c.cached_statement_count())
    }

    fn fetch_stream(
        mut self: Box<Self>,
        sql: String,
        params: Vec<Value>,
    ) -> BoxStream<'static, Result<Row>> {
        let Some(conn) = self.0.take() else {
            return failed(lost());
        };
        let (tx, mut rx) = mpsc::channel::<Option<Result<Row>>>(STREAM_BUFFER);
        let task = handle().map(|h| {
            h.spawn(async move {
                let mut rows = conn.fetch_stream(sql, params);
                while let Some(item) = rows.next().await {
                    if tx.send(Some(item)).await.is_err() {
                        return;
                    }
                }
                if tx.send(None).await.is_err() {
                    return;
                }
                // Keep the connection checked out until the consumer drops
                // the stream (which aborts this task), as an unbridged
                // `fetch_stream` would.
                std::future::pending::<()>().await;
            })
        });
        let abort = task.map(|t| AbortOnDrop(t.abort_handle()));
        rusty_stream::try_stream! {
            let _abort = abort?;
            while let Some(Some(item)) = rx.recv().await {
                yield item?;
            }
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    /// Counts drops and sleeps forever in `fetch_all`, to test cancellation.
    struct Slow(Arc<AtomicUsize>);

    impl Drop for Slow {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl Executor for Slow {
        async fn execute(&mut self, _: &str, _: &[Value]) -> Result<u64> {
            Ok(7)
        }
        async fn fetch_all(&mut self, _: &str, _: &[Value]) -> Result<Vec<Row>> {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            Ok(Vec::new())
        }
        async fn fetch_optional(&mut self, _: &str, _: &[Value]) -> Result<Option<Row>> {
            Ok(None)
        }
    }

    static CLOSED: AtomicUsize = AtomicUsize::new(0);

    #[async_trait]
    impl Connection for Slow {
        async fn close(self: Box<Self>) -> Result<()> {
            CLOSED.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    fn bridged(drops: &Arc<AtomicUsize>) -> BridgedConnection {
        BridgedConnection(Some(Box::new(Slow(Arc::clone(drops)))))
    }

    #[rusty_tokio::test]
    async fn calls_run_and_return_the_connection() {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut conn = bridged(&drops);
        assert_eq!(conn.execute("x", &[]).await.ok(), Some(7));
        assert_eq!(conn.execute("x", &[]).await.ok(), Some(7));
        assert_eq!(drops.load(Ordering::SeqCst), 0);
    }

    #[rusty_tokio::test]
    async fn a_cancelled_call_drops_the_connection_and_later_calls_fail() {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut conn = bridged(&drops);
        let timed_out =
            rusty_tokio::time::timeout(Duration::from_millis(50), conn.fetch_all("x", &[])).await;
        assert!(timed_out.is_err());
        for _ in 0..100 {
            if drops.load(Ordering::SeqCst) == 1 {
                break;
            }
            rusty_tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        // Closed outright, not handed back to a pool with possible open state.
        assert_eq!(CLOSED.load(Ordering::SeqCst), 1);
        assert!(matches!(
            conn.execute("x", &[]).await,
            Err(Error::Connection(_))
        ));
    }

    /// Records whether the private runtime was entered when it dropped.
    struct Probe(Arc<AtomicUsize>);

    impl Drop for Probe {
        fn drop(&mut self) {
            if Handle::try_current().is_ok() {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    #[test]
    fn a_buffered_result_dropped_by_a_cancelled_caller_drops_inside_the_runtime() {
        let seen = Arc::new(AtomicUsize::new(0));
        let probe = Probe(Arc::clone(&seen));
        let (rx, task) = dispatch(async move { Ok(probe) }).unwrap();
        // Wait, outside any runtime, until the task has sent its result.
        handle().unwrap().block_on(task).unwrap();
        // The caller cancels now: the buffered result drops on this thread.
        assert!(Handle::try_current().is_err());
        drop(rx);
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dropping_a_connection_needs_no_runtime_on_the_caller() {
        let drops = Arc::new(AtomicUsize::new(0));
        drop(bridged(&drops));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}
