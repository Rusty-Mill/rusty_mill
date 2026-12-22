#![cfg(feature = "sqlite")]

//! The sqlx-backed SQLite driver and `rusty_sqlite` (rusqlite) must link the
//! same fixed bundled engine and share WAL data. Lives here, not in
//! `rusty_sqlite`, so that crate needs no sqlx or tokio (card #1307).

use rusty_db::prelude::*;
use rusty_sqlite::Connection as Rusqlite;

#[rusty_tokio::test]
async fn sqlx_and_rusqlite_share_patched_bundled_sqlite() -> rusty_db::Result<()> {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("shared.db");
    let rusqlite = Rusqlite::open(&path).expect("open");
    assert!(rusty_sqlite::rusqlite::version_number() >= 3_054_000);
    rusqlite
        .as_raw()
        .execute_batch(
            "CREATE TABLE shared (value TEXT NOT NULL); INSERT INTO shared VALUES ('rusqlite');",
        )
        .expect("seed");

    let engine = SqliteDriver::engine(&format!("sqlite://{}", path.display())).await?;
    let mut conn = engine.connect().await?;
    let version: String = conn
        .fetch_one("SELECT sqlite_version()", &[])
        .await?
        .get(0)?;
    assert_eq!(version, rusty_sqlite::rusqlite::version());
    let value: String = conn
        .fetch_one("SELECT value FROM shared", &[])
        .await?
        .get(0)?;
    assert_eq!(value, "rusqlite");
    conn.execute("INSERT INTO shared VALUES ('sqlx')", &[])
        .await?;
    assert!(conn
        .execute("INSERT INTO shared VALUES (NULL)", &[])
        .await
        .is_err());
    let count: i64 = rusqlite
        .as_raw()
        .query_row("SELECT COUNT(*) FROM shared", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 2);
    Ok(())
}
