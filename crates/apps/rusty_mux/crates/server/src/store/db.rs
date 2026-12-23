//! The saved model as SQLite rows (C45; the engine's records before). Small
//! structured state only: screens and spools are files (rusty_term D76).
//!
//! A save replaces every row in one transaction, so a reader sees the old
//! model or the new one and a crash leaves one of them. Every read is
//! fallible: a bad row, id or layout is an `Err` the caller sets the store
//! aside for, never a panic.

use std::collections::BTreeMap;

use rusty_mux_core::{BlockId, SavedBlock, SavedSession, SavedWindow, SessionId, Size, WindowId};
use rusty_sqlite::Migrations;
use rusty_sqlite::rusqlite::{self, Connection, Row, params};
use rusty_uuid::Uuid;

use super::record::{Manifest, Started};
use crate::listing::Workspace;

/// The schema, by `PRAGMA user_version`. A newer file than this build knows
/// is refused, so an older server never writes into a newer layout.
pub(super) fn migrations() -> Migrations {
    Migrations::new().add(
        1,
        "sessions, windows, blocks",
        "CREATE TABLE sessions (
             id BLOB PRIMARY KEY, ord INTEGER NOT NULL, name TEXT NOT NULL,
             generated INTEGER NOT NULL, active BLOB) STRICT;
         CREATE TABLE windows (
             id BLOB PRIMARY KEY, session BLOB NOT NULL, ord INTEGER NOT NULL,
             name TEXT NOT NULL, layout TEXT, zoomed BLOB, focused BLOB) STRICT;
         CREATE TABLE blocks (
             id BLOB PRIMARY KEY, window BLOB NOT NULL, ord INTEGER NOT NULL,
             name TEXT NOT NULL, cols INTEGER NOT NULL, rows INTEGER NOT NULL,
             shell INTEGER NOT NULL, read_only INTEGER NOT NULL,
             program TEXT NOT NULL, cwd TEXT NOT NULL) STRICT;
         CREATE TABLE block_args (
             block BLOB NOT NULL, ord INTEGER NOT NULL, arg TEXT NOT NULL,
             PRIMARY KEY (block, ord)) STRICT;",
    )
}

fn q(e: rusqlite::Error) -> String {
    e.to_string()
}

fn uuid(bytes: Vec<u8>) -> Result<Uuid, String> {
    <[u8; 16]>::try_from(bytes.as_slice())
        .map(Uuid::from_bytes)
        .map_err(|_| format!("an id of {} bytes", bytes.len()))
}

fn opt_uuid(bytes: Option<Vec<u8>>) -> Result<Option<Uuid>, String> {
    bytes.map(uuid).transpose()
}

fn bytes(id: Uuid) -> [u8; 16] {
    *id.as_bytes()
}

/// Replaces the stored model with `manifest`. A block with no [`Started`]
/// (none should lack one) is saved as a shell.
pub(super) fn write(conn: &mut Connection, manifest: &Manifest) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    for table in ["block_args", "blocks", "windows", "sessions"] {
        tx.execute(&format!("DELETE FROM {table}"), [])?;
    }
    let shell = Started {
        shell: true,
        read_only: false,
        program: String::new(),
        args: Vec::new(),
        cwd: String::new(),
        workspace: Workspace::default(),
    };
    for (ord, s) in (0_i64..).zip(&manifest.saved.sessions) {
        tx.execute(
            "INSERT INTO sessions VALUES (?, ?, ?, ?, ?)",
            params![
                bytes(s.id.uuid()),
                ord,
                s.name,
                s.generated,
                s.active.map(|w| bytes(w.uuid()))
            ],
        )?;
        for (ord, w) in (0_i64..).zip(&s.windows) {
            // Floats (C42) are not stored: a float comes back detached, and
            // focus moves with it to a tile.
            let focused = w
                .focused
                .filter(|b| !w.floats.iter().any(|f| f.block == *b))
                .or_else(|| w.layout.as_ref().and_then(|l| l.blocks().first().copied()));
            tx.execute(
                "INSERT INTO windows VALUES (?, ?, ?, ?, ?, ?, ?)",
                params![
                    bytes(w.id.uuid()),
                    bytes(s.id.uuid()),
                    ord,
                    w.name,
                    // The model's text form, as `list` shows it.
                    w.layout.as_ref().map(ToString::to_string),
                    w.zoomed.map(|b| bytes(b.uuid())),
                    focused.map(|b| bytes(b.uuid())),
                ],
            )?;
            for (ord, b) in (0_i64..).zip(&w.blocks) {
                let st = manifest.started.get(&b.id).unwrap_or(&shell);
                tx.execute(
                    "INSERT INTO blocks VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    params![
                        bytes(b.id.uuid()),
                        bytes(w.id.uuid()),
                        ord,
                        b.name,
                        b.size.cols(),
                        b.size.rows(),
                        st.shell,
                        st.read_only,
                        st.program,
                        st.cwd
                    ],
                )?;
                for (ord, arg) in (0_i64..).zip(&st.args) {
                    tx.execute(
                        "INSERT INTO block_args VALUES (?, ?, ?)",
                        params![bytes(b.id.uuid()), ord, arg],
                    )?;
                }
            }
        }
    }
    tx.commit()
}

/// The stored model, sessions in creation order. Refuses an id, layout or
/// size that does not parse; [`rusty_mux_core::Mux::restore`] checks the rest.
pub(super) fn read(conn: &Connection) -> Result<Manifest, String> {
    let mut manifest = Manifest::default();
    let mut sessions = conn
        .prepare("SELECT id, name, generated, active FROM sessions ORDER BY ord, id")
        .map_err(q)?;
    let rows = sessions
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(q)?;
    for row in rows {
        let (id, name, generated, active): (Vec<u8>, String, bool, Option<Vec<u8>>) =
            row.map_err(q)?;
        let id = uuid(id)?;
        manifest.saved.sessions.push(SavedSession {
            id: SessionId::from_uuid(id),
            name,
            generated,
            active: opt_uuid(active)?.map(WindowId::from_uuid),
            windows: windows(conn, id, &mut manifest.started)?,
        });
    }
    Ok(manifest)
}

fn windows(
    conn: &Connection,
    session: Uuid,
    started: &mut BTreeMap<BlockId, Started>,
) -> Result<Vec<SavedWindow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, layout, zoomed, focused FROM windows
             WHERE session = ? ORDER BY ord, id",
        )
        .map_err(q)?;
    let rows = stmt
        .query_map([bytes(session)], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .map_err(q)?;
    let mut out = Vec::new();
    for row in rows {
        type W = (
            Vec<u8>,
            String,
            Option<String>,
            Option<Vec<u8>>,
            Option<Vec<u8>>,
        );
        let (id, name, layout, zoomed, focused): W = row.map_err(q)?;
        let id = uuid(id)?;
        let layout = layout
            .map(|text| text.parse().map_err(|_| format!("window {id}: bad layout")))
            .transpose()?;
        out.push(SavedWindow {
            id: WindowId::from_uuid(id),
            name,
            layout,
            zoomed: opt_uuid(zoomed)?.map(BlockId::from_uuid),
            focused: opt_uuid(focused)?.map(BlockId::from_uuid),
            floats: Vec::new(),
            blocks: blocks(conn, id, started)?,
        });
    }
    Ok(out)
}

fn blocks(
    conn: &Connection,
    window: Uuid,
    started: &mut BTreeMap<BlockId, Started>,
) -> Result<Vec<SavedBlock>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, cols, rows, shell, read_only, program, cwd FROM blocks
             WHERE window = ? ORDER BY ord, id",
        )
        .map_err(q)?;
    let rows = stmt
        .query_map([bytes(window)], |r: &Row| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u16>(2)?,
                r.get::<_, u16>(3)?,
                Started {
                    shell: r.get(4)?,
                    read_only: r.get(5)?,
                    program: r.get(6)?,
                    args: Vec::new(),
                    cwd: r.get(7)?,
                    workspace: Workspace::default(),
                },
            ))
        })
        .map_err(q)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, cols, rows, mut st) = row.map_err(q)?;
        let id = uuid(id)?;
        let size = Size::new(cols, rows).map_err(|e| format!("block {id}: {e}"))?;
        st.args = args(conn, id)?;
        let id = BlockId::from_uuid(id);
        started.insert(id, st);
        out.push(SavedBlock { id, name, size });
    }
    Ok(out)
}

fn args(conn: &Connection, block: Uuid) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT arg FROM block_args WHERE block = ? ORDER BY ord")
        .map_err(q)?;
    let rows = stmt.query_map([bytes(block)], |r| r.get(0)).map_err(q)?;
    rows.collect::<Result<_, _>>().map_err(q)
}

#[cfg(test)]
pub(super) fn memory() -> Connection {
    let mut conn = rusty_sqlite::Connection::open_in_memory().expect("in-memory db");
    conn.migrate(&migrations()).expect("schema");
    conn.into_raw()
}

#[cfg(test)]
mod tests {
    use rusty_mux_core::{Mux, Side};

    use super::*;

    pub(crate) fn manifest_of_two_sessions() -> Manifest {
        let mut mux = Mux::new();
        let s = mux.create_session("my work").unwrap();
        let w = mux.create_window(s, "").unwrap();
        let a = mux.create_block(w, Size::new(80, 24).unwrap()).unwrap();
        let b = BlockId::from_uuid(rusty_uuid::Uuid::new_v4());
        mux.split_block(b, a, Side::Down, Size::new(80, 11).unwrap())
            .unwrap();
        mux.rename(rusty_mux_core::EntityId::Block(b), "100% =\n\u{e9}")
            .unwrap();
        mux.create_session("empty").unwrap();
        let started = |shell, args: &[&str]| Started {
            shell,
            read_only: false,
            program: "/bin/sh".into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: "/home/a b".into(),
            workspace: Workspace::default(),
        };
        Manifest {
            saved: mux.save(),
            started: BTreeMap::from([(a, started(true, &[])), (b, started(false, &["-c", "x"]))]),
        }
    }

    #[test]
    fn round_trips_in_creation_order() {
        let manifest = manifest_of_two_sessions();
        let mut conn = memory();
        write(&mut conn, &manifest).unwrap();
        assert_eq!(read(&conn), Ok(manifest));
    }

    /// A workspace is a held directory handle: it is not stored, so it is
    /// unknown after a reload, never the last cwd.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_workspace_is_not_stored() {
        let mut manifest = manifest_of_two_sessions();
        let block = *manifest.started.keys().next().unwrap();
        let held = manifest.started.get_mut(&block).unwrap();
        held.workspace = Workspace::open(std::path::Path::new("/"));
        assert!(held.workspace().is_some());
        let mut conn = memory();
        write(&mut conn, &manifest).unwrap();
        assert_eq!(read(&conn).unwrap().started[&block].workspace(), None);
    }

    #[test]
    fn a_later_save_replaces_the_earlier_one() {
        let mut conn = memory();
        write(&mut conn, &manifest_of_two_sessions()).unwrap();
        write(&mut conn, &Manifest::default()).unwrap();
        assert_eq!(read(&conn), Ok(Manifest::default()));
    }

    #[test]
    fn refuses_a_layout_size_or_id_that_does_not_parse() {
        let mut conn = memory();
        write(&mut conn, &manifest_of_two_sessions()).unwrap();
        let bad = |sql: &str| {
            let mut conn = memory();
            write(&mut conn, &manifest_of_two_sessions()).unwrap();
            conn.execute(sql, []).unwrap();
            read(&conn)
        };
        assert!(bad("UPDATE windows SET layout = 'rows('").is_err());
        assert!(bad("UPDATE blocks SET cols = 0").is_err());
        assert!(bad("UPDATE blocks SET cols = 70000").is_err());
        assert!(bad("UPDATE sessions SET id = x'00' WHERE name = 'empty'").is_err());
    }

    /// D323: floats are not stored, so one comes back detached and focus
    /// leaves it for a tile, which restore needs.
    #[test]
    fn a_float_is_saved_as_a_detached_block_with_focus_on_a_tile() {
        use rusty_mux_core::FloatRect;
        let manifest = manifest_of_two_sessions();
        let mut mux = Mux::restore(manifest.saved.clone()).unwrap();
        let window = manifest.saved.sessions[0].windows[0].id;
        let float = mux.window(window).unwrap().blocks()[0];
        mux.place_float(float, FloatRect::new(10, 10, 40, 40).unwrap())
            .unwrap();
        mux.focus_block(float).unwrap();
        let saved = Manifest {
            saved: mux.save(),
            started: manifest.started.clone(),
        };
        let mut conn = memory();
        write(&mut conn, &saved).unwrap();
        let back = read(&conn).expect("restores");
        let restored = Mux::restore(back.saved).expect("a valid model");
        let w = restored.window(window).unwrap();
        assert!(w.floats().is_empty());
        assert!(w.detached().any(|b| b == float));
        assert_ne!(w.focused(), Some(float));
        assert!(w.focused().is_some());
    }
}
