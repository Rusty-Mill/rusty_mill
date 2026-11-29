//! The generic equivalent of `crate::production::ProductionStore` — the
//! same recipe (a composed store made durable via mmap, made safe for
//! concurrent reader/writer access via one global `RwLock`), generic over
//! any `Record`-implementing type instead of hardcoded to `Dog`. See
//! `crate::production`'s own module docs for why the concrete `Dog`
//! version is `RwLock<MmapAgeStore>`, not three literally nested types —
//! the same reasoning applies here: [`GenericProductionStore<S>`] wraps
//! whatever composed generic stack `S` already is (typically
//! [`super::mmap_store::GenericMmapStore`] with zero or more [`super::store::Reversed`]/
//! [`super::store::Symmetric`]/[`super::store::Indexed`]/[`super::store::Scanned`]
//! layers on top), rather than rebuilding storage internals itself.
//!
//! # Inherent methods, not trait impls — and why
//!
//! `crate::production::ProductionStore` implements two *existing*,
//! `Dog`-shaped traits (`DogStore`, `&mut self`; `ConcurrentStore`, `&self`)
//! because those traits already existed with fixed method names before it
//! was written. There is no such pre-existing pair of traits for a fully
//! generic store, and the generic query traits themselves (`GetById`/
//! `ScanField`/etc., `query.rs`) are deliberately single-owner-shaped —
//! `UpdateField::update` takes `&mut self`, which cannot be implemented by
//! a type meant to be shared across threads via `Arc` (the same reason
//! `DogStore::update_age`'s `&mut self` couldn't be reused for
//! `ConcurrentStore` either — see `src/concurrency/mod.rs`'s own module
//! docs). Rather than inventing a parallel `&self`-shaped trait per query
//! trait (`ConcurrentGetById`, `ConcurrentScanField`, ...), `GenericProductionStore`
//! exposes plain inherent `&self` methods, each generic over whatever
//! capability trait `S` happens to implement — the same effect, without
//! quadrupling the trait surface for a wrapper that only ever has one
//! real implementation strategy (take the lock, delegate).

use super::query::{
    AllIds, Children, Compact, Delete, Detach, FilterEq, ForEachRecord, GetById, Insert, Link,
    MultiLink, Neighbors, PageBy, Parent, RangeBy, Replace, ScanField, TryGetById, UpdateField,
};
use super::store::Flush;
use super::traits::{
    ChildOf, IndexedField, OrderedField, Record, ScannableField, SymmetricRelation,
};
use super::{
    CompactionReport, DeleteError, GuardedReplace, InsertError, LinkError, LinkOutcome, NotFound,
    ReplaceError,
};
use crate::durability::DurabilityError;
use std::sync::RwLock;

/// Message shared by every `.expect()` in this module — mirrors
/// `crate::production`'s own `LOCK_POISONED` constant and rationale: every
/// operation performed while holding the lock is infallible and never
/// panics under normal operation, so poisoning can only mean a prior
/// holder itself panicked, a genuinely exceptional condition this crate's
/// convention documents rather than propagates as a `Result`.
const LOCK_POISONED: &str =
    "RwLock poisoned: a prior holder panicked, which no operation here should ever do";

/// Wraps a composed generic store `S` in one `RwLock`, safe for sharing
/// across threads via `Arc` — the generic analogue of
/// `crate::production::ProductionStore`. See module docs for why its
/// methods are inherent rather than trait impls.
///
/// # Examples
///
/// Building your own domain means implementing [`super::traits::Record`]
/// (an id), plus [`super::traits::IndexedField`] and/or
/// [`super::traits::ScannableField`] for whichever fields need
/// equality-lookup or scan/update access — one zero-sized marker type per
/// field. See `crate::generic::order_customer` (behind the `research`
/// feature) for a larger, real reference domain (`Order`/`Customer`, a
/// directed relation, three scannable fields); this example is the
/// minimal shape, unconditionally available:
///
/// ```
/// use rusty_multimodal_db_engine::generic::mmap_store::GenericMmapStore;
/// use rusty_multimodal_db_engine::generic::production::GenericProductionStore;
/// use rusty_multimodal_db_engine::generic::traits::{IndexedField, Record, ScannableField, SchemaTag};
/// use serde::{Deserialize, Serialize};
/// use uuid::Uuid;
///
/// // `Serialize`/`Deserialize` are what let the store persist the whole
/// // record set next to its mmap file, so the pair of files reopens on
/// // its own (see `open_portable` below).
/// #[derive(Clone, Serialize, Deserialize)]
/// struct Widget {
///     id: Uuid,
///     category: u32,
///     price_cents: i64,
/// }
///
/// // One zero-sized marker per field this domain wants indexed/scannable
/// // access to — see `IndexedField`/`ScannableField`'s own doc comments
/// // for why a marker, not just the field's type, identifies each one.
/// struct Category;
/// struct Price;
///
/// impl Record for Widget {
///     type Id = Uuid;
///     fn id(&self) -> Uuid {
///         self.id
///     }
/// }
///
/// // The name the record blob's header carries, so a `.records` file
/// // written for some other type is refused by name instead of decoded
/// // as `Widget`s. Pick one that survives refactors: it is on-disk format.
/// impl SchemaTag for Widget {
///     const SCHEMA_TAG: &'static str = "doctest::Widget";
/// }
///
/// impl IndexedField<Category> for Widget {
///     type IndexValue = u32;
///     fn indexed_value(&self) -> &u32 {
///         &self.category
///     }
/// }
///
/// impl ScannableField<Price> for Widget {
///     type ScanValue = i64;
///     fn scannable_value(&self) -> i64 {
///         self.price_cents
///     }
///     fn set_scannable_value(&mut self, value: i64) {
///         self.price_cents = value;
///     }
/// }
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let dir = std::env::temp_dir().join(format!("generic_production_store_doctest_{}", std::process::id()));
/// std::fs::create_dir_all(&dir)?;
/// let path = dir.join("widgets.mmap");
///
/// let a = Uuid::from_u128(1);
/// let b = Uuid::from_u128(2);
/// let widgets = vec![
///     Widget { id: a, category: 10, price_cents: 500 },
///     Widget { id: b, category: 10, price_cents: 900 },
/// ];
///
/// // GenericMmapStore is the durable core; GenericProductionStore adds the
/// // RwLock that makes it safe to share across threads via Arc.
/// let core = GenericMmapStore::<Widget, Category, Price>::create(widgets, &path)?;
/// let store = GenericProductionStore::new(core);
///
/// assert_eq!(store.get::<Widget>(a).unwrap().price_cents, 500);
/// assert_eq!(store.filter_eq::<Widget, Category>(&10).len(), 2);
///
/// store.update::<Widget, Price>(a, 750)?;
/// assert_eq!(store.get::<Widget>(a).unwrap().price_cents, 750);
///
/// // The two files at `path` (`widgets.mmap` + `widgets.mmap.records`) are
/// // a complete store: reopen from the path alone, no records needed.
/// drop(store);
/// let reopened = GenericProductionStore::new(
///     GenericMmapStore::<Widget, Category, Price>::open_portable(&path)?,
/// );
/// assert_eq!(reopened.get::<Widget>(a).unwrap().price_cents, 750);
/// assert_eq!(reopened.get::<Widget>(b).unwrap().category, 10);
///
/// # std::fs::remove_dir_all(&dir).ok();
/// # Ok(())
/// # }
/// ```
pub struct GenericProductionStore<S> {
    inner: RwLock<S>,
}

impl<S> GenericProductionStore<S> {
    /// Wrap an already-constructed composed store `S`. Domain-specific
    /// `create`/`open` helpers (e.g.
    /// `order_customer::create_order_production_stack`) build `S` itself
    /// (which needs a filesystem path for its durable layer) and hand the
    /// result here — this type doesn't need to know about paths at all,
    /// only about wrapping whatever `S` already is.
    pub fn new(store: S) -> Self {
        Self {
            inner: RwLock::new(store),
        }
    }

    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn get<R>(&self, id: R::Id) -> Option<R>
    where
        R: Record,
        S: GetById<R>,
    {
        self.inner.read().expect(LOCK_POISONED).get(id)
    }

    /// The record with `id` through the fallible read path
    /// ([`TryGetById`], paged-records design §8.4): a read error is `Err`,
    /// never `None`.
    ///
    /// # Errors
    ///
    /// Whatever the store's read failed with.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn try_get<R>(&self, id: R::Id) -> Result<Option<R>, DurabilityError>
    where
        R: Record,
        S: TryGetById<R>,
    {
        self.inner.read().expect(LOCK_POISONED).try_get(id)
    }

    /// Every live record once, overlaid ([`ForEachRecord`]), under one
    /// read lock held for the whole pass.
    ///
    /// # Errors
    ///
    /// A read error from the store, or whatever `f` returned.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn for_each_overlaid<R>(
        &self,
        f: &mut dyn FnMut(R) -> Result<(), DurabilityError>,
    ) -> Result<(), DurabilityError>
    where
        R: Record,
        S: ForEachRecord<R>,
    {
        self.inner.read().expect(LOCK_POISONED).for_each_overlaid(f)
    }

    /// Every id this store holds for `R`, unspecified order —
    /// `SQL-FR-005`, ADR-0034, the same "for `R`" shape every other
    /// method here already takes.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn all_ids<R>(&self) -> Vec<R::Id>
    where
        R: Record,
        S: AllIds<R>,
    {
        self.inner.read().expect(LOCK_POISONED).all_ids()
    }

    /// How many ids [`Self::all_ids`] would return, without building the
    /// list — O(1) on the shipped stores (Tranche 5, D3).
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn id_count<R>(&self) -> usize
    where
        R: Record,
        S: AllIds<R>,
    {
        self.inner.read().expect(LOCK_POISONED).id_count()
    }

    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn filter_eq<R, Marker>(&self, value: &R::IndexValue) -> Vec<R::Id>
    where
        R: IndexedField<Marker>,
        S: FilterEq<R, Marker>,
    {
        self.inner.read().expect(LOCK_POISONED).filter_eq(value)
    }

    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn scan<R, Marker>(&self) -> Vec<R::ScanValue>
    where
        R: ScannableField<Marker>,
        S: ScanField<R, Marker>,
    {
        self.inner.read().expect(LOCK_POISONED).scan()
    }

    /// Takes the write lock (not read) — the concurrent-mutation analogue
    /// of `ConcurrentStore::update_age`.
    ///
    /// # Errors
    ///
    /// Returns [`NotFound`] if `id` has no record.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn update<R, Marker>(&self, id: R::Id, value: R::ScanValue) -> Result<(), NotFound<R::Id>>
    where
        R: ScannableField<Marker>,
        S: UpdateField<R, Marker>,
    {
        self.inner.write().expect(LOCK_POISONED).update(id, value)
    }

    /// Add one record at runtime (`INS-FR-005`, ADR-0046) under the
    /// write lock — the [`Self::update`] shape, for the record set
    /// rather than one field. See [`Insert`] and
    /// [`super::mmap_store::GenericMmapStore::insert`] for what `Ok`
    /// guarantees.
    ///
    /// # Errors
    ///
    /// Returns [`InsertError::Duplicate`] if the id already has a
    /// record, [`InsertError::Durability`] if the durable core could not
    /// persist it.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn insert<R>(&self, record: R) -> Result<(), InsertError<R::Id>>
    where
        R: Record,
        S: Insert<R>,
    {
        self.inner.write().expect(LOCK_POISONED).insert(record)
    }

    /// Replace one record whole at runtime (`REP-FR-004`, ADR-0049) under
    /// the write lock — see [`Replace`] and
    /// [`super::mmap_store::GenericMmapStore::replace`] for what `Ok`
    /// guarantees.
    ///
    /// # Errors
    ///
    /// Returns [`ReplaceError::NotFound`] if the id has no record,
    /// [`ReplaceError::Durability`] if the durable core could not
    /// persist the new version.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn replace<R>(&self, record: R) -> Result<(), ReplaceError<R::Id>>
    where
        R: Record,
        S: Replace<R>,
    {
        self.inner.write().expect(LOCK_POISONED).replace(record)
    }

    /// Replace one record whole **only if `guard` holds against the
    /// stored version** (`GRD-FR-001`, ADR-0054) — the read of the
    /// current record, the guard, and the write all happen under one
    /// acquisition of the write lock, so no other writer can slip between
    /// the comparison and the replacement: this is what makes a
    /// last-writer-wins merge (`guard` = "the stored `updated_at` is older
    /// than mine") atomic, where a client-side get-then-replace is not.
    /// Nothing is written when the guard does not hold.
    ///
    /// # Errors
    ///
    /// Returns [`ReplaceError::NotFound`] if the id has no record (the
    /// guard is never evaluated), [`ReplaceError::Durability`] if the
    /// durable core could not persist the new version.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn replace_if<R, F>(
        &self,
        record: R,
        guard: F,
    ) -> Result<GuardedReplace, ReplaceError<R::Id>>
    where
        R: Record,
        S: Replace<R> + GetById<R>,
        F: FnOnce(&R) -> bool,
    {
        let mut inner = self.inner.write().expect(LOCK_POISONED);
        let current = inner
            .get(record.id())
            .ok_or_else(|| ReplaceError::NotFound(record.id()))?;
        if !guard(&current) {
            return Ok(GuardedReplace::Refused);
        }
        inner.replace(record)?;
        Ok(GuardedReplace::Replaced)
    }

    /// Replace one record whole and return the version it replaced, both
    /// under one acquisition of the write lock (paged-records design §7.5):
    /// the old record is read once, through the fallible path, so a caller
    /// that needs it (rusty_tick's batch recovery view) does not read it
    /// again with a separate `get`.
    ///
    /// # Errors
    ///
    /// Returns [`ReplaceError::NotFound`] if the id has no record,
    /// [`ReplaceError::Durability`] if reading the old version failed or
    /// the durable core could not persist the new one. Nothing is written
    /// when reading the old version fails.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn replace_with_old<R>(&self, record: R) -> Result<R, ReplaceError<R::Id>>
    where
        R: Record,
        S: Replace<R> + TryGetById<R>,
    {
        let mut inner = self.inner.write().expect(LOCK_POISONED);
        let id = record.id();
        let old = inner.try_get(id)?.ok_or(ReplaceError::NotFound(id))?;
        inner.replace(record)?;
        Ok(old)
    }

    /// Remove one record at runtime (`DEL-FR-004`, ADR-0051) under the
    /// write lock — see [`Delete`] and
    /// [`super::mmap_store::GenericMmapStore::delete`] for what `Ok`
    /// guarantees.
    ///
    /// # Errors
    ///
    /// Returns [`DeleteError::NotFound`] if the id has no record,
    /// [`DeleteError::Durability`] if the tombstone could not be written.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn delete<R>(&self, id: R::Id) -> Result<(), DeleteError<R::Id>>
    where
        R: Record,
        S: Delete<R>,
    {
        self.inner.write().expect(LOCK_POISONED).delete(id)
    }

    /// Drop every edge touching `id` under `relation` (`DEL-FR-005`,
    /// ADR-0051) under the write lock — see [`Detach`].
    ///
    /// # Errors
    ///
    /// [`DeleteError`], as the layer reports it.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn detach<R>(&self, relation: &str, id: R::Id) -> Result<usize, DeleteError<R::Id>>
    where
        R: Record,
        S: Detach<R>,
    {
        self.inner
            .write()
            .expect(LOCK_POISONED)
            .detach(relation, id)
    }

    /// Compact every layer of the stack (`CMP-FR-005`, ADR-0052) under
    /// the write lock — every reader and writer waits for the duration;
    /// see [`Compact`] and [`super::mmap_store::GenericMmapStore::compact`].
    ///
    /// # Errors
    ///
    /// [`DurabilityError`], as the layers report it.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn compact(&self) -> Result<CompactionReport, DurabilityError>
    where
        S: Compact,
    {
        self.inner.write().expect(LOCK_POISONED).compact()
    }

    /// Add one edge to a single symmetric relation at runtime
    /// (`LNK-FR-008`, ADR-0047) under the write lock — see [`Link`].
    ///
    /// # Errors
    ///
    /// [`LinkError`], as the layer reports it.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn link<R, Marker>(&self, a: R::Id, b: R::Id) -> Result<LinkOutcome, LinkError<R::Id>>
    where
        R: SymmetricRelation<Marker>,
        S: Link<R, Marker>,
    {
        self.inner.write().expect(LOCK_POISONED).link(a, b)
    }

    /// Add one edge under a named relation at runtime (`LNK-FR-008`,
    /// ADR-0047) under the write lock — see [`MultiLink`].
    ///
    /// # Errors
    ///
    /// [`LinkError`], as the layer reports it.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn link_by_relation<R: Record>(
        &self,
        relation: &str,
        a: R::Id,
        b: R::Id,
    ) -> Result<LinkOutcome, LinkError<R::Id>>
    where
        S: MultiLink<R>,
    {
        self.inner
            .write()
            .expect(LOCK_POISONED)
            .link(relation, a, b)
    }

    /// # Errors
    ///
    /// Returns [`NotFound`] if `child_id` has no record.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn parent<C, Marker>(&self, child_id: C::Id) -> Result<Option<C::ParentId>, NotFound<C::Id>>
    where
        C: ChildOf<Marker>,
        S: Parent<C, Marker>,
    {
        self.inner.read().expect(LOCK_POISONED).parent(child_id)
    }

    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn children<P, C, Marker>(&self, parent_id: P::Id) -> Vec<C::Id>
    where
        P: Record,
        C: ChildOf<Marker, ParentId = P::Id>,
        S: Children<P, C, Marker>,
    {
        self.inner.read().expect(LOCK_POISONED).children(parent_id)
    }

    /// A symmetric relation — the generic analogue of `Dog::neighbors`.
    /// Added alongside the `Employee`-style third-domain validation round
    /// (`SERVER-QUERY-LAYER`): no domain wrapped in `GenericProductionStore`
    /// had ever needed `SymmetricRelation` before, so this method — and
    /// the `Reversed`-forwards-`Neighbors` impl it depends on when a
    /// domain also has a `ChildOf` relation — didn't exist until now.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn neighbors<R, Marker>(&self, id: R::Id) -> Vec<R::Id>
    where
        R: SymmetricRelation<Marker>,
        S: Neighbors<R, Marker>,
    {
        self.inner.read().expect(LOCK_POISONED).neighbors(id)
    }

    /// More than one named symmetric relation, keyed at runtime rather
    /// than by a compile-time `Marker` — `ENT2-FR-002`/`003` (ADR-0039).
    /// See [`super::query::MultiNeighbors`]'s own doc comment for why
    /// this is a separate mechanism from [`Self::neighbors`], not a
    /// generalization of it.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn neighbors_by_relation<R: Record>(&self, relation: &str, id: R::Id) -> Option<Vec<R::Id>>
    where
        S: super::query::MultiNeighbors<R>,
    {
        self.inner
            .read()
            .expect(LOCK_POISONED)
            .neighbors_by_relation(relation, id)
    }

    /// One ordered keyset page over `R`'s `Marker` field (`ORD-FR-002`,
    /// ADR-0059) — a range walk of the sorted index under the read lock;
    /// the ids strictly after `after`, ascending, at most `limit`.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn page_by<R, Marker>(&self, after: Option<(R::Key, R::Id)>, limit: usize) -> Vec<R::Id>
    where
        R: OrderedField<Marker>,
        S: PageBy<R, Marker>,
    {
        self.inner
            .read()
            .expect(LOCK_POISONED)
            .page_by(after, limit)
    }

    /// `PGD-FR-003` (ADR-0089): [`PageBy::page_by_desc`] under the read
    /// lock — [`Self::page_by`] walked backward.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn page_by_desc<R, Marker>(
        &self,
        before: Option<(R::Key, R::Id)>,
        limit: usize,
    ) -> Vec<R::Id>
    where
        R: OrderedField<Marker>,
        S: PageBy<R, Marker>,
    {
        self.inner
            .read()
            .expect(LOCK_POISONED)
            .page_by_desc(before, limit)
    }

    /// Every id in one key range of `R`'s `Marker` field (`QPR-FR-001`,
    /// ADR-0075) — a range walk of the sorted index under the read lock,
    /// ascending by `(key, id)`; [`Self::page_by`]'s twin with two bounds
    /// and no limit. An inverted range is empty, never a panic.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn range_by<R, Marker>(
        &self,
        lower: std::ops::Bound<(R::Key, R::Id)>,
        upper: std::ops::Bound<(R::Key, R::Id)>,
    ) -> Vec<R::Id>
    where
        R: OrderedField<Marker>,
        S: RangeBy<R, Marker>,
    {
        self.inner
            .read()
            .expect(LOCK_POISONED)
            .range_by(lower, upper)
    }

    /// [`Self::range_by`] with a budget (`QPB-FR-001`, ADR-0079) — the
    /// whole range if it holds at most `limit` ids, `None` otherwise,
    /// the walk abandoned at the first id past the budget, under the
    /// read lock.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn range_by_limited<R, Marker>(
        &self,
        lower: std::ops::Bound<(R::Key, R::Id)>,
        upper: std::ops::Bound<(R::Key, R::Id)>,
        limit: usize,
    ) -> Option<Vec<R::Id>>
    where
        R: OrderedField<Marker>,
        S: RangeBy<R, Marker>,
    {
        self.inner
            .read()
            .expect(LOCK_POISONED)
            .range_by_limited(lower, upper, limit)
    }

    /// How many ids lie in one key range of `R`'s `Marker` field
    /// (`QCW-FR-001`, ADR-0081) — [`Self::range_by`]'s length without
    /// the `Vec`, under the read lock.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn range_count<R, Marker>(
        &self,
        lower: std::ops::Bound<(R::Key, R::Id)>,
        upper: std::ops::Bound<(R::Key, R::Id)>,
    ) -> usize
    where
        R: OrderedField<Marker>,
        S: RangeBy<R, Marker>,
    {
        self.inner
            .read()
            .expect(LOCK_POISONED)
            .range_count(lower, upper)
    }

    /// The keys in one key range of `R`'s `Marker` field, ascending
    /// (`QKW-FR-001`, ADR-0082) — the walk yielding keys, under the read
    /// lock, no record read.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn range_keys<R, Marker>(
        &self,
        lower: std::ops::Bound<(R::Key, R::Id)>,
        upper: std::ops::Bound<(R::Key, R::Id)>,
    ) -> Vec<R::Key>
    where
        R: OrderedField<Marker>,
        S: RangeBy<R, Marker>,
    {
        self.inner
            .read()
            .expect(LOCK_POISONED)
            .range_keys(lower, upper)
    }

    /// `QRF-FR-001` (ADR-0087): [`RangeBy::range_fold`] under the read
    /// lock — the walk folded, nothing materialized.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn range_fold<R, Marker, B, F>(
        &self,
        lower: std::ops::Bound<(R::Key, R::Id)>,
        upper: std::ops::Bound<(R::Key, R::Id)>,
        init: B,
        f: F,
    ) -> B
    where
        R: OrderedField<Marker>,
        S: RangeBy<R, Marker>,
        F: FnMut(B, &R::Key) -> B,
    {
        self.inner
            .read()
            .expect(LOCK_POISONED)
            .range_fold(lower, upper, init, f)
    }

    /// How many edges `relation` holds (`CNT-FR-001`, ADR-0057) — one
    /// read under the lock, `None` for an unknown label.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn count_edges<R: Record>(&self, relation: &str) -> Option<usize>
    where
        S: super::query::MultiNeighbors<R>,
    {
        self.inner.read().expect(LOCK_POISONED).edge_count(relation)
    }

    /// The union of every named relation's neighbors — what a plain,
    /// relation-unfiltered lookup answers.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn all_neighbors<R: Record>(&self, id: R::Id) -> Vec<R::Id>
    where
        S: super::query::MultiNeighbors<R>,
    {
        self.inner.read().expect(LOCK_POISONED).all_neighbors(id)
    }

    /// Every relation label this store knows, unspecified order.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn relation_kinds<R: Record>(&self) -> Vec<String>
    where
        S: super::query::MultiNeighbors<R>,
    {
        self.inner.read().expect(LOCK_POISONED).relation_kinds()
    }

    /// Every id registered under `name` — a primary name or an alias,
    /// matched case- and whitespace-insensitively (`ENT3-FR-005`/`007`,
    /// ADR-0040). Normalization is [`super::store::NameIndex`]'s own;
    /// pass raw text. Zero, one, or many ids.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn find_by_name<R>(&self, name: &str) -> Vec<R::Id>
    where
        R: super::query::NameIndexed,
        S: super::query::FindByName<R>,
    {
        self.inner.read().expect(LOCK_POISONED).find_by_name(name)
    }

    /// Force the durable layer(s) inside `S` to physical disk. Takes the
    /// write lock, same rationale as `ProductionStore::flush`: a
    /// checkpoint wants a quiescent snapshot, not a value racing an
    /// in-flight write.
    ///
    /// # Errors
    ///
    /// Returns [`DurabilityError::Io`] if the flush syscall fails.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn flush(&self) -> Result<(), DurabilityError>
    where
        S: Flush,
    {
        self.inner.write().expect(LOCK_POISONED).flush()
    }

    /// Runs `f` with exclusive access to the wrapped store `S` held for
    /// `f`'s entire duration — the same internal lock every other method
    /// here already acquires and releases per call, exposed here as one
    /// continuous critical section spanning as many logical operations as
    /// `f` performs. The generic analogue of
    /// `crate::production::ProductionStore`'s own `TransactionalStore`
    /// impl — the real mechanism behind the server layer's
    /// `Request::Transaction` atomicity guarantee
    /// (`docs/design/SERVER-TRANSACTION-DESIGN.md`, ADR-0013). A plain
    /// inherent method, not a trait: every `*ConnectionStore` adapter that
    /// wraps `GenericProductionStore<S>` (`OrderConnectionStore`,
    /// `EmployeeConnectionStore`) is concretely typed over one specific
    /// `S`, not generic over it — unlike `server::dog::DogConnectionStore<S>`,
    /// there's no generic caller here needing a trait bound to reach this
    /// method through.
    ///
    /// # Panics
    ///
    /// Panics if the lock is poisoned — see `LOCK_POISONED`.
    pub fn with_exclusive<R>(&self, f: impl FnOnce(&mut S) -> R) -> R {
        let mut guard = self.inner.write().expect(LOCK_POISONED);
        f(&mut guard)
    }
}

// Uses `order_customer::{Order, ...}` as its concrete test fixture — see
// `mmap_store.rs`'s identical gating and comment for why.
#[cfg(all(test, feature = "research"))]
mod tests {
    use super::super::order_customer::{
        create_order_production_stack, open_order_production_stack, Amount, BelongsToCustomer,
        Customer, Order, OrderStatus, Status,
    };
    use super::*;

    fn sample() -> Vec<Order> {
        vec![
            Order {
                id: uuid::Uuid::from_u128(1),
                customer_id: uuid::Uuid::from_u128(100),
                amount_cents: 2_500,
                status: OrderStatus::Shipped,
                created_at_unix_ms: 1_000,
                discount_cents: 0,
            },
            Order {
                id: uuid::Uuid::from_u128(2),
                customer_id: uuid::Uuid::from_u128(100),
                amount_cents: 4_200,
                status: OrderStatus::Pending,
                created_at_unix_ms: 2_000,
                discount_cents: 0,
            },
        ]
    }

    #[test]
    fn get_filter_scan_update_parent_children_all_work_through_the_lock() {
        let dir = crate::test_support::fresh_temp_dir("generic_production_basic").unwrap();
        let path = dir.join("amount.mmap");
        let stack = create_order_production_stack(sample(), &path).unwrap();
        let store = GenericProductionStore::new(stack);

        assert_eq!(
            store
                .get::<Order>(uuid::Uuid::from_u128(1))
                .unwrap()
                .amount_cents,
            2_500
        );
        assert_eq!(
            store.filter_eq::<Order, Status>(&OrderStatus::Shipped),
            vec![uuid::Uuid::from_u128(1)]
        );
        let mut amounts = store.scan::<Order, Amount>();
        amounts.sort_unstable();
        assert_eq!(amounts, vec![2_500, 4_200]);

        store
            .update::<Order, Amount>(uuid::Uuid::from_u128(1), 9_000)
            .unwrap();
        assert_eq!(
            store
                .get::<Order>(uuid::Uuid::from_u128(1))
                .unwrap()
                .amount_cents,
            9_000
        );

        assert_eq!(
            store.parent::<Order, BelongsToCustomer>(uuid::Uuid::from_u128(1)),
            Ok(Some(uuid::Uuid::from_u128(100)))
        );
        let mut children =
            store.children::<Customer, Order, BelongsToCustomer>(uuid::Uuid::from_u128(100));
        children.sort();
        assert_eq!(
            children,
            vec![uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2)]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flush_then_reopen_sees_the_written_value() {
        let dir = crate::test_support::fresh_temp_dir("generic_production_roundtrip").unwrap();
        let path = dir.join("amount.mmap");

        {
            let stack = create_order_production_stack(sample(), &path).unwrap();
            let store = GenericProductionStore::new(stack);
            store
                .update::<Order, Amount>(uuid::Uuid::from_u128(2), 42_000)
                .unwrap();
            store.flush().unwrap();
        }

        let reopened_stack = open_order_production_stack(sample(), &path).unwrap();
        let reopened = GenericProductionStore::new(reopened_stack);
        assert_eq!(
            reopened
                .get::<Order>(uuid::Uuid::from_u128(2))
                .unwrap()
                .amount_cents,
            42_000
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `GRD-FR-001` (ADR-0054): the guard is evaluated against the stored
    /// record under the write lock — a holding guard replaces, a failing
    /// one writes nothing, an unknown id is `NotFound` with the guard
    /// never called.
    #[test]
    fn replace_if_replaces_only_when_the_guard_holds_against_the_stored_record() {
        let dir = crate::test_support::fresh_temp_dir("generic_production_replace_if").unwrap();
        let path = dir.join("amount.mmap");
        let stack = create_order_production_stack(sample(), &path).unwrap();
        let store = GenericProductionStore::new(stack);
        let id = uuid::Uuid::from_u128(1);
        let newer = Order {
            created_at_unix_ms: 5_000,
            amount_cents: 7_000,
            ..sample()[0].clone()
        };

        // Last-writer-wins: the stored version is older, so the guard holds.
        assert!(matches!(
            store.replace_if(newer.clone(), |stored| stored.created_at_unix_ms < 5_000),
            Ok(GuardedReplace::Replaced)
        ));
        assert_eq!(store.get::<Order>(id).unwrap().amount_cents, 7_000);

        // An older version loses: the guard fails and nothing is written.
        let older = Order {
            created_at_unix_ms: 3_000,
            amount_cents: 1,
            ..sample()[0].clone()
        };
        assert!(matches!(
            store.replace_if(older, |stored| stored.created_at_unix_ms < 3_000),
            Ok(GuardedReplace::Refused)
        ));
        assert_eq!(store.get::<Order>(id).unwrap().amount_cents, 7_000);

        // An unknown id: `NotFound`, the guard never runs.
        let unknown = Order {
            id: uuid::Uuid::from_u128(99),
            ..newer
        };
        match store.replace_if(unknown, |_| panic!("guard must not run for a missing id")) {
            Err(ReplaceError::NotFound(missing)) => assert_eq!(missing, uuid::Uuid::from_u128(99)),
            other => panic!("expected NotFound, got {other:?}"),
        }
    }
}
