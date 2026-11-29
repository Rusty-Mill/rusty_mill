//! The generic query-capability traits — promoted from
//! `docs/design/GENERIC-SCHEMA-DESIGN.md` §2, exercised end to end (by the
//! Dog and Order/Customer domains, in-memory and mmap-durable) before
//! promotion. `GetById` generalizes `get`, `FilterEq` generalizes
//! `same_breed`, `ScanField`/`UpdateField` generalize `scan_ages`/
//! `update_age`, `Neighbors` generalizes `neighbors` for a symmetric
//! relation, `Parent`/`Children` are the directed-relation analogues (one
//! hop up, one hop down).

use super::traits::{ChildOf, IndexedField, Record, ScannableField, SymmetricRelation};
use std::ops::Bound;

/// Generalizes `get` — look up a record by its id.
pub trait GetById<R: Record> {
    fn get(&self, id: R::Id) -> Option<R>;
}

/// Look up a record by id where the read itself can fail (paged-records
/// design §8.4, `PAGED-FR-004`, ADR-0139). A read error is always `Err`:
/// never `None`, never a panic. `Ok(None)` means the id has no record.
///
/// There is deliberately no blanket impl from [`GetById`] and no default
/// that calls `get`: a store whose reads cannot fail implements both
/// (its `try_get` is `Ok(self.get(id))`, which is exact), and a store
/// whose reads can fail (phase 3's segment store) implements only this
/// one. Every layer forwards `try_get` whenever its inner store has it,
/// so a stack over a fallible store exposes no infallible `get` at all.
pub trait TryGetById<R: Record> {
    /// The record with `id`, `Ok(None)` if there is none.
    ///
    /// # Errors
    ///
    /// Whatever the store's read failed with; a store whose reads cannot
    /// fail never returns `Err`.
    fn try_get(&self, id: R::Id) -> Result<Option<R>, crate::durability::DurabilityError>;
}

/// One sequential pass over every live record, each overlaid with every
/// slot-backed value the stack holds: exactly what [`TryGetById::try_get`]
/// through the same stack would return for each id (paged-records design
/// §7.7). Layer constructors build from it (`from_inner`, `try_new`), so
/// each layer sees what its inner stack returns, and a store can serve it
/// without a lookup per id.
pub trait ForEachRecord<R: Record> {
    /// Call `f` once for every live record, in unspecified order. The
    /// first `Err`, from a read or from `f`, stops the pass and is
    /// returned.
    ///
    /// # Errors
    ///
    /// A read error from the store, or whatever `f` returned.
    fn for_each_overlaid(
        &self,
        f: &mut dyn FnMut(R) -> Result<(), crate::durability::DurabilityError>,
    ) -> Result<(), crate::durability::DurabilityError>;
}

/// The default [`ForEachRecord`] pass: [`AllIds::all_ids`], then
/// [`TryGetById::try_get`] for each (paged-records design §7.7). A store
/// with a cheaper sequential pass overrides it.
///
/// # Errors
///
/// As [`ForEachRecord::for_each_overlaid`].
pub fn for_each_by_id<S, R>(
    store: &S,
    f: &mut dyn FnMut(R) -> Result<(), crate::durability::DurabilityError>,
) -> Result<(), crate::durability::DurabilityError>
where
    R: Record,
    S: AllIds<R> + TryGetById<R> + ?Sized,
{
    for id in store.all_ids() {
        // `&self` holds the store still, so an id `all_ids` returned has
        // a record; `None` here would mean a racing writer, which the
        // borrow rules out.
        if let Some(record) = store.try_get(id)? {
            f(record)?;
        }
    }
    Ok(())
}

/// Add one record to the store at runtime (`INS-FR-001`, ADR-0046,
/// `docs/design/SERVER-INSERT-DESIGN.md`) — the first mutation of the
/// record *set* this library has ever had; every earlier write changed
/// one field of a record that already existed. `Err(InsertError::
/// Duplicate)` if `record.id()` already has a record, with nothing
/// written at any layer; on the durable core, `Ok` means the record is
/// on disk. Every composition layer forwards this, updating its own
/// derived state (an index bucket, a name key, a parent's children list,
/// a slot of its own) only after the inner insert succeeded — so no
/// layer can hold a record the store beneath it refused.
pub trait Insert<R: Record> {
    fn insert(&mut self, record: R) -> Result<(), super::InsertError<R::Id>>;
}

/// Replace one record whole at runtime (`REP-FR-001`, ADR-0049,
/// `docs/design/SERVER-REPLACE-DESIGN.md`) — the counterpart of
/// [`Insert`] for a record that already exists: every field of the
/// record with `record.id()` becomes `record`'s, including the indexed
/// and the scannable field. `Err(ReplaceError::NotFound)` if the id has
/// no record, with nothing written at any layer; on the durable core,
/// `Ok` means the new version is on disk. Every composition layer
/// forwards this, moving its own derived state (an index bucket, a name
/// key, a parent's children list, a cached or slotted value) from the
/// old record's to the new one's only after the inner replace
/// succeeded. Relation edges are not part of a record and are untouched.
pub trait Replace<R: Record> {
    fn replace(&mut self, record: R) -> Result<(), super::ReplaceError<R::Id>>;
}

/// Remove one record at runtime (`DEL-FR-001`, ADR-0051,
/// `docs/design/SERVER-DELETE-DESIGN.md`) — the last of the three
/// mutations of the record set (`Insert`, `Replace`, this). `Err(
/// DeleteError::NotFound)` if `id` has no record, with nothing written
/// at any layer; on the durable core, `Ok` means a tombstone is on
/// disk and the record is gone from every read. Every composition layer
/// forwards this, dropping its own derived state (an index bucket, a
/// name key, a parent's children entry, a cached or slotted value)
/// after the inner delete succeeded — and a relation layer drops
/// **every edge touching the id** under every label it holds, logging
/// an edge tombstone so the fold does the same. The id may be inserted
/// again afterwards: the log is ordered, so a later insert wins.
pub trait Delete<R: Record> {
    fn delete(&mut self, id: R::Id) -> Result<(), super::DeleteError<R::Id>>;
}

/// Drop every edge touching `id` under `relation` without touching the
/// record itself (`DEL-FR-005`, ADR-0051) — what a relation layer does
/// for a **foreign** label when the far table's record was deleted
/// (`crate::generic::memory`'s `mentions`, when an `Entity` goes): the
/// id is another table's, so this store holds no record for it, only
/// edges. `Ok(n)` is the number of edges dropped, `0` for an id with
/// none; an unknown label is `Err(NotFound)` carrying the id.
pub trait Detach<R: Record> {
    fn detach(&mut self, relation: &str, id: R::Id) -> Result<usize, super::DeleteError<R::Id>>;
}

/// Reclaim what runtime writes left behind (`CMP-FR-001`, ADR-0052,
/// `docs/design/SERVER-COMPACT-DESIGN.md`): fold the insert log into the
/// record blob and the edge logs into their blobs, rewrite the slot
/// files without the slots deletion retired, and remove the logs — the
/// work a reopen does, done in place while the store stays open. Every
/// layer forwards it and adds its own numbers to the
/// [`super::CompactionReport`]; a purely in-memory layer contributes
/// nothing. Reads and writes issued after it see exactly what they saw
/// before; only the files change. The store's exclusive section holds
/// for the duration (`GenericProductionStore::compact` takes the write
/// lock), so it is an operator's request, not a per-write cost.
pub trait Compact {
    fn compact(&mut self) -> Result<super::CompactionReport, crate::durability::DurabilityError>;
}

/// Add one edge to a single symmetric relation at runtime (`LNK-FR-001`/
/// `002`, ADR-0047, `docs/design/SERVER-LINK-DESIGN.md`). Both ids must
/// have a record; `a == b` is refused; an edge already present (either
/// orientation) is [`super::LinkOutcome::AlreadyLinked`] with nothing
/// written. On a durable layer, `Linked` means the edge is on disk (its
/// edge log) before `neighbors` can see it. Forwarded by every layer
/// above a `Symmetric`.
pub trait Link<R: SymmetricRelation<Marker>, Marker> {
    fn link(&mut self, a: R::Id, b: R::Id) -> Result<super::LinkOutcome, super::LinkError<R::Id>>;
}

/// [`Link`] for a store keying its relations by label at runtime
/// (`MultiSymmetric`): the same rules within `relation`'s adjacency,
/// plus label validation — and, on a layer that admits open labels, a
/// label with no adjacency yet is created (`LNK-FR-005`).
pub trait MultiLink<R: Record> {
    fn link(
        &mut self,
        relation: &str,
        a: R::Id,
        b: R::Id,
    ) -> Result<super::LinkOutcome, super::LinkError<R::Id>>;
}

/// Every id this store holds, unspecified order — the one primitive
/// `SERVER-001`'s `Request::Query` needs and no existing query trait
/// exposes (`SQL-FR-005`, ADR-0034, `docs/design/SERVER-SQL-SELECT-DESIGN.md`):
/// `GetById` needs an id already in hand, `FilterEq` needs an index,
/// `ScanField` returns values with no id attached.
pub trait AllIds<R: Record> {
    fn all_ids(&self) -> Vec<R::Id>;

    /// How many ids [`Self::all_ids`] would return, without building the
    /// list. The default builds it; a store that knows its size answers in
    /// O(1) (Tranche 5, D3: the server asks this on its equality path).
    fn id_count(&self) -> usize {
        self.all_ids().len()
    }
}

/// Generalizes `same_breed` — filter by equality on any `IndexedField`.
pub trait FilterEq<R, Marker>
where
    R: IndexedField<Marker>,
{
    fn filter_eq(&self, value: &R::IndexValue) -> Vec<R::Id>;
}

/// Generalizes `scan_ages`.
pub trait ScanField<R, Marker>
where
    R: ScannableField<Marker>,
{
    fn scan(&self) -> Vec<R::ScanValue>;
}

/// Generalizes `update_age`.
pub trait UpdateField<R, Marker>
where
    R: ScannableField<Marker>,
{
    fn update(&mut self, id: R::Id, value: R::ScanValue) -> Result<(), super::NotFound<R::Id>>;
}

/// Generalizes `neighbors` for a *symmetric* relation.
pub trait Neighbors<R, Marker>
where
    R: SymmetricRelation<Marker>,
{
    fn neighbors(&self, id: R::Id) -> Vec<R::Id>;
}

/// More than one named symmetric relation on the same record type `R`,
/// each identified by a runtime string label rather than a compile-time
/// marker type — `ENT2-FR-002`/`003` (ADR-0039). **Not** a generalization
/// of [`Neighbors`]: a `Symmetric<S, R, Marker>` already answers
/// `Neighbors<R, Marker>` for its own compile-time `Marker` via `self`'s
/// own adjacency map, and a second, independent `impl<.., R2, RelMarker>
/// Neighbors<R2, RelMarker> for Symmetric<..>` generic forwarding impl —
/// mirroring `Reversed`'s own `Neighbors`-forwarding fix (`FR-012`) —
/// was tried and confirmed (directly, with `rustc`) to conflict with that
/// existing direct impl: `Reversed` has no competing direct `Neighbors`
/// impl of its own to conflict with (its own relation is `ChildOf`, a
/// different trait entirely), but `Symmetric` does, so the identical
/// trick does not generalize. `MultiNeighbors` sidesteps the conflict
/// entirely by not using the marker-typed `Neighbors` trait for the
/// multi-relation case at all — a deliberate, load-bearing choice, not
/// an oversight, and one that happens to match the wire protocol's own
/// shape exactly: `Request::NeighborsByRelation`'s `relation` field was
/// always a runtime `String`, never a compile-time type.
pub trait MultiNeighbors<R: Record> {
    /// `None` if `relation` names no relation this store has at all
    /// (an unknown label — `ErrorCode::Malformed` at the wire boundary);
    /// `Some` (possibly empty) otherwise.
    fn neighbors_by_relation(&self, relation: &str, id: R::Id) -> Option<Vec<R::Id>>;

    /// The union of every named relation's neighbors — what a plain,
    /// relation-unfiltered `Request::Neighbors` answers.
    fn all_neighbors(&self, id: R::Id) -> Vec<R::Id>;

    /// Every relation label this store knows, unspecified order.
    fn relation_kinds(&self) -> Vec<String>;

    /// How many edges `relation` holds — each undirected edge once,
    /// a foreign-labelled edge (`TBL-FR-007`) included, since every edge
    /// is kept in both directions (`CNT-FR-001`, ADR-0057). `None` for a
    /// label this store has no relation under, as `neighbors_by_relation`.
    fn edge_count(&self, relation: &str) -> Option<usize>;
}

/// A record that resolves under more than one string key — a primary
/// name plus zero or more aliases — `ENT3-FR-002`/`004` (ADR-0040). The
/// runtime-keyed analogue of [`super::traits::IndexedField`] for a
/// caller who doesn't yet have a record's id, only one of the strings it
/// might be called by. **Not** a second `IndexedField`: `GenericMmapStore`
/// structurally admits exactly one `IndexedField` marker per record
/// type, and a domain whose one index slot is already taken (`Entity`'s
/// `kind`) needs a separate mechanism, not a second marker — the same
/// "new wrapper primitive, not a rework of the structural constraint"
/// call [`MultiNeighbors`] made for relations one round earlier.
///
/// Keys are returned **un-normalized**; the [`super::store::NameIndex`]
/// layer normalizes every key identically at build time and at query
/// time (`ENT3-FR-003`), so normalization lives in exactly one place.
pub trait NameIndexed: Record {
    /// Every string this record should resolve under.
    fn index_keys(&self) -> Vec<String>;
}

/// Resolve every record id registered under `name`, normalized —
/// `ENT3-FR-005`'s in-process half. Zero, one, or many ids: two records
/// sharing a normalized key both come back, collision handling is the
/// caller's (see `docs/design/SERVER-ENTITY-ALIASES-DESIGN.md`'s own
/// Non-goals).
pub trait FindByName<R: NameIndexed> {
    fn find_by_name(&self, name: &str) -> Vec<R::Id>;
}

/// The "one hop up" side of a *directed* relation. Has a blanket impl
/// (`store.rs`) over anything providing `GetById<C>` — no new index
/// needed, the foreign key already lives on the child.
///
/// Returns `Result<Option<C::ParentId>, super::NotFound<C::Id>>`, not a
/// bare `Option` — matching `GetById::get`'s own "not found" shape
/// (`None`) folded into this trait's `Err`, so the two cases a caller
/// might otherwise confuse stay distinct: `Err` means `child_id` isn't a
/// real record at all, `Ok(None)` means it is a real record with no
/// parent, `Ok(Some(parent))` means it is a real record with one. See
/// `store.rs`'s blanket impl for why a single-level `Option` (this
/// trait's shape before this fix) couldn't tell those apart.
pub trait Parent<C, Marker>
where
    C: ChildOf<Marker>,
{
    fn parent(&self, child_id: C::Id) -> Result<Option<C::ParentId>, super::NotFound<C::Id>>;
}

/// The "one hop down" side of a *directed* relation — the expensive
/// direction, needing a real reverse index (`store::Reversed`).
pub trait Children<P, C, Marker>
where
    P: Record,
    C: ChildOf<Marker, ParentId = P::Id>,
{
    fn children(&self, parent_id: P::Id) -> Vec<C::Id>;
}

/// One ordered keyset page over an [`OrderedField`] — `ORD-FR-002`
/// (ADR-0059): the ids whose `(key, id)` is strictly greater than
/// `after`'s, ascending, the first `limit`. The same order
/// `crate::server::page_ids` writes for the wire, answered from a sorted
/// index instead of a scan: cost is the page, not the table.
/// [`super::store::Ordered`] implements it; every layer above forwards.
///
/// [`OrderedField`]: super::traits::OrderedField
pub trait PageBy<R, Marker>
where
    R: super::traits::OrderedField<Marker>,
{
    fn page_by(&self, after: Option<(R::Key, R::Id)>, limit: usize) -> Vec<R::Id>;

    /// `PGD-FR-003` (ADR-0089): [`Self::page_by`] walked the other way —
    /// the ids of the `limit` pairs strictly *before* `before` in
    /// `(key, id)` order, greatest first; `None` starts at the greatest
    /// pair. The same sorted set, read backward.
    fn page_by_desc(&self, before: Option<(R::Key, R::Id)>, limit: usize) -> Vec<R::Id>;
}

/// Every id whose `(key, id)` pair lies within `lower..upper` on an
/// [`OrderedField`] — `QPR-FR-001` (ADR-0075): [`PageBy`] without the
/// cursor-only lower bound and without the `take`, so a `WHERE` range on
/// the ordered field is one walk of the same sorted index, ascending by
/// `(key, id)`. Bounds are on *pairs*, not keys, because `R::Id` has no
/// `MIN`/`MAX` the generic layer could supply — the caller that knows its
/// id type maps a key bound to a pair bound
/// (`crate::server::uuid_pair_bounds` for `Uuid`). An inverted or empty
/// range answers an empty `Vec`, never a panic.
/// [`super::store::Ordered`] implements it; every layer above forwards.
///
/// [`OrderedField`]: super::traits::OrderedField
pub trait RangeBy<R, Marker>
where
    R: super::traits::OrderedField<Marker>,
{
    fn range_by(&self, lower: Bound<(R::Key, R::Id)>, upper: Bound<(R::Key, R::Id)>) -> Vec<R::Id>;

    /// `QPB-FR-001` (ADR-0079): [`Self::range_by`] with a budget — the
    /// ids within `lower..upper` if there are at most `limit` of them,
    /// `None` as soon as one more is seen, so a walk the caller cannot
    /// afford costs at most `limit + 1` pairs and never materializes.
    /// Exact, not an estimate: `Some` carries the whole range.
    fn range_by_limited(
        &self,
        lower: Bound<(R::Key, R::Id)>,
        upper: Bound<(R::Key, R::Id)>,
        limit: usize,
    ) -> Option<Vec<R::Id>>;

    /// `QCW-FR-001` (ADR-0081): how many ids lie within `lower..upper` —
    /// [`Self::range_by`]'s length without the `Vec`, one pair visited
    /// per id and no record read. Exact: the index holds one pair per
    /// live record.
    fn range_count(&self, lower: Bound<(R::Key, R::Id)>, upper: Bound<(R::Key, R::Id)>) -> usize;

    /// `QKW-FR-001` (ADR-0082): the keys of every pair within
    /// `lower..upper`, ascending — [`Self::range_by`]'s walk yielding the
    /// key instead of the id, no record read. What an aggregate over
    /// the ordered field itself (`MIN`/`MAX`/`SUM`/`AVG` of it) needs
    /// and nothing more.
    fn range_keys(
        &self,
        lower: Bound<(R::Key, R::Id)>,
        upper: Bound<(R::Key, R::Id)>,
    ) -> Vec<R::Key>;

    /// `QRF-FR-001` (ADR-0087): [`Self::range_keys`] folded instead of
    /// collected — `f` applied to `init` and each key within
    /// `lower..upper`, ascending, one pair visited per key and nothing
    /// materialized. What a reduction over the ordered field (`COUNT`,
    /// `SUM`, `MIN`, `MAX` of it) needs when the keys themselves are not.
    fn range_fold<B, F>(
        &self,
        lower: Bound<(R::Key, R::Id)>,
        upper: Bound<(R::Key, R::Id)>,
        init: B,
        f: F,
    ) -> B
    where
        F: FnMut(B, &R::Key) -> B;
}
