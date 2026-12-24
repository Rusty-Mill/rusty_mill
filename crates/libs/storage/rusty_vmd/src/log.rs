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

    /// Appends `items` in order, evicting the oldest as each one is consumed, so
    /// neither the peak nor the retained storage grows with the batch.
    pub fn append(&mut self, items: impl IntoIterator<Item = T>) {
        for item in items {
            if self.items.len() == self.retention {
                self.items.pop_front();
                self.dropped += 1;
            }
            self.items.push_back(item);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_batch_never_holds_more_than_retention_plus_one() {
        let mut log = ChangeLog::new(2);
        log.append(0..1_000_000u64);
        assert_eq!(log.head(), Seq(1_000_000));
        assert_eq!(log.items.len(), 2);
        // VecDeque may round up its capacity, but never toward the batch size.
        assert!(
            log.items.capacity() <= 8,
            "capacity {}",
            log.items.capacity()
        );
        let kept: Vec<_> = log
            .since(Seq(999_998))
            .unwrap()
            .map(|(s, t)| (s.0, *t))
            .collect();
        assert_eq!(kept, [(999_999, 999_998), (1_000_000, 999_999)]);
    }

    #[test]
    fn a_batch_is_consumed_lazily() {
        let mut log = ChangeLog::new(1);
        let mut pulled = 0;
        let lazy = (0..5).inspect(|_| pulled += 1);
        log.append(lazy);
        assert_eq!(pulled, 5);
        assert!(log.items.capacity() <= 4);
    }
}
