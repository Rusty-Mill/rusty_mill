//! The model's state and the operations that change it.

use std::collections::{BTreeMap, BTreeSet};

use crate::names;
use crate::{
    Axis, Block, BlockId, Client, ClientId, EntityId, Error, Event, ExitStatus, Float, FloatRect,
    InputMode, Layout, MAX_DEPTH, Owner, Principal, Progress, Selection, Session, SessionId,
    SessionShare, Share, Side, Size, TailscaleState, Toward, Transport, Window, WindowId,
};

/// The longest name any entity may have, in UTF-8 bytes. Names travel in
/// every event and listing, so a bound keeps one name from filling a
/// client's queue or a listing's reply.
pub const MAX_NAME: usize = 256;

/// The longest a grant may run, in ms: 24 hours (C77).
pub const MAX_GRANT_MS: u64 = 24 * 60 * 60 * 1000;

/// Refuses a name longer than [`MAX_NAME`].
fn check_name(name: &str) -> Result<(), Error> {
    if name.len() > MAX_NAME {
        return Err(Error::NameTooLong { len: name.len() });
    }
    Ok(())
}

/// All sessions, windows, blocks and clients, plus the events not yet drained.
///
/// Every operation either succeeds and queues its events, or fails and
/// changes nothing.
#[derive(Debug, Default)]
pub struct Mux {
    pub(crate) sessions: BTreeMap<SessionId, Session>,
    /// Session ids in creation order.
    pub(crate) session_order: Vec<SessionId>,
    pub(crate) windows: BTreeMap<WindowId, Window>,
    pub(crate) blocks: BTreeMap<BlockId, Block>,
    clients: BTreeMap<ClientId, Client>,
    events: Vec<Event>,
    /// The server's own account on a shared server (C26, D232): it scopes
    /// input leases to the principal that made the block.
    shared_account: Option<Principal>,
}

impl Mux {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes this a shared server run by `account` (C26, D232): an open
    /// block's input lease goes only to a client of the principal that
    /// created its session (`account` for one with no creator) or to one
    /// that principal granted. Owner-only blocks keep their own rule.
    pub fn share_leases(&mut self, account: Principal) {
        self.shared_account = Some(account);
    }

    /// Returns the queued events, oldest first, and clears the queue.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub fn session(&self, id: SessionId) -> Option<&Session> {
        self.sessions.get(&id)
    }

    pub fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.get(&id)
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.get(&id)
    }

    pub fn client(&self, id: ClientId) -> Option<&Client> {
        self.clients.get(&id)
    }

    /// Sessions in creation order.
    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.session_order
            .iter()
            .filter_map(|id| self.sessions.get(id))
    }

    pub fn create_session(&mut self, name: impl Into<String>) -> Result<SessionId, Error> {
        self.add_session(name.into(), false)
    }

    fn add_session(&mut self, name: String, generated: bool) -> Result<SessionId, Error> {
        check_name(&name)?;
        let id = SessionId::random();
        let session = Session {
            id,
            name,
            windows: Vec::new(),
            active: None,
            generated,
            creator: None,
            shares: BTreeMap::new(),
        };
        self.sessions.insert(id, session);
        self.session_order.push(id);
        self.events.push(Event::SessionCreated { session: id });
        Ok(id)
    }

    /// Records `creator` as the principal that created `session`, which
    /// decides who may disconnect the clients attached to it (D164).
    pub fn set_creator(&mut self, session: SessionId, creator: Principal) -> Result<(), Error> {
        let session = self
            .sessions
            .get_mut(&session)
            .ok_or(Error::UnknownSession(session))?;
        session.creator = Some(creator);
        Ok(())
    }

    /// The session `client` is attached to, through its block's window.
    pub fn session_of_client(&self, client: ClientId) -> Option<&Session> {
        let block = self.clients.get(&client)?.attached?;
        let window = self.blocks.get(&block)?.window;
        let session = self.windows.get(&window)?.session;
        self.sessions.get(&session)
    }

    /// Creates a session with a generated name, such as `quiet-harbor`,
    /// that no other session has; `seed` picks it ([`is_generated`]
    /// recognises its shape). The caller supplies the randomness, so the model stays
    /// deterministic.
    ///
    /// [`is_generated`]: crate::is_generated
    pub fn create_generated_session(&mut self, seed: u64) -> Result<SessionId, Error> {
        let name = names::generate(seed, |name| self.sessions.values().any(|s| s.name == name));
        self.add_session(name, true)
    }

    pub fn create_window(
        &mut self,
        session: SessionId,
        name: impl Into<String>,
    ) -> Result<WindowId, Error> {
        let name = name.into();
        check_name(&name)?;
        let parent = self
            .sessions
            .get_mut(&session)
            .ok_or(Error::UnknownSession(session))?;
        let id = WindowId::random();
        parent.windows.push(id);
        // Only a session's first window becomes active by itself, so a
        // window an agent opens in the background takes nobody's view.
        let first = parent.active.is_none();
        if first {
            parent.active = Some(id);
        }
        self.windows.insert(
            id,
            Window {
                id,
                session,
                name,
                blocks: Vec::new(),
                layout: None,
                zoomed: None,
                focused: None,
                floats: Vec::new(),
            },
        );
        self.events.push(Event::WindowCreated {
            window: id,
            session,
        });
        if first {
            self.events.push(Event::ActiveWindowChanged {
                session,
                window: Some(id),
            });
        }
        Ok(id)
    }

    /// Makes `window` its session's active window; selecting the active
    /// one again changes nothing.
    pub fn select_window(&mut self, window: WindowId) -> Result<(), Error> {
        let session = self
            .windows
            .get(&window)
            .ok_or(Error::UnknownWindow(window))?
            .session;
        let parent = self
            .sessions
            .get_mut(&session)
            .ok_or(Error::UnknownSession(session))?;
        if parent.active == Some(window) {
            return Ok(());
        }
        parent.active = Some(window);
        self.events.push(Event::ActiveWindowChanged {
            session,
            window: Some(window),
        });
        Ok(())
    }

    pub fn create_block(&mut self, window: WindowId, size: Size) -> Result<BlockId, Error> {
        let id = BlockId::random();
        self.add_block(id, window, size)?;
        Ok(id)
    }

    /// Adds a block whose id the caller chose, such as one already given to
    /// the block's program before it started. It splits the window's
    /// largest block that may still be split, side by side if that block is
    /// wider than tall (a cell being about twice as tall as wide), stacked
    /// otherwise; a zoom stays.
    pub fn add_block(&mut self, id: BlockId, window: WindowId, size: Size) -> Result<(), Error> {
        if self.blocks.contains_key(&id) {
            return Err(Error::BlockExists(id));
        }
        if !self.windows.contains_key(&window) {
            return Err(Error::UnknownWindow(window));
        }
        let layout = match self.layout_of(window).cloned() {
            None => Layout::Block(id),
            Some(layout) => {
                let target = layout.largest().ok_or(Error::TooDeep(id))?;
                let side = match self.blocks.get(&target).map(|b| b.size) {
                    Some(s) if s.cols / 2 < s.rows => Side::Down,
                    _ => Side::Right,
                };
                layout.split(target, id, side)
            }
        };
        if let Some(parent) = self.windows.get_mut(&window) {
            parent.layout = Some(layout);
        }
        self.insert_block(id, window, size);
        Ok(())
    }

    /// The size a block made by splitting `target` toward `side` gets: its
    /// part of `target`'s size.
    pub fn split_size(&self, target: BlockId, side: Side) -> Result<Size, Error> {
        let size = self.split_target(target)?.size;
        let pick = |len: u16| {
            let (first, second) = Share::HALF.lengths(len).ok_or(Error::NoRoom {
                block: target,
                side,
            })?;
            Ok(if side.first() { first } else { second })
        };
        Ok(match side.axis() {
            Axis::Columns => Size {
                cols: pick(size.cols)?,
                rows: size.rows,
            },
            Axis::Rows => Size {
                cols: size.cols,
                rows: pick(size.rows)?,
            },
        })
    }

    /// Adds a block whose id the caller chose beside `target`, splitting
    /// `target`'s place in half, and unzooms the window so it shows. The
    /// size is the caller's, usually [`Self::split_size`]; `target` keeps
    /// its own until a client resizes it.
    pub fn split_block(
        &mut self,
        id: BlockId,
        target: BlockId,
        side: Side,
        size: Size,
    ) -> Result<(), Error> {
        if self.blocks.contains_key(&id) {
            return Err(Error::BlockExists(id));
        }
        let window = self.split_target(target)?.window;
        let parent = self
            .windows
            .get_mut(&window)
            .ok_or(Error::UnknownWindow(window))?;
        parent.layout = parent.layout.take().map(|l| l.split(target, id, side));
        parent.zoomed = None;
        self.insert_block(id, window, size);
        Ok(())
    }

    /// The block `target`, if it exists and may be split.
    fn split_target(&self, target: BlockId) -> Result<&Block, Error> {
        let block = self
            .blocks
            .get(&target)
            .ok_or(Error::UnknownBlock(target))?;
        let depth = self
            .windows
            .get(&block.window)
            .and_then(|w| w.layout.as_ref())
            .and_then(|l| l.depth_of(target))
            .ok_or(Error::UnknownBlock(target))?;
        if depth >= MAX_DEPTH {
            return Err(Error::TooDeep(target));
        }
        Ok(block)
    }

    /// Records a block already placed in its window's layout.
    fn insert_block(&mut self, id: BlockId, window: WindowId, size: Size) {
        if let Some(parent) = self.windows.get_mut(&window) {
            parent.blocks.push(id);
        }
        self.blocks.insert(
            id,
            Block {
                id,
                window,
                name: String::new(),
                size,
                lease: None,
                owner: None,
                input: InputMode::Open,
                grants: BTreeMap::new(),
                watching: BTreeSet::new(),
            },
        );
        self.events.push(Event::BlockCreated {
            block: id,
            window,
            size,
        });
        self.push_layout(window, None);
        self.share_into(id);
    }

    /// Gives the clients its session is shared with a watch grant on the
    /// new `block` (C14), where their sharer could have granted it: an
    /// owner made known later revalidates them in [`Self::own`].
    fn share_into(&mut self, block: BlockId) {
        let shares: Vec<(ClientId, SessionShare)> = self
            .session_of_block(block)
            .and_then(|s| self.sessions.get(&s))
            .map(|s| s.shares.iter().map(|(c, sh)| (*c, *sh)).collect())
            .unwrap_or_default();
        for (client, share) in shares {
            if self.authorize_granter(share.by, block).is_ok() {
                self.put_grant(block, client, share.until, true);
            }
        }
    }

    fn session_of_block(&self, block: BlockId) -> Option<SessionId> {
        let window = self.blocks.get(&block)?.window;
        Some(self.windows.get(&window)?.session)
    }

    /// Records a grant and announces it; `watch` makes it watch-only.
    fn put_grant(&mut self, block: BlockId, client: ClientId, until: u64, watch: bool) {
        let Some(target) = self.blocks.get_mut(&block) else {
            return;
        };
        target.grants.insert(client, until);
        match watch {
            true => target.watching.insert(client),
            false => target.watching.remove(&client),
        };
        self.events.push(Event::GrantChanged {
            block,
            client,
            until: Some(until),
        });
    }

    /// Shows `block` alone over its whole window, until it is unzoomed,
    /// closed, or another block is split off in the window. A detached
    /// block is refused: only a block in the layout can be shown.
    pub fn zoom(&mut self, block: BlockId) -> Result<(), Error> {
        let window = self.window_of(block)?;
        if !self.layout_of(window).is_some_and(|l| l.contains(block)) {
            return Err(Error::Detached(block));
        }
        self.set_zoom(window, Some(block))
    }

    /// Shows every block of the window again.
    pub fn unzoom(&mut self, window: WindowId) -> Result<(), Error> {
        self.set_zoom(window, None)
    }

    fn set_zoom(&mut self, window: WindowId, zoomed: Option<BlockId>) -> Result<(), Error> {
        let target = self
            .windows
            .get_mut(&window)
            .ok_or(Error::UnknownWindow(window))?;
        if target.zoomed == zoomed {
            return Ok(());
        }
        target.zoomed = zoomed;
        self.push_layout(window, None);
        Ok(())
    }

    /// Gives `block` `share` of the innermost split along `axis` that holds
    /// it, so a client can resize the split between it and its neighbour.
    pub fn resize_split(&mut self, block: BlockId, axis: Axis, share: Share) -> Result<(), Error> {
        let window = self.window_of(block)?;
        let mut layout = self
            .layout_of(window)
            .filter(|l| l.contains(block))
            .cloned()
            .ok_or(Error::Detached(block))?;
        if !layout.resize(block, axis, share) {
            return Err(Error::NoSplit { block, axis });
        }
        self.set_layout(window, layout, false, None);
        Ok(())
    }

    /// Puts each block where the other was, in the window they share. If
    /// one is detached, the other is detached in its place. A zoom stays
    /// on its block, or moves to the block taking its place if it left.
    pub fn swap_blocks(&mut self, block: BlockId, other: BlockId) -> Result<(), Error> {
        let window = self.same_window(block, other)?;
        let floating = |b| self.floats_of(window).iter().any(|f| f.block == b);
        if let Some(b) = [block, other].into_iter().find(|b| floating(*b)) {
            return Err(Error::Floating(b));
        }
        let Some(mut layout) = self.layout_of(window).cloned() else {
            return Ok(());
        };
        layout.swap(block, other);
        let partner = |b: BlockId| if b == block { other } else { block };
        let mut heir = None;
        if let Some(w) = self.windows.get_mut(&window) {
            if let Some(zoomed) = w.zoomed.filter(|z| !layout.contains(*z)) {
                w.zoomed = Some(partner(zoomed));
            }
            heir = w.focused.map(partner);
        }
        self.set_layout(window, layout, false, heir);
        Ok(())
    }

    /// Takes `block` from its place, if it has one, and splits `beside`'s
    /// place in half to put it on `side`, unzooming the window as a split
    /// does. Without `beside`, `block` fills the window, which must show
    /// no block. Either way a detached block comes back.
    pub fn move_block(
        &mut self,
        block: BlockId,
        beside: Option<BlockId>,
        side: Side,
    ) -> Result<(), Error> {
        let window = match beside {
            Some(target) if target == block => return Err(Error::SameBlock(block)),
            Some(target) => self.same_window(block, target)?,
            None => self.window_of(block)?,
        };
        let layout = match (self.layout_of(window).cloned(), beside) {
            (None, None) => Layout::Block(block),
            (Some(_), None) => return Err(Error::Placed(window)),
            (None, Some(target)) => return Err(Error::Detached(target)),
            (Some(layout), Some(target)) => {
                let rest = layout.remove(block).ok_or(Error::Detached(target))?;
                let depth = rest.depth_of(target).ok_or(Error::Detached(target))?;
                if depth >= MAX_DEPTH {
                    return Err(Error::TooDeep(target));
                }
                rest.split(target, block, side)
            }
        };
        self.unfloat(window, block);
        self.set_layout(window, layout, true, None);
        Ok(())
    }

    /// Takes `block` out of its window's layout, its sibling taking its
    /// split's place; it keeps running, listed in the window, until moved
    /// back in or closed. A zoom on it ends. A detached block stays so.
    pub fn detach_block(&mut self, block: BlockId) -> Result<(), Error> {
        let window = self.window_of(block)?;
        if self.unfloat(window, block) {
            self.refocus(window, None);
            return Ok(());
        }
        let Some(parent) = self.windows.get_mut(&window) else {
            return Err(Error::UnknownWindow(window));
        };
        if !parent.layout.as_ref().is_some_and(|l| l.contains(block)) {
            return Ok(());
        }
        let heir = parent.layout.as_ref().and_then(|l| l.sibling(block));
        parent.layout = parent.layout.take().and_then(|l| l.remove(block));
        if parent.zoomed == Some(block) {
            parent.zoomed = None;
        }
        self.push_layout(window, heir);
        Ok(())
    }

    /// Floats `block` over its window (C42), on top, at `at`; one that
    /// floats already moves and resizes in place, keeping its depth. A
    /// tiled block leaves the layout as in [`Self::detach_block`], a zoom
    /// on it ends, and focus on it goes to the tile left in its place if
    /// there is one.
    pub fn place_float(&mut self, block: BlockId, at: FloatRect) -> Result<(), Error> {
        let window = self.window_of(block)?;
        let Some(w) = self.windows.get_mut(&window) else {
            return Err(Error::UnknownWindow(window));
        };
        if let Some(f) = w.floats.iter_mut().find(|f| f.block == block) {
            if f.at != at {
                f.at = at;
                self.announce_floats(window);
            }
            return Ok(());
        }
        let tiled = w.layout.as_ref().is_some_and(|l| l.contains(block));
        let heir = w.layout.as_ref().and_then(|l| l.sibling(block));
        if tiled {
            w.layout = w.layout.take().and_then(|l| l.remove(block));
            if w.zoomed == Some(block) {
                w.zoomed = None;
            }
        }
        w.floats.push(Float { block, at });
        // Focus on the tile that floats goes to the tile left in its place,
        // so a client that knows no floats never differs from the server.
        let handed = tiled
            && w.focused == Some(block)
            && heir.is_some_and(|h| w.layout.as_ref().is_some_and(|l| l.contains(h)));
        if tiled {
            self.announce_layout(window);
        }
        self.announce_floats(window);
        match handed {
            true => self.set_focus(window, heir),
            false => self.refocus(window, heir),
        }
        Ok(())
    }

    /// Raises a floating block over the others, or lowers it under them.
    pub fn stack_float(&mut self, block: BlockId, top: bool) -> Result<(), Error> {
        let window = self.window_of(block)?;
        let Some(w) = self.windows.get_mut(&window) else {
            return Err(Error::UnknownWindow(window));
        };
        let at = w
            .floats
            .iter()
            .position(|f| f.block == block)
            .ok_or(Error::NotFloating(block))?;
        let edge = if top { w.floats.len() - 1 } else { 0 };
        if at == edge {
            return Ok(());
        }
        let float = w.floats.remove(at);
        if top {
            w.floats.push(float);
        } else {
            w.floats.insert(0, float);
        }
        self.announce_floats(window);
        Ok(())
    }

    /// Moves `window` to place `index` among its session's windows,
    /// counted from 0, shifting those between by one.
    pub fn move_window(&mut self, window: WindowId, index: usize) -> Result<(), Error> {
        let session = self
            .windows
            .get(&window)
            .ok_or(Error::UnknownWindow(window))?
            .session;
        let parent = self
            .sessions
            .get_mut(&session)
            .ok_or(Error::UnknownSession(session))?;
        let from = parent
            .windows
            .iter()
            .position(|w| *w == window)
            .ok_or(Error::UnknownWindow(window))?;
        if index >= parent.windows.len() {
            return Err(Error::NoPlace { window, index });
        }
        if index == from {
            return Ok(());
        }
        parent.windows.remove(from);
        parent.windows.insert(index, window);
        self.events.push(Event::WindowMoved { window, index });
        Ok(())
    }

    fn window_of(&self, block: BlockId) -> Result<WindowId, Error> {
        Ok(self
            .blocks
            .get(&block)
            .ok_or(Error::UnknownBlock(block))?
            .window)
    }

    /// The window both blocks are in.
    fn same_window(&self, block: BlockId, other: BlockId) -> Result<WindowId, Error> {
        let window = self.window_of(block)?;
        if self.window_of(other)? != window {
            return Err(Error::OtherWindow { block, other });
        }
        Ok(window)
    }

    fn floats_of(&self, window: WindowId) -> &[Float] {
        self.windows.get(&window).map_or(&[], |w| &w.floats)
    }

    fn layout_of(&self, window: WindowId) -> Option<&Layout> {
        self.windows.get(&window).and_then(|w| w.layout.as_ref())
    }

    /// Replaces the window's layout, ending its zoom if `unzoom`, and
    /// announces the result unless nothing changed; focus left without a
    /// place goes to `heir` (see [`Self::push_layout`]).
    fn set_layout(
        &mut self,
        window: WindowId,
        layout: Layout,
        unzoom: bool,
        heir: Option<BlockId>,
    ) {
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        let zoom_ends = unzoom && w.zoomed.is_some();
        if w.layout.as_ref() == Some(&layout) && !zoom_ends {
            return;
        }
        w.layout = Some(layout);
        if zoom_ends {
            w.zoomed = None;
        }
        self.push_layout(window, heir);
    }

    /// Announces the window's layout as it is now, then moves its focus
    /// if it must: to the zoomed block; else, if the focused block left
    /// the layout, to `heir` if placed, or the first block; else nowhere
    /// once none is placed.
    fn push_layout(&mut self, window: WindowId, heir: Option<BlockId>) {
        self.announce_layout(window);
        self.refocus(window, heir);
    }

    /// Keeps the window's focus on a block it shows (C42: tiled or
    /// floating); see [`Self::push_layout`] for where it goes otherwise.
    fn refocus(&mut self, window: WindowId, heir: Option<BlockId>) {
        let Some(w) = self.windows.get(&window) else {
            return;
        };
        let shown = |b: &BlockId| {
            w.layout.as_ref().is_some_and(|l| l.contains(*b))
                || w.floats.iter().any(|f| f.block == *b)
        };
        let first = w
            .layout
            .as_ref()
            .and_then(|l| l.blocks().first().copied())
            .or_else(|| w.floats.last().map(|f| f.block));
        let focus = w
            .zoomed
            .or(w.focused.filter(shown))
            .or(heir.filter(shown))
            .or(first);
        self.set_focus(window, focus);
    }

    /// Whether `window` shows `block`, tiled or floating.
    fn shows(&self, window: WindowId, block: BlockId) -> bool {
        self.windows.get(&window).is_some_and(|w| {
            w.layout.as_ref().is_some_and(|l| l.contains(block))
                || w.floats.iter().any(|f| f.block == block)
        })
    }

    fn announce_floats(&mut self, window: WindowId) {
        if let Some(w) = self.windows.get(&window) {
            self.events.push(Event::FloatsChanged {
                window,
                floats: w.floats.clone(),
            });
        }
    }

    /// Takes `block` out of its window's floats, announcing it; whether
    /// it was floating.
    fn unfloat(&mut self, window: WindowId, block: BlockId) -> bool {
        let Some(w) = self.windows.get_mut(&window) else {
            return false;
        };
        let before = w.floats.len();
        w.floats.retain(|f| f.block != block);
        let gone = w.floats.len() != before;
        if gone {
            self.announce_floats(window);
        }
        gone
    }

    fn announce_layout(&mut self, window: WindowId) {
        if let Some(w) = self.windows.get(&window) {
            self.events.push(Event::LayoutChanged {
                window,
                layout: w.layout.clone(),
                zoomed: w.zoomed,
            });
        }
    }

    /// Focuses `block` in `window`, announcing a change.
    fn set_focus(&mut self, window: WindowId, block: Option<BlockId>) {
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        if w.focused == block {
            return;
        }
        w.focused = block;
        self.events.push(Event::FocusChanged { window, block });
    }

    /// Focuses `block` in its window, so clients send their keys to it. A
    /// zoom on another block ends, so the focused block always shows; a
    /// detached block is refused.
    pub fn focus_block(&mut self, block: BlockId) -> Result<(), Error> {
        let window = self.window_of(block)?;
        if !self.shows(window, block) {
            return Err(Error::Detached(block));
        }
        let unzoom = self
            .windows
            .get_mut(&window)
            .filter(|w| w.zoomed.is_some_and(|z| z != block))
            .map(|w| w.zoomed = None)
            .is_some();
        if unzoom {
            self.announce_layout(window);
        }
        self.set_focus(window, Some(block));
        Ok(())
    }

    /// Moves the window's focus from its focused block toward a side or
    /// along the layout's order, as [`Self::focus_block`] does; with no
    /// block that way, nothing changes.
    pub fn move_focus(&mut self, window: WindowId, toward: Toward) -> Result<(), Error> {
        let w = self
            .windows
            .get(&window)
            .ok_or(Error::UnknownWindow(window))?;
        let next = w
            .layout
            .as_ref()
            .zip(w.focused)
            .and_then(|(layout, focused)| layout.neighbour(focused, toward));
        match next {
            Some(block) => self.focus_block(block),
            None => Ok(()),
        }
    }

    /// Resizes the block's PTY. Resizing is input, so it needs the lease.
    pub fn resize_block(
        &mut self,
        client: ClientId,
        block: BlockId,
        size: Size,
    ) -> Result<(), Error> {
        self.authorize_input(client, block)?;
        let target = self
            .blocks
            .get_mut(&block)
            .ok_or(Error::UnknownBlock(block))?;
        if target.size == size {
            return Ok(());
        }
        target.size = size;
        self.events.push(Event::BlockResized { block, size });
        Ok(())
    }

    /// Announces that the block's program status changed. The model holds no
    /// status itself; the host that tracks it calls this.
    pub fn note_status(&mut self, block: BlockId) -> Result<(), Error> {
        self.note(block, Event::BlockStatus { block })
    }

    /// Announces that the block's working directory changed, as
    /// [`Self::note_status`] does its status.
    pub fn note_pwd(&mut self, block: BlockId) -> Result<(), Error> {
        self.note(block, Event::PwdChanged { block })
    }

    /// Announces that the block's title changed, as [`Self::note_status`]
    /// does its status.
    pub fn note_title(&mut self, block: BlockId) -> Result<(), Error> {
        self.note(block, Event::TitleChanged { block })
    }

    /// Announces that the block's program exited by itself, before the host
    /// closes the block.
    pub fn note_exit(&mut self, block: BlockId, status: ExitStatus) -> Result<(), Error> {
        self.note(block, Event::ProgramExited { block, status })
    }

    /// Announces that the block's program rang the bell.
    pub fn note_bell(&mut self, block: BlockId) -> Result<(), Error> {
        self.note(block, Event::Bell { block })
    }

    /// Announces the progress the block's program now shows.
    pub fn note_progress(&mut self, block: BlockId, progress: Progress) -> Result<(), Error> {
        self.note(block, Event::ProgressChanged { block, progress })
    }

    /// Announces a desktop notification the block's program asked for.
    pub fn note_notification(
        &mut self,
        block: BlockId,
        title: String,
        body: String,
    ) -> Result<(), Error> {
        self.note(block, Event::Notification { block, title, body })
    }

    /// Announces that the host's key bindings changed (C43).
    pub fn note_keymap_changed(&mut self, hash: u64, count: u32) {
        self.events.push(Event::KeymapChanged { hash, count });
    }

    /// Announces that the host read its config again. The model holds no
    /// config; the host that does calls this.
    pub fn note_config_reloaded(&mut self) {
        self.events.push(Event::ConfigReloaded);
    }

    /// Announces that the server's tailnet node is in `state` (C27). The
    /// model does not watch `tailscaled`; the host that does calls this.
    pub fn note_tailscale_status(&mut self, state: TailscaleState, node: Option<String>) {
        self.events
            .push(Event::TailscaleStatusChanged { state, node });
    }

    /// Announces that the block's program wrote `selection`.
    pub fn note_clipboard(&mut self, block: BlockId, selection: Selection) -> Result<(), Error> {
        self.note(block, Event::ClipboardWritten { block, selection })
    }

    /// Announces that the block's plugin raised the event `name` with `value`.
    pub fn note_plugin_event(
        &mut self,
        block: BlockId,
        name: String,
        value: String,
    ) -> Result<(), Error> {
        self.note(block, Event::PluginEvent { block, name, value })
    }

    /// Announces that the block's status record at `id` ended.
    pub fn note_status_removed(&mut self, block: BlockId, id: String) -> Result<(), Error> {
        self.note(block, Event::StatusRemoved { block, id })
    }

    /// Announces that process group `pid`, running `name`, now has the
    /// block's terminal.
    pub fn note_process(&mut self, block: BlockId, pid: u32, name: String) -> Result<(), Error> {
        self.note(block, Event::ProcessChanged { block, pid, name })
    }

    /// Announces that the TCP ports the block's programs listen on changed.
    pub fn note_ports(&mut self, block: BlockId) -> Result<(), Error> {
        self.note(block, Event::PortsChanged { block })
    }

    /// Renames the session as [`Mux::rename`] does, but only while its name
    /// is generated ([`Session::generated`]); once somebody chose a name,
    /// it is refused with [`Error::NameChosen`] and the name stays. The
    /// check and the rename happen together, so of two such calls on one
    /// generated session only the first takes effect. Naming it its current
    /// name also ends the mark, though, as with [`Mux::rename`], nothing is
    /// emitted.
    pub fn name_session(
        &mut self,
        session: SessionId,
        name: impl Into<String>,
    ) -> Result<(), Error> {
        let found = self
            .sessions
            .get(&session)
            .ok_or(Error::UnknownSession(session))?;
        if !found.generated {
            return Err(Error::NameChosen(session));
        }
        self.rename(EntityId::Session(session), name)?;
        // A rename to the same name keeps the mark; this one is a choice.
        if let Some(named) = self.sessions.get_mut(&session) {
            named.generated = false;
        }
        Ok(())
    }

    /// Names the entity `name`, replacing its old name. Renaming to the
    /// same name changes nothing and emits nothing; a name over
    /// [`MAX_NAME`] is refused. Renaming a session ends its generated mark
    /// ([`Session::generated`]).
    pub fn rename(&mut self, id: EntityId, name: impl Into<String>) -> Result<(), Error> {
        let name = name.into();
        check_name(&name)?;
        let (slot, event) = match id {
            EntityId::Session(session) => (
                self.sessions
                    .get_mut(&session)
                    .map(|s| &mut s.name)
                    .ok_or(Error::UnknownSession(session))?,
                Event::SessionRenamed {
                    session,
                    name: name.clone(),
                },
            ),
            EntityId::Window(window) => (
                self.windows
                    .get_mut(&window)
                    .map(|w| &mut w.name)
                    .ok_or(Error::UnknownWindow(window))?,
                Event::WindowRenamed {
                    window,
                    name: name.clone(),
                },
            ),
            EntityId::Block(block) => (
                self.blocks
                    .get_mut(&block)
                    .map(|b| &mut b.name)
                    .ok_or(Error::UnknownBlock(block))?,
                Event::BlockRenamed {
                    block,
                    name: name.clone(),
                },
            ),
            EntityId::Client(client) => (
                self.clients
                    .get_mut(&client)
                    .map(|c| &mut c.name)
                    .ok_or(Error::UnknownClient(client))?,
                Event::ClientRenamed {
                    client,
                    name: name.clone(),
                },
            ),
        };
        if *slot == name {
            return Ok(());
        }
        *slot = name;
        // A session renamed has a name somebody chose.
        if let EntityId::Session(session) = id
            && let Some(renamed) = self.sessions.get_mut(&session)
        {
            renamed.generated = false;
        }
        self.events.push(event);
        Ok(())
    }

    /// Clients in id order.
    pub fn clients(&self) -> impl Iterator<Item = &Client> {
        self.clients.values()
    }

    /// Emits `event` about a block the host tracks, if it is live.
    fn note(&mut self, block: BlockId, event: Event) -> Result<(), Error> {
        if !self.blocks.contains_key(&block) {
            return Err(Error::UnknownBlock(block));
        }
        self.events.push(event);
        Ok(())
    }

    /// Closes the session and everything in it.
    pub fn close_session(&mut self, session: SessionId) -> Result<(), Error> {
        let windows = self
            .sessions
            .get(&session)
            .ok_or(Error::UnknownSession(session))?
            .windows
            .clone();
        for window in windows {
            self.remove_window(window);
        }
        self.sessions.remove(&session);
        self.session_order.retain(|id| *id != session);
        self.events.push(Event::SessionClosed { session });
        Ok(())
    }

    /// Closes the window and its blocks.
    pub fn close_window(&mut self, window: WindowId) -> Result<(), Error> {
        let session = self
            .windows
            .get(&window)
            .ok_or(Error::UnknownWindow(window))?
            .session;
        self.remove_window(window);
        let Some(parent) = self.sessions.get_mut(&session) else {
            return Ok(());
        };
        parent.windows.retain(|&w| w != window);
        // The newest window left takes over, as closing a tab does.
        if parent.active == Some(window) {
            parent.active = parent.windows.last().copied();
            self.events.push(Event::ActiveWindowChanged {
                session,
                window: parent.active,
            });
        }
        Ok(())
    }

    /// Closes the block, detaching every client attached to it. Its
    /// sibling takes its split's place, and a zoom on it ends.
    pub fn close_block(&mut self, block: BlockId) -> Result<(), Error> {
        let window = self
            .blocks
            .get(&block)
            .ok_or(Error::UnknownBlock(block))?
            .window;
        let heir = self.layout_of(window).and_then(|l| l.sibling(block));
        self.remove_block(block);
        self.unfloat(window, block);
        if let Some(parent) = self.windows.get_mut(&window) {
            parent.blocks.retain(|&b| b != block);
            parent.layout = parent.layout.take().and_then(|l| l.remove(block));
            if parent.zoomed == Some(block) {
                parent.zoomed = None;
            }
        }
        self.push_layout(window, heir);
        Ok(())
    }

    /// Adds a client that the server verified as `principal`.
    pub fn connect(&mut self, principal: Principal, transport: Transport) -> ClientId {
        let id = ClientId::random();
        self.events.push(Event::ClientConnected {
            client: id,
            principal: Some(principal.clone()),
        });
        self.clients.insert(
            id,
            Client {
                id,
                name: String::new(),
                attached: None,
                principal,
                transport,
            },
        );
        id
    }

    /// Records that the client is now reached by `transport`: a new
    /// connection took it over, or its UDP association roamed.
    pub fn reconnect(&mut self, client: ClientId, transport: Transport) -> Result<(), Error> {
        let found = self
            .clients
            .get_mut(&client)
            .ok_or(Error::UnknownClient(client))?;
        found.transport = transport;
        let principal = found.principal.clone();
        self.events.push(Event::ClientConnectionChanged {
            client,
            principal,
            transport,
        });
        Ok(())
    }

    /// Detaches the client, releasing any lease it holds, and forgets it.
    /// Blocks it owns are orphaned: whoever holds their lease loses it.
    pub fn disconnect(&mut self, client: ClientId) -> Result<(), Error> {
        self.detach(client)?;
        self.orphan_blocks_of(client);
        self.end_grants_of(client);
        self.clients.remove(&client);
        self.events.push(Event::ClientDisconnected { client });
        Ok(())
    }

    /// Attaches the client to the block, detaching it from any other block first.
    pub fn attach(&mut self, client: ClientId, block: BlockId) -> Result<(), Error> {
        let current = self
            .clients
            .get(&client)
            .ok_or(Error::UnknownClient(client))?
            .attached;
        if !self.blocks.contains_key(&block) {
            return Err(Error::UnknownBlock(block));
        }
        if current == Some(block) {
            return Ok(());
        }
        self.authorize_attach(client, block)?;
        self.unattach(client);
        if let Some(c) = self.clients.get_mut(&client) {
            c.attached = Some(block);
        }
        self.events.push(Event::Attached { client, block });
        Ok(())
    }

    /// On a shared server (D232), a client may attach, and so read a block's
    /// screen, only to a block of its own: the server's account to any, and
    /// otherwise a client of the principal that created the block's session
    /// or owns the block, or one granted its lease. An unshared server lets
    /// anyone attach.
    pub fn authorize_attach(&self, client: ClientId, block: BlockId) -> Result<(), Error> {
        if self.shared_account.is_none() {
            return Ok(());
        }
        let caller = self
            .clients
            .get(&client)
            .ok_or(Error::UnknownClient(client))?
            .principal
            .id();
        let target = self.blocks.get(&block).ok_or(Error::UnknownBlock(block))?;
        let owns = target
            .owner
            .as_ref()
            .is_some_and(|o| o.principal.id() == caller);
        let ours = self.is_creator(client, block)
            || owns
            || target.grants.contains_key(&client)
            || self
                .shared_account
                .as_ref()
                .is_some_and(|a| a.id() == caller);
        match ours {
            true => Ok(()),
            false => Err(Error::NotCreator { client }),
        }
    }

    /// Detaches the client from its block, if any, releasing the lease it holds.
    pub fn detach(&mut self, client: ClientId) -> Result<(), Error> {
        if !self.clients.contains_key(&client) {
            return Err(Error::UnknownClient(client));
        }
        self.unattach(client);
        Ok(())
    }

    /// Makes `client` the owner of `block`, which has none (C46), with
    /// `input` saying who may type (C77). The server calls it only as the
    /// client's launch creates the block.
    pub fn own(&mut self, client: ClientId, block: BlockId, input: InputMode) -> Result<(), Error> {
        let principal = self
            .clients
            .get(&client)
            .ok_or(Error::UnknownClient(client))?
            .principal
            .clone();
        let target = self
            .blocks
            .get_mut(&block)
            .ok_or(Error::UnknownBlock(block))?;
        if target.owner.is_some() {
            return Err(Error::Owned(block));
        }
        target.owner = Some(Owner {
            principal,
            client: Some(client),
        });
        target.input = input;
        self.recheck_watchers(block);
        Ok(())
    }

    /// A block just got its owner: a watcher of a share made by anyone
    /// but that owner loses its watch, since only the owner grants (C14).
    fn recheck_watchers(&mut self, block: BlockId) {
        let owner = self
            .blocks
            .get(&block)
            .and_then(|b| b.owner.as_ref()?.client);
        let shares = self
            .session_of_block(block)
            .and_then(|s| self.sessions.get(&s))
            .map(|s| s.shares.clone())
            .unwrap_or_default();
        let watchers: Vec<ClientId> = self
            .blocks
            .get(&block)
            .map(|b| b.watching.iter().copied().collect())
            .unwrap_or_default();
        for client in watchers {
            if shares.get(&client).map(SessionShare::by) != owner {
                self.end_grant(block, client);
            }
        }
    }

    /// Lets `client` take `block`'s lease until `until` (unix ms), for the
    /// block's owner `owner` (C77). `now` is the server's clock; a grant
    /// ends after it and at most [`MAX_GRANT_MS`] later. A new grant
    /// replaces the client's old one.
    pub fn grant(
        &mut self,
        owner: ClientId,
        block: BlockId,
        client: ClientId,
        until: u64,
        now: u64,
    ) -> Result<(), Error> {
        self.authorize_granter(owner, block)?;
        if !self.clients.contains_key(&client) {
            return Err(Error::UnknownClient(client));
        }
        if until <= now || until - now > MAX_GRANT_MS {
            return Err(Error::BadGrant { block, until });
        }
        self.put_grant(block, client, until, false);
        Ok(())
    }

    /// Shares `session` with `client` until `until` (unix ms), for a
    /// client of the server's account or of the session's creator (C14):
    /// `client` gets a watch-only grant on each block `sharer` may grant,
    /// and on each one made later. It may attach and watch, never lease.
    /// `now` is the server's clock; a share replaces the client's old one
    /// and ends as a grant does.
    pub fn share(
        &mut self,
        sharer: ClientId,
        session: SessionId,
        client: ClientId,
        until: u64,
        now: u64,
    ) -> Result<(), Error> {
        self.authorize_sharer(sharer, session)?;
        if !self.clients.contains_key(&client) {
            return Err(Error::UnknownClient(client));
        }
        if until <= now || until - now > MAX_GRANT_MS {
            return Err(Error::BadShare { session, until });
        }
        for block in self.blocks_of(session) {
            let full = self
                .blocks
                .get(&block)
                .is_some_and(|b| b.grants.contains_key(&client) && !b.watching.contains(&client));
            if !full && self.authorize_granter(sharer, block).is_ok() {
                self.put_grant(block, client, until, true);
            }
        }
        if let Some(s) = self.sessions.get_mut(&session) {
            s.shares.insert(client, SessionShare { until, by: sharer });
        }
        self.events.push(Event::ShareChanged {
            session,
            client,
            until: Some(until),
        });
        Ok(())
    }

    /// Ends `client`'s share of `session`, for a client allowed to share
    /// it (C14): its watch grants end, taking it off every block it was
    /// only watching. Ending no share changes nothing.
    pub fn unshare(
        &mut self,
        sharer: ClientId,
        session: SessionId,
        client: ClientId,
    ) -> Result<(), Error> {
        self.authorize_sharer(sharer, session)?;
        self.end_share(session, client);
        Ok(())
    }

    /// Succeeds when `client` may share `session`: the server is shared and
    /// `client` is of its account or its creator's principal.
    fn authorize_sharer(&self, client: ClientId, session: SessionId) -> Result<(), Error> {
        if self.shared_account.is_none() {
            return Err(Error::NotShared);
        }
        if !self.sessions.contains_key(&session) {
            return Err(Error::UnknownSession(session));
        }
        self.authorize_manage(client, EntityId::Session(session))
    }

    fn blocks_of(&self, session: SessionId) -> Vec<BlockId> {
        self.sessions
            .get(&session)
            .into_iter()
            .flat_map(|s| s.windows.iter())
            .filter_map(|w| self.windows.get(w))
            .flat_map(|w| w.blocks.iter().copied())
            .collect()
    }

    /// Drops `client`'s share of `session` and its watch grants.
    fn end_share(&mut self, session: SessionId, client: ClientId) {
        let Some(s) = self.sessions.get_mut(&session) else {
            return;
        };
        if s.shares.remove(&client).is_none() {
            return;
        }
        self.events.push(Event::ShareChanged {
            session,
            client,
            until: None,
        });
        for block in self.blocks_of(session) {
            if self
                .blocks
                .get(&block)
                .is_some_and(|b| b.watching.contains(&client))
            {
                self.end_grant(block, client);
            }
        }
    }

    /// Ends `client`'s grant on `block`, for its owner `owner`, and takes
    /// the lease back if `client` holds it (C77). Ending no grant changes
    /// nothing.
    pub fn revoke(
        &mut self,
        owner: ClientId,
        block: BlockId,
        client: ClientId,
    ) -> Result<(), Error> {
        self.authorize_granter(owner, block)?;
        self.end_grant(block, client);
        Ok(())
    }

    /// Ends every grant whose time is up at `now` (unix ms), taking back
    /// the lease each one's client holds.
    pub fn expire_grants(&mut self, now: u64) {
        let due: Vec<(BlockId, ClientId)> = self
            .blocks
            .values()
            .flat_map(|b| {
                b.grants
                    .iter()
                    .filter(|&(_, &until)| until <= now)
                    .map(|(&client, _)| (b.id, client))
            })
            .collect();
        for (block, client) in due {
            self.end_grant(block, client);
        }
        let ended: Vec<(SessionId, ClientId)> = self
            .sessions
            .values()
            .flat_map(|s| {
                s.shares
                    .iter()
                    .filter(|&(_, share)| share.until <= now)
                    .map(|(&client, _)| (s.id, client))
            })
            .collect();
        for (session, client) in ended {
            self.end_share(session, client);
        }
    }

    /// Succeeds when `owner` owns `block` and may grant its lease; on a
    /// shared server (D232) also, for a block with no owner, a client of
    /// the principal that created its session.
    fn authorize_granter(&self, owner: ClientId, block: BlockId) -> Result<(), Error> {
        let target = self.blocks.get(&block).ok_or(Error::UnknownBlock(block))?;
        if target.owner.is_none() {
            if self.shared_account.is_none() {
                return Err(Error::Unowned(block));
            }
            return match self.is_creator(owner, block) {
                true => Ok(()),
                false => Err(Error::NotOwner {
                    client: owner,
                    block,
                }),
            };
        }
        self.authorize_owner(owner, block)
    }

    /// Whether `client` is of the principal that created `block`'s session
    /// (the server's account for a session with no creator, D164).
    fn is_creator(&self, client: ClientId, block: BlockId) -> bool {
        let Some(asker) = self.clients.get(&client).map(|c| c.principal.id()) else {
            return false;
        };
        let creator = self
            .blocks
            .get(&block)
            .and_then(|b| self.windows.get(&b.window))
            .and_then(|w| self.sessions.get(&w.session))
            .and_then(Session::creator)
            .or(self.shared_account.as_ref());
        creator.is_some_and(|c| c.id() == asker)
    }

    /// Whether the open `block` takes `client`'s lease without a grant:
    /// always, but on a shared server only for its creator's principal and
    /// the server's own account.
    fn may_lease_here(&self, client: ClientId, block: BlockId) -> bool {
        let Some(account) = self.shared_account.as_ref() else {
            return true;
        };
        self.is_creator(client, block)
            || self
                .clients
                .get(&client)
                .is_some_and(|c| c.principal.id() == account.id())
    }

    /// Removes `client`'s grant on `block`, if any, and the lease it holds
    /// there.
    fn end_grant(&mut self, block: BlockId, client: ClientId) {
        let Some(target) = self.blocks.get_mut(&block) else {
            return;
        };
        if target.grants.remove(&client).is_none() {
            return;
        }
        let watched = target.watching.remove(&client);
        self.events.push(Event::GrantChanged {
            block,
            client,
            until: None,
        });
        self.drop_lease_if_held(client, block);
        // A watcher's grant was its only way in: it leaves the block too.
        let attached = self
            .clients
            .get(&client)
            .is_some_and(|c| c.attached == Some(block));
        if watched && attached && self.authorize_attach(client, block).is_err() {
            self.unattach(client);
        }
    }

    /// On a shared server (D232), succeeds when `client` may rename or
    /// close `target`: it is of the server's own account or of the
    /// principal that created the session `target` is in (the C33 rule). A
    /// client target is the account's or its own principal's alone, as
    /// for disconnect (D161). An unshared server and an unknown target are
    /// left to their own rules.
    pub fn authorize_manage(&self, client: ClientId, target: EntityId) -> Result<(), Error> {
        let Some(account) = self.shared_account.as_ref() else {
            return Ok(());
        };
        if let EntityId::Client(other) = target {
            return self.authorize_client(client, other, account);
        }
        let session = match target {
            EntityId::Session(s) => Some(s),
            EntityId::Window(w) => self.windows.get(&w).map(|w| w.session),
            EntityId::Block(b) => self
                .blocks
                .get(&b)
                .and_then(|b| self.windows.get(&b.window))
                .map(|w| w.session),
            EntityId::Client(_) => None,
        };
        let Some(session) = session.and_then(|s| self.sessions.get(&s)) else {
            return Ok(());
        };
        let caller = self
            .clients
            .get(&client)
            .ok_or(Error::UnknownClient(client))?
            .principal
            .id();
        let allowed = caller == account.id() || session.creator().is_some_and(|c| c.id() == caller);
        match allowed {
            true => Ok(()),
            false => Err(Error::NotCreator { client }),
        }
    }

    /// `client` may manage the connection `other`: it is of the server's
    /// `account` or of `other`'s own principal. An unknown `other` is
    /// left to the caller's own check.
    fn authorize_client(
        &self,
        client: ClientId,
        other: ClientId,
        account: &Principal,
    ) -> Result<(), Error> {
        let caller = self
            .clients
            .get(&client)
            .ok_or(Error::UnknownClient(client))?
            .principal
            .id();
        let Some(other) = self.clients.get(&other) else {
            return Ok(());
        };
        match caller == account.id() || caller == other.principal.id() {
            true => Ok(()),
            false => Err(Error::NotCreator { client }),
        }
    }

    /// Whether this is a shared server (D232).
    pub fn is_shared(&self) -> bool {
        self.shared_account.is_some()
    }

    /// The clients to tell that `client` asks for `block`'s lease (C77): its
    /// owner; on a shared server, for a block with none, every client of
    /// the principal that may grant it, the creator's. Empty when no one
    /// can be asked; [`Error::Orphaned`] for an owner-only block whose owner is
    /// away.
    pub fn lease_askees(&self, block: BlockId) -> Result<Vec<ClientId>, Error> {
        let target = self.blocks.get(&block).ok_or(Error::UnknownBlock(block))?;
        if target.input == InputMode::Open && self.shared_account.is_none() {
            return Ok(Vec::new());
        }
        if let Some(owner) = target.owner.as_ref() {
            return owner.client.map(|c| vec![c]).ok_or(Error::Orphaned(block));
        }
        if self.shared_account.is_none() {
            return Ok(Vec::new());
        }
        let creator = self
            .blocks
            .get(&block)
            .and_then(|b| self.windows.get(&b.window))
            .and_then(|w| self.sessions.get(&w.session))
            .and_then(Session::creator)
            .or(self.shared_account.as_ref())
            .map(Principal::id);
        Ok(self
            .clients
            .iter()
            .filter(|(_, c)| Some(c.principal.id()) == creator)
            .map(|(id, _)| *id)
            .collect())
    }

    /// Succeeds when `client` may change `block`: it has no owner, or
    /// `client` owns it (C46).
    pub fn authorize_owner(&self, client: ClientId, block: BlockId) -> Result<(), Error> {
        let target = self.blocks.get(&block).ok_or(Error::UnknownBlock(block))?;
        match target.owner.as_ref().map(|o| o.client) {
            None => Ok(()),
            Some(Some(owner)) if owner == client => Ok(()),
            Some(Some(_)) => Err(Error::NotOwner { client, block }),
            Some(None) => Err(Error::Orphaned(block)),
        }
    }

    /// Succeeds when `client` may close `block`: as [`Self::authorize_owner`],
    /// and also, once the block is orphaned, for a client of its owner's
    /// principal, to clean it up.
    pub fn authorize_close(&self, client: ClientId, block: BlockId) -> Result<(), Error> {
        self.authorize_manage(client, EntityId::Block(block))?;
        let refused = match self.authorize_owner(client, block) {
            Err(Error::Orphaned(b)) => Error::Orphaned(b),
            other => return other,
        };
        let caller = self
            .clients
            .get(&client)
            .ok_or(Error::UnknownClient(client))?;
        let theirs = self
            .blocks
            .get(&block)
            .and_then(|b| b.owner.as_ref())
            .is_some_and(|o| o.principal.id() == caller.principal.id());
        if theirs {
            return Ok(());
        }
        Err(refused)
    }

    /// Succeeds when `client` may close `window`: it may manage it and close
    /// every block in it, so closing a window never closes what a block
    /// close would refuse (D595).
    pub fn authorize_close_window(&self, client: ClientId, window: WindowId) -> Result<(), Error> {
        self.authorize_manage(client, EntityId::Window(window))?;
        let target = self
            .windows
            .get(&window)
            .ok_or(Error::UnknownWindow(window))?;
        target
            .blocks
            .iter()
            .try_for_each(|&block| self.authorize_close(client, block))
    }

    /// Whether `client` owns any block.
    pub fn owns_any(&self, client: ClientId) -> bool {
        self.blocks
            .values()
            .any(|b| b.owner.as_ref().and_then(|o| o.client) == Some(client))
    }

    /// Gives the client the block's input lease. The client must be attached
    /// to the block, and the lease must be free or already the client's. An
    /// orphaned block's lease is never given.
    pub fn acquire_lease(&mut self, client: ClientId, block: BlockId) -> Result<(), Error> {
        let target = self.attached_block(client, block)?;
        if target.owner.as_ref().is_some_and(Owner::is_orphaned) {
            return Err(Error::Orphaned(block));
        }
        let owner = target.owner.as_ref().and_then(|o| o.client);
        let granted = target.grants.contains_key(&client) && !target.watching.contains(&client);
        let gated = match target.input {
            InputMode::OwnerOnly => owner != Some(client) && !granted,
            InputMode::Open => !granted && !self.may_lease_here(client, block),
        };
        if gated {
            return Err(Error::InputGated(block));
        }
        let holder = target.lease;
        match holder {
            Some(h) if h == client => return Ok(()),
            Some(h) => return Err(Error::LeaseHeld { block, holder: h }),
            None => {}
        }
        if let Some(b) = self.blocks.get_mut(&block) {
            b.lease = Some(client);
        }
        self.events.push(Event::LeaseChanged {
            block,
            holder: Some(client),
        });
        Ok(())
    }

    pub fn release_lease(&mut self, client: ClientId, block: BlockId) -> Result<(), Error> {
        self.authorize_input(client, block)?;
        self.drop_lease_if_held(client, block);
        Ok(())
    }

    /// Succeeds when the client may write input to the block.
    pub fn authorize_input(&self, client: ClientId, block: BlockId) -> Result<(), Error> {
        let target = self.attached_block(client, block)?;
        if target.lease == Some(client) {
            return Ok(());
        }
        Err(Error::NoLease { client, block })
    }

    fn attached_block(&self, client: ClientId, block: BlockId) -> Result<&Block, Error> {
        let c = self
            .clients
            .get(&client)
            .ok_or(Error::UnknownClient(client))?;
        let target = self.blocks.get(&block).ok_or(Error::UnknownBlock(block))?;
        if c.attached != Some(block) {
            return Err(Error::NotAttached { client, block });
        }
        Ok(target)
    }

    /// Orphans every block `client` owns, ending the lease on each.
    fn orphan_blocks_of(&mut self, client: ClientId) {
        let owned: Vec<BlockId> = self
            .blocks
            .values()
            .filter(|b| b.owner.as_ref().and_then(|o| o.client) == Some(client))
            .map(|b| b.id)
            .collect();
        for block in owned {
            let Some(target) = self.blocks.get_mut(&block) else {
                continue;
            };
            if let Some(owner) = target.owner.as_mut() {
                owner.client = None;
            }
            if target.lease.take().is_some() {
                self.events.push(Event::LeaseChanged {
                    block,
                    holder: None,
                });
            }
            let granted: Vec<ClientId> = target.grants.keys().copied().collect();
            for client in granted {
                self.end_grant(block, client);
            }
        }
    }

    /// Ends every grant `client` holds, and every share it holds or made
    /// (a share ends with its sharer, C14): it is gone.
    fn end_grants_of(&mut self, client: ClientId) {
        let shared: Vec<(SessionId, ClientId)> = self
            .sessions
            .values()
            .flat_map(|s| {
                s.shares
                    .iter()
                    .filter(|(watcher, share)| **watcher == client || share.by == client)
                    .map(|(watcher, _)| (s.id, *watcher))
            })
            .collect();
        for (session, watcher) in shared {
            self.end_share(session, watcher);
        }
        let granted: Vec<BlockId> = self
            .blocks
            .values()
            .filter(|b| b.grants.contains_key(&client))
            .map(|b| b.id)
            .collect();
        for block in granted {
            self.end_grant(block, client);
        }
    }

    fn unattach(&mut self, client: ClientId) {
        let Some(block) = self
            .clients
            .get_mut(&client)
            .and_then(|c| c.attached.take())
        else {
            return;
        };
        self.drop_lease_if_held(client, block);
        self.events.push(Event::Detached { client, block });
    }

    fn drop_lease_if_held(&mut self, client: ClientId, block: BlockId) {
        let Some(target) = self.blocks.get_mut(&block) else {
            return;
        };
        if target.lease != Some(client) {
            return;
        }
        target.lease = None;
        self.events.push(Event::LeaseChanged {
            block,
            holder: None,
        });
    }

    /// Removes the window and its blocks; the caller unlinks it from its session.
    fn remove_window(&mut self, window: WindowId) {
        let Some(removed) = self.windows.remove(&window) else {
            return;
        };
        for block in removed.blocks {
            self.remove_block(block);
        }
        self.events.push(Event::WindowClosed { window });
    }

    /// Removes the block after detaching its clients; the caller unlinks it from its window.
    fn remove_block(&mut self, block: BlockId) {
        let attached: Vec<ClientId> = self
            .clients
            .values()
            .filter(|c| c.attached == Some(block))
            .map(|c| c.id)
            .collect();
        for client in attached {
            self.unattach(client);
        }
        self.blocks.remove(&block);
        self.events.push(Event::BlockClosed { block });
    }
}

#[cfg(test)]
mod tests;
