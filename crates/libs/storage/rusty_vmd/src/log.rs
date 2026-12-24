use std::collections::VecDeque;

/// Position in a [`ChangeLog`]: the number of the last entry a consumer has
/// seen. `Seq(0)` is the start, before the first entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seq(pub u64);

/// Why a cursor cannot be replayed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadCursor {
    /// Entries up to and including `through` were compacted away before the
    /// consumer saw them. It must resync from the store, then resume from
    /// [`ChangeLog::head`].
    Compacted { through: Seq },
    /// The cursor is past the newest entry (`head`): it came from another log.
    Ahead { head: Seq },
}

/// An ordered, numbered log of changes that consumers replay from their own
/// cursor (Mill Board #1961). Entries are numbered from 1 and never renumbered.
/// Memory is bounded: past `retention` entries the oldest are compacted, and a
/// consumer that fell behind gets [`BadCursor::Compacted`] rather than a gap.
/// No I/O and no threads: the owner appends, readers pass a cursor.
#[derive(Debug, Clone)]
pub struct ChangeLog<T> {
    items: VecDeque<T>,
    /// Entries compacted so far, so `items[0]` is entry `dropped + 1`.
    dropped: u64,
    retention: usize,
}

impl<T> ChangeLog<T> {
    /// An empty log keeping at most `retention` entries (at least one).
    pub fn new(retention: usize) -> Self {
        Self {
            items: VecDeque::new(),
            dropped: 0,
            retention: retention.max(1),
        }
    }

    /// Number of the newest entry; `Seq(0)` while the log is empty.
    pub fn head(&self) -> Seq {
        Seq(self.dropped + self.items.len() as u64)
    }

    /// Appends `items` in order and compacts to the retention limit.
    pub fn append(&mut self, items: impl IntoIterator<Item = T>) {
        self.items.extend(items);
        let excess = self.items.len().saturating_sub(self.retention);
        self.compact_through(Seq(self.dropped + excess as u64));
    }

    /// Drops entries up to and including `through` (clamped to the head).
    pub fn compact_through(&mut self, through: Seq) {
        let n = through.0.min(self.head().0).saturating_sub(self.dropped);
        self.items.drain(..n as usize);
        self.dropped += n;
    }

    /// The entries after `cursor`, oldest first, each with its number.
    ///
    /// # Errors
    /// [`BadCursor`] if `cursor` is before the compacted range or past the head.
    pub fn since(&self, cursor: Seq) -> Result<impl Iterator<Item = (Seq, &T)>, BadCursor> {
        if cursor.0 < self.dropped {
            return Err(BadCursor::Compacted {
                through: Seq(self.dropped),
            });
        }
        if cursor > self.head() {
            return Err(BadCursor::Ahead { head: self.head() });
        }
        let skip = (cursor.0 - self.dropped) as usize;
        let first = cursor.0 + 1;
        Ok((first..).map(Seq).zip(self.items.iter().skip(skip)))
    }
}
