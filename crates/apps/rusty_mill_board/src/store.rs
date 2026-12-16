//! The storage port and an in-memory adapter.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use uuid::Uuid;

use crate::domain::{BoardError, Card, Column, Event, Span, next_event_id};

/// Persistence for cards and their event log.
///
/// **A commit is a compare-and-swap**: `replace` succeeds only if the stored card
/// is at `card.rev - 1`, else [`BoardError::Conflict`]. The store assigns each
/// event's id as it records it, so ids are in the order events were recorded.
///
/// What else a commit promises depends on the adapter. [`MemStore`] records the
/// card and its event in one step under its lock, so they become visible together
/// and event order is commit order. [`crate::tick::TickStore`] writes the card to
/// rusty_tick first and records the event after it: a reader can see the card
/// before its event, events live only as long as the process (rusty_tick keeps no
/// change log), and one commit may take more than one fenced step (`card_plan`),
/// so the revision it returns can be ahead of `card.rev`.
pub trait Store: Send + Sync {
    /// One card.
    fn get(&self, id: Uuid) -> Result<Option<Card>, BoardError>;
    /// All cards, oldest first.
    fn list(&self) -> Result<Vec<Card>, BoardError>;
    /// Every card as [`Store::list`] returns it, but read only as far as a
    /// [`CardSummary`](crate::domain::CardSummary) needs: an adapter may leave the prompt,
    /// links and comments empty. Only for listings that return summaries; never write one
    /// of these cards back. This default is [`Store::list`].
    ///
    /// # Errors
    /// If the store fails.
    fn summaries(&self) -> Result<Vec<Card>, BoardError> {
        self.list()
    }
    /// The cards carrying `number`: normally one, more only if a number was edited by hand.
    /// This default scans [`Store::list`]; an adapter that can find a number directly
    /// overrides it, so a lookup by number does not grow with the board.
    ///
    /// # Errors
    /// If the store fails.
    fn numbered(&self, number: u64) -> Result<Vec<Card>, BoardError> {
        let mut cards = self.list()?;
        cards.retain(|c| c.number == Some(number));
        Ok(cards)
    }
    /// The cards in `columns`, read only as far as [`Store::summaries`] reads them: the queue
    /// scan of `card_take`. Never write one back. This default filters [`Store::summaries`];
    /// an adapter that can read a column directly overrides it.
    ///
    /// # Errors
    /// If the store fails.
    fn in_columns(&self, columns: &[Column]) -> Result<Vec<Card>, BoardError> {
        let mut cards = self.summaries()?;
        cards.retain(|c| columns.contains(&c.column));
        Ok(cards)
    }
    /// Whether this store keeps a card's [`MergeClose`](crate::domain::MergeClose) record,
    /// which `card_unclose` needs. The merge watch closes nothing in a store that does not,
    /// so no close is left that cannot be undone. Defaults to `false`: a store opts in.
    fn keeps_merge_record(&self) -> bool {
        false
    }
    /// Whether PR source history is committed atomically with its card and event.
    fn keeps_pr_source(&self) -> bool {
        false
    }
    /// Which of `ids` are cards on the board that are not Done. An id no longer on the board
    /// is not open. This default scans [`Store::list`]; an adapter that can read one card's
    /// state cheaply overrides it.
    ///
    /// # Errors
    /// If the store fails.
    fn open_among(&self, ids: &[Uuid]) -> Result<BTreeSet<Uuid>, BoardError> {
        if ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        Ok(self
            .list()?
            .into_iter()
            .filter(|c| c.column != Column::DONE && ids.contains(&c.id))
            .map(|c| c.id)
            .collect())
    }
    /// Commit a new card (rev 0) and its event. The event's `id` is ignored
    /// and assigned here. Returns the revision committed, which a later `replace`
    /// must follow: `card.rev`, or more when the adapter commits in several steps.
    fn insert(&self, card: &Card, event: Event) -> Result<u64, BoardError>;
    /// Commit the next revision of a card and its event (id assigned here).
    /// Returns the revision committed, as for `insert`.
    fn replace(&self, card: &Card, event: Event) -> Result<u64, BoardError>;
    /// Events with id greater than `after`, in commit order, at most `limit`.
    fn events_since(&self, after: Option<Uuid>, limit: usize) -> Result<Vec<Event>, BoardError>;
    /// The id of the newest committed event: a cursor that has seen everything so far.
    fn last_event_id(&self) -> Result<Option<Uuid>, BoardError>;
    /// Whether the event log holds `id`. A cursor it does not hold comes from before a
    /// restart (the log lives as long as the process) or from somewhere else, so the
    /// events after it cannot be known: the reader must re-read the board.
    ///
    /// # Errors
    /// If the store fails.
    fn holds_event(&self, id: Uuid) -> Result<bool, BoardError> {
        Ok(self
            .events_since(None, usize::MAX)?
            .iter()
            .any(|e| e.id == id))
    }
    /// Whether a comment keeps the `id` it was given. A store that saves comments as text,
    /// author and time only (the retired rusty_tick adapter) says no, so the board does not
    /// return an id that a later read would not show.
    fn keeps_comment_ids(&self) -> bool {
        true
    }
    /// Reserve a card number for `card`: one above `floor` that no reservation holds. A
    /// reservation is durable and never released, so no two cards get the same number,
    /// whichever boards share the store and whatever leaves the board meanwhile. Callers pass
    /// the highest number they know of, so numbers count up.
    fn reserve_number(&self, card: Uuid, floor: u64) -> Result<u64, BoardError>;
    /// The highest number reserved so far: where numbering resumes after a restart. Only a
    /// starting point, since [`Store::reserve_number`] never hands out a reserved number;
    /// this default of 0 is safe, if slow for an adapter that must skip every one.
    ///
    /// # Errors
    /// If the store fails.
    fn highest_reserved(&self) -> Result<u64, BoardError> {
        Ok(0)
    }
    /// `Err` once the store can no longer commit and must be reopened.
    ///
    /// # Errors
    /// [`BoardError::Storage`] naming why.
    fn health(&self) -> Result<(), BoardError> {
        Ok(())
    }
    /// Cards whose column changed during `span`, entering the board included. This
    /// default reads the event log, so it knows only what the log still holds;
    /// [`crate::tick::TickStore`] answers from rusty_tick's durable move history.
    ///
    /// # Errors
    /// If the store fails.
    fn moved_in(&self, span: Span) -> Result<BTreeSet<Uuid>, BoardError> {
        let mut last: BTreeMap<Uuid, Column> = BTreeMap::new();
        let mut moved = BTreeSet::new();
        for e in self.events_since(None, usize::MAX)? {
            let changed = last.get(&e.card) != Some(&e.column);
            if changed && span.contains(e.at_ms) {
                moved.insert(e.card);
            }
            last.insert(e.card, e.column);
        }
        Ok(moved)
    }
    /// Whether a committed card survives a restart. A write-ahead record, such as
    /// the inbox's Remediate card, is only worth writing to a store that says so.
    fn durable(&self) -> bool {
        false
    }
}

/// The committed state [`MemStore`] keeps: cards by id and the event log in
/// commit (= id) order. Mutated only under its lock.
#[derive(Default)]
struct Log {
    cards: BTreeMap<Uuid, Card>,
    events: Vec<Event>,
    /// The highest card number reserved.
    numbers: u64,
}

impl Log {
    /// Check a commit could apply: the card is new (`insert`) or exactly one revision ahead.
    ///
    /// # Errors
    /// [`BoardError::Conflict`] for a duplicate id or a stale revision, [`BoardError::NotFound`] for a missing card.
    fn check(&self, card: &Card, is_insert: bool) -> Result<(), BoardError> {
        crate::pr_source::check_commit(
            card,
            self.cards.get(&card.id),
            &self
                .cards
                .values()
                .filter(|c| card.pr_source.is_some() && c.pr_source.is_some())
                .cloned()
                .collect::<Vec<_>>(),
        )?;
        match (self.cards.get(&card.id), is_insert) {
            (Some(_), true) => Err(BoardError::Conflict),
            (None, true) => Ok(()),
            (None, false) => Err(BoardError::NotFound(card.id)),
            (Some(current), false) if current.rev + 1 == card.rev => Ok(()),
            (Some(_), false) => Err(BoardError::Conflict),
        }
    }

    /// The event as it will be committed: its id above every earlier one.
    fn stamp(&self, mut event: Event) -> Event {
        event.id = next_event_id(self.events.last().map(|e| e.id));
        event
    }

    /// Apply a checked commit.
    fn apply(&mut self, card: &Card, event: Event) {
        self.cards.insert(card.id, card.clone());
        self.events.push(event);
    }

    /// One card.
    fn get(&self, id: Uuid) -> Option<Card> {
        self.cards.get(&id).cloned()
    }

    /// All cards, oldest first.
    fn list(&self) -> Vec<Card> {
        let mut cards: Vec<_> = self.cards.values().cloned().collect();
        cards.sort_by_key(|c| (c.created_ms, c.id));
        cards
    }

    /// Events after `after`, up to `limit`. Binary search: the log is sorted by id.
    fn since(&self, after: Option<Uuid>, limit: usize) -> Vec<Event> {
        let start = after.map_or(0, |a| self.events.partition_point(|e| e.id <= a));
        self.events[start..].iter().take(limit).cloned().collect()
    }

    /// The newest event id.
    fn last_id(&self) -> Option<Uuid> {
        self.events.last().map(|e| e.id)
    }
}

/// In-memory store for tests and ephemeral boards.
#[derive(Default)]
pub struct MemStore {
    log: Mutex<Log>,
}

fn poisoned<T>(_: T) -> BoardError {
    BoardError::Storage("lock poisoned".into())
}

impl MemStore {
    fn commit(&self, card: &Card, event: Event, is_insert: bool) -> Result<(), BoardError> {
        let mut log = self.log.lock().map_err(poisoned)?;
        log.check(card, is_insert)?;
        let event = log.stamp(event);
        log.apply(card, event);
        Ok(())
    }
}

impl Store for MemStore {
    fn keeps_pr_source(&self) -> bool {
        true
    }
    fn keeps_merge_record(&self) -> bool {
        true
    }

    fn get(&self, id: Uuid) -> Result<Option<Card>, BoardError> {
        Ok(self.log.lock().map_err(poisoned)?.get(id))
    }

    fn list(&self) -> Result<Vec<Card>, BoardError> {
        Ok(self.log.lock().map_err(poisoned)?.list())
    }

    fn insert(&self, card: &Card, event: Event) -> Result<u64, BoardError> {
        self.commit(card, event, true).map(|()| card.rev)
    }

    fn replace(&self, card: &Card, event: Event) -> Result<u64, BoardError> {
        self.commit(card, event, false).map(|()| card.rev)
    }

    fn events_since(&self, after: Option<Uuid>, limit: usize) -> Result<Vec<Event>, BoardError> {
        Ok(self.log.lock().map_err(poisoned)?.since(after, limit))
    }

    fn last_event_id(&self) -> Result<Option<Uuid>, BoardError> {
        Ok(self.log.lock().map_err(poisoned)?.last_id())
    }

    fn holds_event(&self, id: Uuid) -> Result<bool, BoardError> {
        let log = self.log.lock().map_err(poisoned)?;
        Ok(log.events.binary_search_by_key(&id, |e| e.id).is_ok())
    }

    fn reserve_number(&self, _card: Uuid, floor: u64) -> Result<u64, BoardError> {
        let mut log = self.log.lock().map_err(poisoned)?;
        log.numbers = log.numbers.max(floor) + 1;
        Ok(log.numbers)
    }

    fn highest_reserved(&self) -> Result<u64, BoardError> {
        Ok(self.log.lock().map_err(poisoned)?.numbers)
    }
}

impl<T: Store + ?Sized> Store for Box<T> {
    fn get(&self, id: Uuid) -> Result<Option<Card>, BoardError> {
        (**self).get(id)
    }
    fn list(&self) -> Result<Vec<Card>, BoardError> {
        (**self).list()
    }
    fn numbered(&self, number: u64) -> Result<Vec<Card>, BoardError> {
        (**self).numbered(number)
    }
    fn summaries(&self) -> Result<Vec<Card>, BoardError> {
        (**self).summaries()
    }
    fn insert(&self, card: &Card, event: Event) -> Result<u64, BoardError> {
        (**self).insert(card, event)
    }
    fn replace(&self, card: &Card, event: Event) -> Result<u64, BoardError> {
        (**self).replace(card, event)
    }
    fn events_since(&self, after: Option<Uuid>, limit: usize) -> Result<Vec<Event>, BoardError> {
        (**self).events_since(after, limit)
    }
    fn last_event_id(&self) -> Result<Option<Uuid>, BoardError> {
        (**self).last_event_id()
    }
    fn holds_event(&self, id: Uuid) -> Result<bool, BoardError> {
        (**self).holds_event(id)
    }
    fn keeps_comment_ids(&self) -> bool {
        (**self).keeps_comment_ids()
    }
    fn reserve_number(&self, card: Uuid, floor: u64) -> Result<u64, BoardError> {
        (**self).reserve_number(card, floor)
    }
    fn highest_reserved(&self) -> Result<u64, BoardError> {
        (**self).highest_reserved()
    }
    fn in_columns(&self, columns: &[Column]) -> Result<Vec<Card>, BoardError> {
        (**self).in_columns(columns)
    }
    fn open_among(&self, ids: &[Uuid]) -> Result<BTreeSet<Uuid>, BoardError> {
        (**self).open_among(ids)
    }
    fn keeps_pr_source(&self) -> bool {
        (**self).keeps_pr_source()
    }
    fn keeps_merge_record(&self) -> bool {
        (**self).keeps_merge_record()
    }
    fn health(&self) -> Result<(), BoardError> {
        (**self).health()
    }
    fn durable(&self) -> bool {
        (**self).durable()
    }
    fn moved_in(&self, span: Span) -> Result<BTreeSet<Uuid>, BoardError> {
        (**self).moved_in(span)
    }
}
