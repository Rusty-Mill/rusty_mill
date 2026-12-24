//! A line command surface over [`UnionFs::pending`] and [`UnionFs::decide`],
//! for a CLI or chat prompt to drive: no I/O here, text in and text out.

use rusty_fuse::{Errno, NodeId, Writable};

use crate::{Placement, UnionFs};

impl<R: Writable, V: Writable> UnionFs<R, V> {
    /// Runs one prompt line and returns the text to show.
    ///
    /// - `list`: one `id<TAB>bytes<TAB>name` row per staged file, or `none`.
    ///   Names are escaped (`\n`, `\t`, `\\`, `\xNN` for control and
    ///   non-ASCII bytes), so one file is always one unambiguous row.
    /// - `place <id> real|virtual`: places that staged file.
    ///
    /// Anything else, or a refused placement, answers `error: ...`.
    #[must_use]
    pub fn prompt(&self, line: &str) -> String {
        match self.run(line) {
            Ok(text) => text,
            Err(e) => format!("error: {e}"),
        }
    }

    fn run(&self, line: &str) -> Result<String, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["list"] => self.list(),
            ["place", id, side] => self.place(id, side),
            _ => Err("expected `list` or `place <id> real|virtual`".into()),
        }
    }

    fn list(&self) -> Result<String, String> {
        let mut rows = self.pending().map_err(|e| e.to_string())?;
        if rows.is_empty() {
            return Ok("none".into());
        }
        rows.sort_by_key(|p| p.id);
        let lines: Vec<String> = rows
            .iter()
            .map(|p| format!("{}\t{}\t{}", p.id.get(), p.len, p.name.escape_ascii()))
            .collect();
        Ok(lines.join("\n"))
    }

    fn place(&self, id: &str, side: &str) -> Result<String, String> {
        let id = id
            .parse::<u64>()
            .ok()
            .and_then(NodeId::new)
            .ok_or_else(|| format!("bad id `{id}`"))?;
        let placement = match side {
            "real" => Placement::Real,
            "virtual" => Placement::Virtual,
            _ => return Err(format!("bad side `{side}`, expected real or virtual")),
        };
        self.decide(id, placement)
            .map_err(|e: Errno| e.to_string())?;
        Ok(format!("placed {} {side}", id.get()))
    }
}
