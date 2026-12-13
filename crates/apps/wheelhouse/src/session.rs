//! The server's sessions as the GUI window shows them, as the server tells
//! it: each session's name, its windows in order with their layouts, the
//! window shown and the clients attached. The top strip draws the current
//! session (handoff D105), the switcher lists them all (gui-design D60),
//! and switching windows or sessions follows it.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use rusty_mux_core::{BlockId, ClientId, Event, Float, Layout, Principal, SessionId, WindowId};
use rusty_mux_proto::{AgentMeta, Entry, Message};
use rusty_term::gui::source::{
    OverviewCard, OverviewTile, Peer, Session, SessionChoice, WindowTab,
};

use crate::keys::Keys;
use crate::tree::tree;

/// One of the server's sessions.
#[derive(Debug, Clone, PartialEq)]
struct Sess {
    id: SessionId,
    name: String,
    /// Its active window, as the server last said.
    active: Option<WindowId>,
}

/// One of a session's windows.
#[derive(Debug, Clone, PartialEq)]
struct Win {
    id: WindowId,
    session: SessionId,
    name: String,
    layout: Option<Layout>,
    focused: Option<BlockId>,
    /// The block shown alone, if any.
    zoomed: Option<BlockId>,
    /// The floating blocks, back to front (C42).
    floats: Vec<Float>,
}

impl Win {
    /// Whether the window has anything to show: a tiled layout or floats.
    fn shows(&self) -> bool {
        self.layout.is_some() || !self.floats.is_empty()
    }
}

/// A block, as the List and events tell it.
#[derive(Debug, Clone, PartialEq)]
struct Blk {
    window: WindowId,
    /// Empty until it is named.
    name: String,
    title: String,
    /// When this client saw it leave its window's layout, if it did.
    detached: Option<Instant>,
    /// Who works it, when the server says (D336).
    agent: Option<AgentMeta>,
    /// Its list was read to the end, so a missing `agent` means no agent
    /// works it. A block seen only by a live event, or by a list entry not
    /// yet followed by its `Entry::Agent`, is not settled.
    settled: bool,
    /// Its program ended and the server holds the block (C78).
    exited: bool,
    /// Whose input lease it is.
    holder: Option<ClientId>,
}

/// A detached block of the shown window (gui-design D61).
#[derive(Debug, Clone, PartialEq)]
pub struct DetachedBlock {
    pub block: BlockId,
    /// Its name, else its title; empty for neither.
    pub name: String,
    pub since: Option<Instant>,
}

/// A connected client.
#[derive(Debug, Clone, Default, PartialEq)]
struct Client {
    /// Who the server verified it to be.
    principal: Option<Principal>,
    /// Empty until it is named.
    name: String,
    /// The block whose output it receives, if any.
    attached: Option<BlockId>,
    /// It can be asked to show a session (C64).
    showable: bool,
}

/// What an event changed for the GUI window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Nothing it shows.
    None,
    /// Only the strip or the switcher.
    Strip,
    /// The shown window's layout, and the strip's thumbnail of it.
    Layout,
    /// The shown window's floating blocks (C42).
    Floats,
    /// The shown window's focus moved to the block.
    Focus(BlockId),
    /// Another window is shown now.
    Shown,
    /// The shown window has no blocks left; the GUI asks for this window
    /// instead, and shows it when the server makes it active.
    Emptied(WindowId),
    /// A client's name, which a block header may show.
    Holders,
    /// Nothing is left to show: the session or its last window closed.
    Gone,
}

/// The server's sessions, and the one the GUI window shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The session shown.
    session: SessionId,
    /// Where the sessions run, as the strip says "on {host}".
    host: String,
    /// Every session, in the order the server listed them.
    sessions: Vec<Sess>,
    /// Every session's windows, each session's in order.
    windows: Vec<Win>,
    /// Every block: its window, to tell which session a client is
    /// attached to and which blocks are detached, and its name.
    blocks: HashMap<BlockId, Blk>,
    shown: WindowId,
    /// Every connected client and who the server verified it to be.
    clients: HashMap<ClientId, Client>,
    /// The server tells the session's active window, so the shown window
    /// follows it; without, the GUI ends with its first window.
    follows_active: bool,
    /// The shown session's name once a reconnect found it gone (handoff
    /// D114): nothing is shown until another session is picked.
    ended: Option<String>,
    /// This window's own control client, to leave it out of its peers.
    me: Option<ClientId>,
    /// The server tells who works each block ([`Features::AGENT_META`]),
    /// so the session overview has something to group by.
    knows_agents: bool,
}

impl Model {
    /// The sessions in a List's `entries`, showing `block`'s window.
    pub fn from_list(
        entries: &[Message],
        block: BlockId,
        host: String,
        follows_active: bool,
    ) -> Result<Self, String> {
        let shown = entries
            .iter()
            .find_map(|m| match entry(m)? {
                Entry::Block {
                    block: b, window, ..
                } if *b == block => Some(*window),
                _ => None,
            })
            .ok_or_else(|| format!("unknown block {block}"))?;
        let session = entries
            .iter()
            .find_map(|m| match entry(m)? {
                Entry::Window {
                    window, session, ..
                } if *window == shown => Some(*session),
                _ => None,
            })
            .ok_or("the block's window is in no session")?;
        let mut model = Self {
            session,
            host,
            sessions: Vec::new(),
            windows: Vec::new(),
            blocks: HashMap::new(),
            shown,
            clients: HashMap::new(),
            follows_active,
            ended: None,
            me: None,
            knows_agents: false,
        };
        for m in entries {
            if let Some(e) = entry(m) {
                model.take(e);
            }
        }
        model.settle();
        Ok(model)
    }

    /// The whole list is read: each block's `Entry::Agent`, if any, has been
    /// seen, so a block with none is no agent's.
    fn settle(&mut self) {
        self.blocks.values_mut().for_each(|b| b.settled = true);
    }

    /// The blocks this model holds now: what a List sent now covers.
    pub fn block_ids(&self) -> Vec<BlockId> {
        self.blocks.keys().copied().collect()
    }

    /// A List sent while `ids` were the blocks is read to the end: those
    /// of them still here are settled. A block made after it was sent is
    /// not (its own List is yet to come). Whether any block changed.
    pub fn settle_listed(&mut self, ids: &[BlockId]) -> bool {
        let mut changed = false;
        for (_, b) in self.blocks.iter_mut().filter(|(id, _)| ids.contains(id)) {
            changed |= !std::mem::replace(&mut b.settled, true);
        }
        changed
    }

    /// The same session from a fresh List's `entries`, after a reconnect
    /// (handoff D111): its active window when the server tells it, else
    /// the window shown before, else its first with blocks. Blocks keep
    /// when they were detached. When the session is gone it shows
    /// nothing and is [`Self::ended`] (handoff D114).
    pub fn relisted(&self, entries: &[Message]) -> Self {
        let mut model = Self {
            session: self.session,
            host: self.host.clone(),
            sessions: Vec::new(),
            windows: Vec::new(),
            blocks: HashMap::new(),
            shown: self.shown,
            clients: HashMap::new(),
            follows_active: self.follows_active,
            ended: self.ended.clone(),
            me: self.me,
            knows_agents: self.knows_agents,
        };
        for e in entries.iter().filter_map(entry) {
            model.take(e);
        }
        for (id, b) in &mut model.blocks {
            b.detached = self.blocks.get(id).and_then(|old| old.detached);
        }
        model.settle();
        let kept = model.window(self.shown).map(|w| w.id);
        let first = model.window_to_show(model.session);
        let shown = match self.follows_active {
            true => first.or(kept),
            false => kept.or(first),
        };
        match (model.sess(model.session), shown) {
            (Some(_), Some(shown)) => model.shown = shown,
            _ => model.ended = Some(self.session_name()),
        }
        model
    }

    /// The shown session's name once a reconnect found it gone.
    pub fn ended(&self) -> Option<&str> {
        self.ended.as_deref()
    }

    /// The shown session's name, kept after it ended.
    fn session_name(&self) -> String {
        match (&self.ended, self.sess(self.session)) {
            (Some(name), _) => name.clone(),
            (None, Some(s)) => s.name.clone(),
            (None, None) => String::new(),
        }
    }

    /// What a block header calls `client` (gui-design D48): its name, else
    /// who it is, else "Another client".
    pub fn client_name(&self, client: ClientId) -> String {
        let Some(c) = self.clients.get(&client) else {
            return "Another client".into();
        };
        if !c.name.is_empty() {
            return c.name.clone();
        }
        match &c.principal {
            Some(p) if !p.user().is_empty() => p.user().to_owned(),
            Some(p) => p.id().to_owned(),
            None => "Another client".into(),
        }
    }

    /// The shown session's blocks, for their headers, the strip's
    /// thumbnails and the detached list: those laid out, window by
    /// window, then the detached ones.
    pub fn session_blocks(&self) -> Vec<BlockId> {
        let mut blocks: Vec<BlockId> = self
            .own_windows()
            .filter_map(|w| w.layout.as_ref())
            .flat_map(Layout::blocks)
            .collect();
        let mut detached: Vec<BlockId> = self
            .blocks
            .iter()
            .filter(|(id, b)| {
                !blocks.contains(id)
                    && self
                        .window(b.window)
                        .is_some_and(|w| w.session == self.session)
            })
            .map(|(&id, _)| id)
            .collect();
        detached.sort_unstable();
        blocks.extend(detached);
        blocks
    }

    /// The shown window's detached blocks (gui-design D61): listed in it
    /// but out of its layout. Newest first; those detached before this
    /// client saw it last, by id.
    pub fn detached(&self) -> Vec<DetachedBlock> {
        let laid_out = self.shown_blocks();
        let mut out: Vec<DetachedBlock> = self
            .blocks
            .iter()
            .filter(|(id, b)| b.window == self.shown && !laid_out.contains(id))
            .map(|(&block, b)| DetachedBlock {
                block,
                name: if b.name.is_empty() {
                    b.title.clone()
                } else {
                    b.name.clone()
                },
                since: b.detached,
            })
            .collect();
        out.sort_by(|a, b| b.since.cmp(&a.since).then(a.block.cmp(&b.block)));
        out
    }

    /// The session shown.
    pub fn session_id(&self) -> SessionId {
        self.session
    }

    /// The window shown.
    pub fn shown(&self) -> WindowId {
        self.shown
    }

    /// The shown window's layout and focused block.
    pub fn view(&self) -> (Option<&Layout>, Option<BlockId>) {
        match self.window(self.shown) {
            Some(w) => (w.layout.as_ref(), w.focused),
            None => (None, None),
        }
    }

    /// The block the shown window shows alone, if any.
    pub fn zoomed(&self) -> Option<BlockId> {
        self.window(self.shown).and_then(|w| w.zoomed)
    }

    /// The shown window's floating blocks, back to front (C42).
    pub fn floats(&self) -> Vec<Float> {
        self.window(self.shown)
            .map(|w| w.floats.clone())
            .unwrap_or_default()
    }

    /// The blocks drawn in the shown window, tiled or floating.
    pub fn shown_blocks(&self) -> Vec<BlockId> {
        let mut blocks = self.view().0.map(Layout::blocks).unwrap_or_default();
        blocks.extend(self.floats().iter().map(|f| f.block));
        blocks
    }

    /// `window`'s floats are `floats` now: what the shown window shows
    /// changes only when it is that one and they differ. A shown window
    /// with no tile has only its floats to show: when they change it is
    /// the whole scene that does (C42).
    fn floated(&mut self, window: WindowId, floats: &[Float]) -> Change {
        let shown = window == self.shown;
        let change = self.with_window(window, |w| {
            if w.floats == floats {
                return Change::None;
            }
            w.floats = floats.to_vec();
            match (shown, w.layout.is_some()) {
                (false, _) => Change::Strip,
                (true, true) => Change::Floats,
                (true, false) => Change::Layout,
            }
        });
        if change != Change::Layout || !self.follows_active {
            return change;
        }
        self.nothing_tiled()
    }

    /// The shown window has no tile: it shows its detached blocks or its
    /// floats if it has any (D61, C42); else the last block ended and the
    /// server keeps the window, so move to a neighbour that shows blocks,
    /// the one before it first; with none, the GUI ends as before.
    fn nothing_tiled(&self) -> Change {
        if !self.detached().is_empty() || !self.floats().is_empty() {
            return Change::Layout;
        }
        match self.neighbour() {
            Some(next) => Change::Emptied(next),
            None => Change::Layout,
        }
    }

    /// Show `session` instead (gui-design D60, handoff D109): its active
    /// window, else its first with blocks. Whether it is shown now; a
    /// session with no blocks to show, the shown one, or an unknown one
    /// changes nothing.
    pub fn switch(&mut self, session: SessionId) -> bool {
        if session == self.session {
            return false;
        }
        let Some(window) = self.window_to_show(session) else {
            return false;
        };
        self.session = session;
        self.shown = window;
        self.ended = None;
        true
    }

    /// The session as the strip and the switcher show it; sessions keyed
    /// by `sessions`, windows by `windows`, blocks by `blocks`.
    pub fn session(&self, keys: &mut StripKeys<'_>) -> Session {
        Session {
            name: self.session_name(),
            host: self.host.clone(),
            windows: self
                .own_windows()
                .map(|w| WindowTab {
                    key: keys.windows.key(w.id),
                    name: w.name.clone(),
                    tree: w.layout.as_ref().map(|l| tree(l, keys.blocks)),
                    shown: w.id == self.shown,
                })
                .collect(),
            // This client counts, before any of its blocks is listed.
            clients: self.clients_of(self.session).max(1),
            // Reached over a local socket: the server runs here.
            local: true,
            // Other hosts come with the hub (C58).
            hosts: Vec::new(),
            sessions: self
                .sessions
                .iter()
                .map(|s| SessionChoice {
                    key: keys.sessions.key(s.id),
                    name: s.name.clone(),
                    windows: self.windows.iter().filter(|w| w.session == s.id).count(),
                    clients: self.clients_of(s.id),
                    current: s.id == self.session,
                    can_show: self.window_to_show(s.id).is_some(),
                })
                .collect(),
            // The source fills these in when it can put one back.
            detached: Vec::new(),
            peers: self.peers(keys.peers),
            overview: self.knows_agents.then(|| self.overview(keys)),
        }
    }

    /// Says whether the server tells who works each block.
    pub fn set_knows_agents(&mut self, knows: bool) {
        self.knows_agents = knows;
    }

    /// The shown session's blocks grouped by the card their agent works
    /// (D336), in order of first appearance, the blocks with no card last;
    /// the same grouping as `rusty-mux-ctl overview`.
    fn overview(&self, keys: &mut StripKeys<'_>) -> Vec<OverviewCard> {
        let mut cards: Vec<OverviewCard> = Vec::new();
        for id in self.session_blocks() {
            let Some(b) = self.blocks.get(&id) else {
                continue;
            };
            let name = match &b.agent {
                Some(m) => m.agent.clone(),
                None if b.name.is_empty() => b.title.clone(),
                None => b.name.clone(),
            };
            let tile = OverviewTile {
                key: keys.blocks.key(id),
                window: keys.windows.key(b.window),
                name,
                role: b.agent.as_ref().map(|m| m.role.clone()).unwrap_or_default(),
                // False only when the whole list was read and none works it.
                agent: b.agent.is_some() || !b.settled,
                exited: b.exited,
                detached: b.detached.is_some() || !self.laid_out(id),
                holder: b
                    .holder
                    .filter(|h| Some(*h) != self.me)
                    .map(|h| self.client_name(h)),
            };
            let card = b
                .agent
                .as_ref()
                .map(|m| m.card.as_str())
                .filter(|c| !c.is_empty());
            match cards.iter_mut().find(|c| c.card.as_deref() == card) {
                Some(c) => c.tiles.push(tile),
                None => cards.push(OverviewCard {
                    card: card.map(str::to_owned),
                    tiles: vec![tile],
                }),
            }
        }
        cards.sort_by_key(|c| c.card.is_none());
        cards
    }

    /// Whether `block` is in its window's layout or floats.
    fn laid_out(&self, block: BlockId) -> bool {
        self.windows.iter().any(|w| {
            w.layout
                .as_ref()
                .is_some_and(|l| l.blocks().contains(&block))
                || w.floats.iter().any(|f| f.block == block)
        })
    }

    /// Says which client is this window's own (C64).
    pub fn set_me(&mut self, me: ClientId) {
        self.me = Some(me);
    }

    /// The account's windows that can be asked to show a session, this one
    /// left out (C64, gui-design D94): "Window {n}", n counting them with
    /// this one in the order of their ids, then the client's name when it
    /// has one. A client of another account, or one that can't show, is
    /// no window of this one; with no principal known there are none.
    fn windows_of_account(&self) -> Vec<(ClientId, usize)> {
        let mine = self
            .me
            .and_then(|me| self.clients.get(&me))
            .and_then(|c| c.principal.as_ref());
        let Some(mine) = mine else {
            return Vec::new();
        };
        let mut ids: Vec<ClientId> = self
            .clients
            .iter()
            .filter(|(_, c)| c.showable && c.principal.as_ref() == Some(mine))
            .map(|(id, _)| *id)
            .collect();
        ids.sort_by_key(|id| id.uuid());
        ids.into_iter()
            .enumerate()
            .map(|(i, id)| (id, i + 1))
            .collect()
    }

    fn peers(&self, keys: &mut Keys<ClientId>) -> Vec<Peer> {
        self.windows_of_account()
            .into_iter()
            .filter(|(id, _)| Some(*id) != self.me)
            .map(|(id, n)| Peer {
                key: keys.key(id),
                label: self.window_label(id, n),
            })
            .collect()
    }

    /// "Window {n}", with `client`'s name after it when it has one.
    fn window_label(&self, client: ClientId, n: usize) -> String {
        match self.clients.get(&client).map(|c| c.name.as_str()) {
            Some(name) if !name.is_empty() => format!("Window {n}, {name}"),
            _ => format!("Window {n}"),
        }
    }

    /// What a push from `client` calls the window it came from (C64).
    pub fn window_name(&self, client: ClientId) -> String {
        let n = self
            .windows_of_account()
            .into_iter()
            .find(|(id, _)| *id == client)
            .map(|(_, n)| n);
        match n {
            Some(n) => self.window_label(client, n),
            None => self.client_name(client),
        }
    }

    /// Note a List entry: a new session, window, block or client, or a
    /// name.
    pub fn take(&mut self, entry: &Entry) -> Change {
        match entry {
            Entry::Session {
                session,
                name,
                active,
                ..
            } => {
                let sess = Sess {
                    id: *session,
                    name: name.clone(),
                    active: *active,
                };
                match self.sessions.iter_mut().find(|s| s.id == *session) {
                    Some(s) => *s = sess,
                    None => self.sessions.push(sess),
                }
                Change::Strip
            }
            Entry::Window {
                window,
                session,
                name,
                layout,
                focused,
                zoomed,
            } => {
                let mut win = Win {
                    id: *window,
                    session: *session,
                    name: name.clone(),
                    layout: layout.clone(),
                    focused: *focused,
                    zoomed: *zoomed,
                    floats: Vec::new(),
                };
                match self.windows.iter_mut().find(|w| w.id == *window) {
                    // The floats come in their own entry, only while it has
                    // some, and after this one: what is known stays.
                    Some(w) => {
                        win.floats = std::mem::take(&mut w.floats);
                        *w = win;
                    }
                    None => self.windows.push(win),
                }
                Change::Strip
            }
            Entry::Floats { window, floats } => self.floated(*window, floats),
            Entry::Agent { block, meta } => match self.blocks.get_mut(block) {
                Some(b) if b.agent.as_ref() != Some(meta) => {
                    b.agent = Some(meta.clone());
                    Change::Strip
                }
                _ => Change::None,
            },
            // The launch key is for a launcher's lookup, not for a strip.
            Entry::LaunchKey { .. } => Change::None,
            Entry::Block {
                block,
                window,
                name,
                title,
                exited,
                holder,
                ..
            } => {
                let old = self.blocks.get(block);
                let detached = old.and_then(|b| b.detached);
                // An Agent entry follows its block's, so what is known stays.
                let agent = old.and_then(|b| b.agent.clone());
                let settled = old.is_some_and(|b| b.settled);
                let blk = Blk {
                    window: *window,
                    name: name.clone(),
                    title: title.clone(),
                    detached,
                    agent,
                    settled,
                    exited: *exited,
                    holder: *holder,
                };
                match self.blocks.insert(*block, blk.clone()) {
                    Some(was) if was == blk => Change::None,
                    _ => Change::Strip,
                }
            }
            Entry::Client {
                client,
                principal,
                name,
                attached,
                showable,
                ..
            } => {
                let c = Client {
                    principal: principal.clone(),
                    name: name.clone(),
                    attached: *attached,
                    showable: *showable == Some(true),
                };
                self.clients.insert(*client, c);
                Change::Strip
            }
        }
    }

    /// Apply a server event.
    pub fn apply(&mut self, event: &Event) -> Change {
        match event {
            Event::SessionCreated { session } => {
                if !self.sessions.iter().any(|s| s.id == *session) {
                    self.sessions.push(Sess {
                        id: *session,
                        name: String::new(),
                        active: None,
                    });
                }
                Change::Strip
            }
            Event::SessionRenamed { session, name } => match self.sess_mut(*session) {
                Some(s) => {
                    s.name.clone_from(name);
                    Change::Strip
                }
                None => Change::None,
            },
            Event::SessionClosed { session } if *session == self.session => Change::Gone,
            Event::SessionClosed { session } => {
                self.sessions.retain(|s| s.id != *session);
                self.windows.retain(|w| w.session != *session);
                Change::Strip
            }
            Event::WindowCreated { window, session } => {
                if !self.windows.iter().any(|w| w.id == *window) {
                    self.windows.push(Win {
                        id: *window,
                        session: *session,
                        name: String::new(),
                        layout: None,
                        focused: None,
                        zoomed: None,
                        floats: Vec::new(),
                    });
                }
                Change::Strip
            }
            Event::WindowRenamed { window, name } => self.with_window(*window, |w| {
                w.name.clone_from(name);
                Change::Strip
            }),
            Event::WindowMoved { window, index } => self.moved(*window, *index),
            Event::WindowClosed { window } => {
                let Some(at) = self.windows.iter().position(|w| w.id == *window) else {
                    return Change::None;
                };
                self.windows.remove(at);
                // The server makes another window active, which is shown
                // when it says so; an older server can't, so the GUI ends.
                let none_left = !self.own_windows().any(|_| true);
                if *window == self.shown && (!self.follows_active || none_left) {
                    return Change::Gone;
                }
                Change::Strip
            }
            Event::ActiveWindowChanged { session, window } => self.activated(*session, *window),
            Event::LayoutChanged {
                window,
                layout,
                zoomed,
            } => {
                self.mark_detached(*window, layout.as_ref());
                let shown = *window == self.shown;
                let change = self.with_window(*window, |w| {
                    w.layout.clone_from(layout);
                    w.zoomed = *zoomed;
                    if shown { Change::Layout } else { Change::Strip }
                });
                if change != Change::Layout || layout.is_some() || !self.follows_active {
                    return change;
                }
                self.nothing_tiled()
            }
            Event::FloatsChanged { window, floats } => self.floated(*window, floats),
            Event::FocusChanged { window, block } => {
                let shown = *window == self.shown;
                self.with_window(*window, |w| {
                    w.focused = *block;
                    match block {
                        Some(b) if shown => Change::Focus(*b),
                        _ => Change::None,
                    }
                })
            }
            Event::BlockCreated { block, window, .. } => {
                let blk = Blk {
                    window: *window,
                    name: String::new(),
                    title: String::new(),
                    detached: None,
                    agent: None,
                    settled: false,
                    exited: false,
                    holder: None,
                };
                self.blocks.insert(*block, blk);
                Change::None
            }
            Event::ProgramExited { block, .. } => match self.blocks.get_mut(block) {
                Some(b) if !b.exited => {
                    b.exited = true;
                    Change::Strip
                }
                _ => Change::None,
            },
            Event::LeaseChanged { block, holder } => match self.blocks.get_mut(block) {
                Some(b) if b.holder != *holder => {
                    b.holder = *holder;
                    Change::Strip
                }
                _ => Change::None,
            },
            Event::BlockRenamed { block, name } => match self.blocks.get_mut(block) {
                Some(b) => {
                    b.name.clone_from(name);
                    Change::Strip
                }
                None => Change::None,
            },
            Event::BlockClosed { block } => {
                self.blocks.remove(block);
                Change::None
            }
            Event::ClientConnected { client, principal } => {
                let c = Client {
                    principal: principal.clone(),
                    ..Client::default()
                };
                self.clients.insert(*client, c);
                Change::Strip
            }
            Event::Attached { client, block } => self.attach(*client, Some(*block)),
            Event::Detached { client, .. } => self.attach(*client, None),
            Event::ClientRenamed { client, name } => match self.clients.get_mut(client) {
                Some(c) => {
                    c.name.clone_from(name);
                    Change::Holders
                }
                None => Change::None,
            },
            Event::ClientDisconnected { client } => match self.clients.remove(client) {
                Some(_) => Change::Strip,
                None => Change::None,
            },
            _ => Change::None,
        }
    }

    /// Note when `window`'s blocks leave its layout for `layout`, and
    /// forget it for those back in it. A closed block is gone by now: the
    /// server tells `BlockClosed` before the layout change it causes.
    fn mark_detached(&mut self, window: WindowId, layout: Option<&Layout>) {
        let was = self
            .window(window)
            .and_then(|w| w.layout.as_ref())
            .map(Layout::blocks)
            .unwrap_or_default();
        let now = layout.map(Layout::blocks).unwrap_or_default();
        let at = Instant::now();
        for (id, b) in &mut self.blocks {
            if b.window != window {
                continue;
            }
            if now.contains(id) {
                b.detached = None;
            } else if was.contains(id) {
                b.detached = Some(at);
            }
        }
    }

    /// `session`'s active window is `window` now.
    fn activated(&mut self, session: SessionId, window: Option<WindowId>) -> Change {
        let Some(s) = self.sess_mut(session) else {
            return Change::None;
        };
        s.active = window;
        if session != self.session {
            return Change::Strip;
        }
        match window {
            None => Change::Gone,
            Some(w) if w == self.shown => Change::None,
            Some(w) => {
                if self.window(w).is_none() {
                    return Change::None;
                }
                self.shown = w;
                Change::Shown
            }
        }
    }

    /// A client moved `window` to place `index` among its session's.
    fn moved(&mut self, window: WindowId, index: usize) -> Change {
        let Some(from) = self.windows.iter().position(|w| w.id == window) else {
            return Change::None;
        };
        let w = self.windows.remove(from);
        let session = w.session;
        // The place of its session's window now at `index`, else after
        // its session's last.
        let at = self
            .windows
            .iter()
            .enumerate()
            .filter(|(_, x)| x.session == session)
            .map(|(i, _)| i)
            .nth(index)
            .or_else(|| {
                self.windows
                    .iter()
                    .rposition(|x| x.session == session)
                    .map(|i| i + 1)
            })
            .unwrap_or(self.windows.len());
        self.windows.insert(at, w);
        Change::Strip
    }

    /// `client` now receives `block`'s output, or none.
    fn attach(&mut self, client: ClientId, block: Option<BlockId>) -> Change {
        match self.clients.get_mut(&client) {
            Some(c) => {
                c.attached = block;
                Change::Strip
            }
            None => Change::None,
        }
    }

    /// Distinct people attached to `session`'s blocks (handoff D105); a
    /// client the server could not verify counts on its own.
    fn clients_of(&self, session: SessionId) -> usize {
        let mut people = HashSet::new();
        let mut unverified = 0;
        for c in self.clients.values() {
            let in_session = c
                .attached
                .and_then(|b| self.blocks.get(&b))
                .and_then(|b| self.window(b.window))
                .is_some_and(|w| w.session == session);
            if !in_session {
                continue;
            }
            match &c.principal {
                Some(p) => {
                    people.insert(p.id());
                }
                None => unverified += 1,
            }
        }
        people.len() + unverified
    }

    /// The window a switch to `session` shows: its active one, else its
    /// first with blocks.
    fn window_to_show(&self, session: SessionId) -> Option<WindowId> {
        let laid_out = |w: &&Win| w.session == session && w.shows();
        let active = self.sess(session)?.active;
        self.windows
            .iter()
            .filter(laid_out)
            .find(|w| Some(w.id) == active)
            .or_else(|| self.windows.iter().find(laid_out))
            .map(|w| w.id)
    }

    /// The shown session's windows, in order.
    fn own_windows(&self) -> impl Iterator<Item = &Win> {
        self.windows.iter().filter(|w| w.session == self.session)
    }

    /// The nearest window to the shown one that has blocks, earlier ones
    /// first.
    fn neighbour(&self) -> Option<WindowId> {
        let own: Vec<&Win> = self.own_windows().collect();
        let at = own.iter().position(|w| w.id == self.shown)?;
        let (before, after) = own.split_at(at);
        before
            .iter()
            .rev()
            .chain(after.iter().skip(1))
            .find(|w| w.shows())
            .map(|w| w.id)
    }

    fn sess(&self, session: SessionId) -> Option<&Sess> {
        self.sessions.iter().find(|s| s.id == session)
    }

    fn sess_mut(&mut self, session: SessionId) -> Option<&mut Sess> {
        self.sessions.iter_mut().find(|s| s.id == session)
    }

    fn window(&self, window: WindowId) -> Option<&Win> {
        self.windows.iter().find(|w| w.id == window)
    }

    fn with_window(&mut self, window: WindowId, f: impl FnOnce(&mut Win) -> Change) -> Change {
        match self.windows.iter_mut().find(|w| w.id == window) {
            Some(w) => f(w),
            None => Change::None,
        }
    }
}

/// The keys the window knows the server's ids by.
pub struct StripKeys<'a> {
    pub peers: &'a mut Keys<ClientId>,
    pub sessions: &'a mut Keys<SessionId>,
    pub windows: &'a mut Keys<WindowId>,
    pub blocks: &'a mut Keys,
}

/// The entry a List answer carries, if `m` is one.
fn entry(m: &Message) -> Option<&Entry> {
    match m {
        Message::Entry { entry, .. } => Some(entry),
        _ => None,
    }
}

/// This machine's name, for a session reached over a local socket.
pub fn local_host() -> String {
    #[cfg(unix)]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok());
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(not(any(unix, windows)))]
    let name: Option<String> = None;
    name.map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "localhost".to_owned())
}

#[cfg(test)]
mod tests {
    use super::{Change, Model, StripKeys};
    use crate::keys::Keys;
    use rusty_mux_core::{BlockId, ClientId, Event, Layout, Principal, SessionId, WindowId};
    use rusty_mux_proto::{AgentMeta, Entry, Message};
    use rusty_uuid::Uuid;

    fn ids<T>(f: impl Fn(Uuid) -> T) -> [T; 3] {
        [(); 3].map(|_| f(Uuid::new_v4()))
    }

    fn window(window: WindowId, session: SessionId, name: &str, block: BlockId) -> Message {
        Message::Entry {
            req: 1,
            entry: Entry::Window {
                window,
                session,
                name: name.into(),
                layout: Some(Layout::Block(block)),
                zoomed: None,
                focused: Some(block),
            },
        }
    }

    /// A session "work" with windows `w` (blocks `b`), the first shown.
    fn model(s: SessionId, w: &[WindowId; 3], b: &[BlockId; 3]) -> Model {
        Model::from_list(&list(s, w, b, w[0]), b[0], "box".into(), true).expect("a model")
    }

    /// A List of session "work" with windows `w` (blocks `b`), `active`
    /// its active one.
    fn list(s: SessionId, w: &[WindowId], b: &[BlockId], active: WindowId) -> Vec<Message> {
        let mut list = vec![Message::Entry {
            req: 1,
            entry: Entry::Session {
                session: s,
                name: "work".into(),
                active: Some(active),
                generated: false,
            },
        }];
        for (i, (&w, &b)) in w.iter().zip(b).enumerate() {
            list.push(window(w, s, &format!("w{i}"), b));
            list.push(Message::Entry {
                req: 1,
                entry: Entry::Block {
                    block: b,
                    window: w,
                    size: rusty_mux_core::Size::new(80, 24).expect("a size"),
                    holder: None,
                    title: String::new(),
                    name: String::new(),
                    owner: None,
                    input: rusty_mux_core::InputMode::Open,
                    exited: false,
                },
            });
        }
        list
    }

    #[test]
    fn a_list_after_a_reconnect_shows_the_active_window_or_says_the_session_ended() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let m = model(s, &w, &b);
        let same = m.relisted(&list(s, &w, &b, w[0]));
        assert_eq!(same.ended(), None);
        assert_eq!((same.shown(), same.view().1), (w[0], Some(b[0])));
        // The active window moved while away; the shown one closed.
        let moved = m.relisted(&list(s, &w[1..], &b[1..], w[2]));
        assert_eq!(moved.shown(), w[2]);
        let mut old = model(s, &w, &b);
        old.follows_active = false;
        let kept = old.relisted(&list(s, &w, &b, w[2]));
        assert_eq!(kept.shown(), w[0], "without active windows it stays");
        let other = SessionId::from_uuid(Uuid::new_v4());
        // Gone: the strip keeps its name, nothing is shown, and picking
        // another session shows it.
        let (w2, b2) = (ids(WindowId::from_uuid), ids(BlockId::from_uuid));
        let mut gone = m.relisted(&list(other, &w2, &b2, w2[0]));
        assert_eq!(gone.ended(), Some("work"));
        assert_eq!(strip(&gone).name, "work");
        assert_eq!(gone.view(), (None, None));
        assert!(strip(&gone).sessions.iter().all(|c| !c.current));
        assert!(gone.switch(other));
        assert_eq!((gone.ended(), gone.shown()), (None, w2[0]));
    }

    fn strip(m: &Model) -> rusty_term::gui::source::Session {
        m.session(&mut StripKeys {
            peers: &mut Keys::default(),
            sessions: &mut Keys::default(),
            windows: &mut Keys::default(),
            blocks: &mut Keys::default(),
        })
    }

    #[test]
    fn a_list_gives_the_session_its_windows_in_order_and_the_shown_one() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let m = model(s, &w, &b);
        let got = strip(&m);
        assert_eq!((got.name.as_str(), got.host.as_str()), ("work", "box"));
        let names: Vec<_> = got
            .windows
            .iter()
            .map(|t| (t.name.as_str(), t.shown))
            .collect();
        assert_eq!(names, [("w0", true), ("w1", false), ("w2", false)]);
        assert_eq!(m.view(), (Some(&Layout::Block(b[0])), Some(b[0])));
    }

    #[test]
    fn the_active_window_is_followed_and_unknown_or_same_ignored() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let active = |window| Event::ActiveWindowChanged { session: s, window };
        assert_eq!(m.apply(&active(Some(w[0]))), Change::None);
        assert_eq!(
            m.apply(&active(Some(WindowId::from_uuid(Uuid::new_v4())))),
            Change::None
        );
        assert_eq!(m.apply(&active(Some(w[2]))), Change::Shown);
        assert_eq!((m.shown(), m.view().1), (w[2], Some(b[2])));
        assert_eq!(m.apply(&active(None)), Change::Gone);
    }

    #[test]
    fn closing_the_shown_window_waits_for_the_next_active_one() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        assert_eq!(
            m.apply(&Event::WindowClosed { window: w[0] }),
            Change::Strip
        );
        assert_eq!(strip(&m).windows.len(), 2);
        let mut old = model(s, &w, &b);
        old.follows_active = false;
        assert_eq!(
            old.apply(&Event::WindowClosed { window: w[0] }),
            Change::Gone
        );
    }

    #[test]
    fn layout_and_focus_matter_only_for_the_shown_window_but_thumbnails_follow_all() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let changed = |window, layout| Event::LayoutChanged {
            window,
            layout,
            zoomed: None,
        };
        assert_eq!(m.apply(&changed(w[1], None)), Change::Strip);
        assert_eq!(strip(&m).windows[1].tree, None);
        assert_eq!(
            m.apply(&changed(w[0], Some(Layout::Block(b[1])))),
            Change::Layout
        );
        let focus = |window, block| Event::FocusChanged {
            window,
            block: Some(block),
        };
        assert_eq!(m.apply(&focus(w[1], b[1])), Change::None);
        assert_eq!(m.apply(&focus(w[0], b[2])), Change::Focus(b[2]));
    }

    #[test]
    fn the_shown_windows_zoom_is_kept() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        assert_eq!(m.zoomed(), None);
        let zoom = |window, zoomed| Event::LayoutChanged {
            window,
            layout: Some(Layout::Block(b[0])),
            zoomed,
        };
        m.apply(&zoom(w[1], Some(b[1])));
        assert_eq!(m.zoomed(), None, "another window's zoom");
        assert_eq!(m.apply(&zoom(w[0], Some(b[0]))), Change::Layout);
        assert_eq!(m.zoomed(), Some(b[0]));
        m.apply(&zoom(w[0], None));
        assert_eq!(m.zoomed(), None);
    }

    #[test]
    fn an_emptied_window_hands_over_to_a_neighbour_or_ends() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        // The server says the last block closed, then the layout it left.
        let emptied = |m: &mut Model, i: usize| {
            m.apply(&Event::BlockClosed { block: b[i] });
            m.apply(&Event::LayoutChanged {
                window: w[i],
                layout: None,
                zoomed: None,
            })
        };
        m.apply(&Event::ActiveWindowChanged {
            session: s,
            window: Some(w[1]),
        });
        assert_eq!(
            emptied(&mut m, 1),
            Change::Emptied(w[0]),
            "the one before first"
        );
        m.apply(&Event::ActiveWindowChanged {
            session: s,
            window: Some(w[0]),
        });
        assert_eq!(
            emptied(&mut m, 0),
            Change::Emptied(w[2]),
            "then the one after"
        );
        m.apply(&Event::ActiveWindowChanged {
            session: s,
            window: Some(w[2]),
        });
        assert_eq!(
            emptied(&mut m, 2),
            Change::Layout,
            "none left: the window ends"
        );
    }

    #[test]
    fn windows_are_created_renamed_and_moved() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let new = WindowId::from_uuid(Uuid::new_v4());
        assert_eq!(
            m.apply(&Event::WindowCreated {
                window: new,
                session: s
            }),
            Change::Strip
        );
        let other = SessionId::from_uuid(Uuid::new_v4());
        let elsewhere = WindowId::from_uuid(Uuid::new_v4());
        assert_eq!(
            m.apply(&Event::WindowCreated {
                window: elsewhere,
                session: other
            }),
            Change::Strip,
            "another session's window: only the switcher's count"
        );
        m.apply(&Event::WindowRenamed {
            window: new,
            name: "logs".into(),
        });
        m.apply(&Event::WindowMoved {
            window: new,
            index: 0,
        });
        let names: Vec<_> = strip(&m).windows.into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["logs", "w0", "w1", "w2"]);
        m.apply(&Event::SessionRenamed {
            session: s,
            name: "play".into(),
        });
        assert_eq!(strip(&m).name, "play");
    }

    #[test]
    fn clients_count_people_once_and_never_zero() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        assert_eq!(strip(&m).clients, 1, "this client, before any is listed");
        let me = Principal::new("uid:1000", "me").expect("a principal");
        let you = Principal::new("uid:1001", "you").expect("a principal");
        let [c1, c2, c3] = ids(ClientId::from_uuid);
        for (c, p, block) in [(c1, &me, b[0]), (c2, &me, b[1]), (c3, &you, b[2])] {
            m.apply(&Event::ClientConnected {
                client: c,
                principal: Some(p.clone()),
            });
            m.apply(&Event::Attached { client: c, block });
        }
        assert_eq!(
            strip(&m).clients,
            2,
            "two connections of one person count once"
        );
        m.apply(&Event::ClientDisconnected { client: c3 });
        assert_eq!(strip(&m).clients, 1);
        m.apply(&Event::Detached {
            client: c1,
            block: b[0],
        });
        m.apply(&Event::Detached {
            client: c2,
            block: b[1],
        });
        let control = ClientId::from_uuid(Uuid::new_v4());
        m.apply(&Event::ClientConnected {
            client: control,
            principal: Some(you.clone()),
        });
        assert_eq!(
            strip(&m).clients,
            1,
            "a client attached to no block is not counted, this one is"
        );
    }

    /// A second session "play" with one window `w` holding block `b`,
    /// added to `m` as a List would.
    fn second(m: &mut Model, s: SessionId, w: WindowId, b: BlockId, active: bool) {
        m.take(&Entry::Session {
            session: s,
            name: "play".into(),
            active: active.then_some(w),
            generated: false,
        });
        if let Message::Entry { entry, .. } = window(w, s, "p0", b) {
            m.take(&entry);
        }
        m.take(&Entry::Block {
            block: b,
            window: w,
            size: rusty_mux_core::Size::new(80, 24).expect("a size"),
            holder: None,
            title: String::new(),
            name: String::new(),
            owner: None,
            input: rusty_mux_core::InputMode::Open,
            exited: false,
        });
    }

    #[test]
    fn every_session_is_listed_and_only_the_shown_ones_windows_are_tabs() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let [s2] = [SessionId::from_uuid(Uuid::new_v4())];
        let [w2, b2] = [Uuid::new_v4(), Uuid::new_v4()];
        let (w2, b2) = (WindowId::from_uuid(w2), BlockId::from_uuid(b2));
        second(&mut m, s2, w2, b2, true);
        let got = strip(&m);
        assert_eq!(got.windows.len(), 3, "the other session's window is no tab");
        let rows: Vec<_> = got
            .sessions
            .iter()
            .map(|c| (c.name.as_str(), c.windows, c.current, c.can_show))
            .collect();
        assert_eq!(rows, [("work", 3, true, true), ("play", 1, false, true)]);
        let blocks = m.session_blocks();
        assert_eq!(blocks, b.to_vec(), "the shown session's blocks only");
    }

    #[test]
    fn switching_shows_the_active_window_else_the_first_with_blocks() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let s2 = SessionId::from_uuid(Uuid::new_v4());
        let (w2, b2) = (
            WindowId::from_uuid(Uuid::new_v4()),
            BlockId::from_uuid(Uuid::new_v4()),
        );
        second(&mut m, s2, w2, b2, false);
        assert!(!m.switch(s), "the shown session changes nothing");
        assert!(m.switch(s2));
        assert_eq!((m.session_id(), m.shown()), (s2, w2));
        assert_eq!(m.view(), (Some(&Layout::Block(b2)), Some(b2)));
        let names: Vec<_> = strip(&m).windows.into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["p0"]);
        // Back: the session's active window, not its first.
        m.apply(&Event::ActiveWindowChanged {
            session: s,
            window: Some(w[2]),
        });
        assert!(m.switch(s));
        assert_eq!(m.shown(), w[2]);
    }

    #[test]
    fn the_overview_groups_the_shown_sessions_blocks_by_card() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        assert_eq!(strip(&m).overview, None, "the server never said");
        m.set_knows_agents(true);
        let meta = |agent: &str, role: &str, card: &str| AgentMeta {
            agent: agent.into(),
            role: role.into(),
            card: card.into(),
        };
        m.take(&Entry::Agent {
            block: b[0],
            meta: meta("ann", "builder", "#7"),
        });
        m.take(&Entry::Agent {
            block: b[2],
            meta: meta("bob", "reviewer", "#7"),
        });
        // A block of another session is not in this one's overview.
        let s2 = SessionId::from_uuid(Uuid::new_v4());
        let (w2, b2) = (
            WindowId::from_uuid(Uuid::new_v4()),
            BlockId::from_uuid(Uuid::new_v4()),
        );
        second(&mut m, s2, w2, b2, false);
        m.take(&Entry::Agent {
            block: b2,
            meta: meta("cy", "builder", "#9"),
        });
        let cards = strip(&m).overview.expect("known");
        let shape: Vec<_> = cards
            .iter()
            .map(|c| {
                let names: Vec<_> = c
                    .tiles
                    .iter()
                    .map(|t| (t.name.as_str(), t.role.as_str()))
                    .collect();
                (c.card.as_deref(), names)
            })
            .collect();
        assert_eq!(
            shape,
            [
                (Some("#7"), vec![("ann", "builder"), ("bob", "reviewer")]),
                (None, vec![("", "")]),
            ]
        );
    }

    #[test]
    fn only_a_listed_block_with_no_agent_meta_is_positively_plain() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        m.set_knows_agents(true);
        let flags = |m: &Model| -> Vec<bool> {
            let cards = strip(m).overview.expect("known");
            cards
                .iter()
                .flat_map(|c| &c.tiles)
                .map(|t| t.agent)
                .collect()
        };
        assert_eq!(
            flags(&m),
            [false, false, false],
            "listed to the end, none an agent's"
        );
        // A block a live event made has no list behind it yet.
        let live = BlockId::from_uuid(Uuid::new_v4());
        m.apply(&Event::BlockCreated {
            block: live,
            window: w[0],
            size: rusty_mux_core::Size::new(80, 24).expect("a size"),
        });
        assert!(m.blocks.get(&live).is_some_and(|b| !b.settled));
        // The answer to a List sent before it was made leaves it unsettled;
        // one sent after settles it.
        assert!(!m.settle_listed(&b), "nothing left to settle");
        assert!(m.blocks.get(&live).is_some_and(|b| !b.settled));
        assert!(m.settle_listed(&m.block_ids()), "the live block settled");
        assert!(m.blocks.get(&live).is_some_and(|b| b.settled));
        assert!(!m.settle_listed(&m.block_ids()), "settled once");
        // A relist settles every block again.
        let again = m.relisted(&list(s, &w, &b, w[0]));
        assert!(again.blocks.values().all(|b| b.settled));
    }

    #[test]
    fn a_session_without_blocks_cannot_be_picked() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let s2 = SessionId::from_uuid(Uuid::new_v4());
        m.apply(&Event::SessionCreated { session: s2 });
        assert!(!strip(&m).sessions[1].can_show);
        assert!(!m.switch(s2));
        assert!(!m.switch(SessionId::from_uuid(Uuid::new_v4())), "unknown");
        assert_eq!(m.session_id(), s);
    }

    #[test]
    fn other_sessions_change_only_the_switcher() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let s2 = SessionId::from_uuid(Uuid::new_v4());
        let (w2, b2) = (
            WindowId::from_uuid(Uuid::new_v4()),
            BlockId::from_uuid(Uuid::new_v4()),
        );
        second(&mut m, s2, w2, b2, true);
        let active = Event::ActiveWindowChanged {
            session: s2,
            window: None,
        };
        assert_eq!(m.apply(&active), Change::Strip, "not Gone");
        assert_eq!(
            m.apply(&Event::SessionRenamed {
                session: s2,
                name: "night".into()
            }),
            Change::Strip
        );
        assert_eq!(strip(&m).sessions[1].name, "night");
        assert_eq!(
            m.apply(&Event::SessionClosed { session: s2 }),
            Change::Strip
        );
        assert_eq!(strip(&m).sessions.len(), 1);
        assert_eq!(m.shown(), w[0]);
    }

    #[test]
    fn a_block_out_of_the_layout_is_detached_until_it_is_back() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let extra = BlockId::from_uuid(Uuid::new_v4());
        let split = Layout::Split {
            axis: rusty_mux_core::Axis::Columns,
            share: rusty_mux_core::Share::HALF,
            first: Box::new(Layout::Block(b[0])),
            second: Box::new(Layout::Block(extra)),
        };
        let changed = |layout| Event::LayoutChanged {
            window: w[0],
            layout,
            zoomed: None,
        };
        m.apply(&Event::BlockCreated {
            block: extra,
            window: w[0],
            size: rusty_mux_core::Size::new(80, 24).expect("a size"),
        });
        m.apply(&changed(Some(split.clone())));
        assert!(m.detached().is_empty(), "both laid out");

        m.apply(&changed(Some(Layout::Block(b[0]))));
        let out = m.detached();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].block, extra);
        assert!(out[0].since.is_some(), "timed from the change seen");
        assert!(
            m.session_blocks().contains(&extra),
            "its header stays known"
        );

        m.apply(&Event::BlockRenamed {
            block: extra,
            name: "build".into(),
        });
        assert_eq!(m.detached()[0].name, "build");

        m.apply(&changed(Some(split)));
        assert!(m.detached().is_empty(), "reattached");
    }

    #[test]
    fn a_window_with_every_block_detached_stays_shown() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let change = m.apply(&Event::LayoutChanged {
            window: w[0],
            layout: None,
            zoomed: None,
        });
        assert_eq!(change, Change::Layout, "not handed to a neighbour");
        assert_eq!(m.view().0, None);
        assert_eq!(m.detached().len(), 1);
        assert_eq!(m.detached()[0].block, b[0]);
    }

    #[test]
    fn a_block_listed_out_of_its_layout_is_detached_with_no_age() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut list = vec![Message::Entry {
            req: 1,
            entry: Entry::Session {
                session: s,
                name: "work".into(),
                active: Some(w[0]),
                generated: false,
            },
        }];
        list.push(window(w[0], s, "w0", b[0]));
        for (block, title) in [(b[0], ""), (b[1], "htop")] {
            list.push(Message::Entry {
                req: 1,
                entry: Entry::Block {
                    block,
                    window: w[0],
                    size: rusty_mux_core::Size::new(80, 24).expect("a size"),
                    holder: None,
                    title: title.into(),
                    name: String::new(),
                    owner: None,
                    input: rusty_mux_core::InputMode::Open,
                    exited: false,
                },
            });
        }
        let m = Model::from_list(&list, b[0], "box".into(), true).expect("a model");
        let out = m.detached();
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].block, out[0].name.as_str()), (b[1], "htop"));
        assert_eq!(out[0].since, None, "detached before this client saw");
    }

    fn client_entry(client: ClientId, principal: &str, name: &str, showable: bool) -> Entry {
        Entry::Client {
            client,
            name: name.into(),
            attached: None,
            principal: Some(Principal::unix(1000, Some(principal.into())).expect("valid")),
            transport: None,
            showable: Some(showable),
        }
    }

    #[test]
    fn peers_are_the_accounts_other_windows_numbered_with_this_one() {
        let [s, ..] = ids(SessionId::from_uuid);
        let mut m = model(s, &ids(WindowId::from_uuid), &ids(BlockId::from_uuid));
        let [me, other, tool] = ids(ClientId::from_uuid);
        m.set_me(me);
        m.take(&client_entry(me, "a", "", true));
        m.take(&client_entry(other, "a", "laptop", true));
        // A client that can't show is no window.
        m.take(&client_entry(tool, "a", "", false));
        let mut keys = Keys::default();
        let peers = m.peers(&mut keys);
        assert_eq!(peers.len(), 1);
        assert_eq!(keys.id(peers[0].key), Some(other));
        let n = m.windows_of_account();
        assert_eq!(n.len(), 2, "this window counts too");
        assert!(peers[0].label.starts_with("Window "));
        assert!(peers[0].label.ends_with(", laptop"));
        assert_eq!(m.window_name(other), peers[0].label);
        // Unknown to the list: the plain client name.
        assert_eq!(m.window_name(tool), "a");
    }

    #[test]
    fn another_accounts_clients_are_no_windows_and_with_no_me_there_are_none() {
        let [s, ..] = ids(SessionId::from_uuid);
        let mut m = model(s, &ids(WindowId::from_uuid), &ids(BlockId::from_uuid));
        let [me, guest, _] = ids(ClientId::from_uuid);
        m.take(&client_entry(me, "a", "", true));
        m.take(&client_entry(guest, "b", "", true));
        assert!(m.peers(&mut Keys::default()).is_empty(), "me unknown");
        m.set_me(me);
        assert!(m.peers(&mut Keys::default()).is_empty());
    }

    fn float(block: BlockId, x: u8) -> rusty_mux_core::Float {
        rusty_mux_core::Float {
            block,
            at: rusty_mux_core::FloatRect::new(x, 10, 40, 40).expect("a float"),
        }
    }

    /// The window `w` of `s`, its blocks `b`: `b[1]` is listed in it but
    /// out of the layout, as a float or a detached block is.
    fn with_out_of_layout(s: SessionId, w: &[WindowId; 3], b: &[BlockId; 3]) -> Model {
        let mut list = list(s, &w[..1], &b[..1], w[0]);
        list.push(Message::Entry {
            req: 1,
            entry: Entry::Block {
                block: b[1],
                window: w[0],
                size: rusty_mux_core::Size::new(80, 24).expect("a size"),
                holder: None,
                title: "htop".into(),
                name: String::new(),
                owner: None,
                input: rusty_mux_core::InputMode::Open,
                exited: false,
            },
        });
        Model::from_list(&list, b[0], "box".into(), true).expect("a model")
    }

    #[test]
    fn a_floating_block_is_shown_but_not_detached() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = with_out_of_layout(s, &w, &b);
        assert_eq!(m.detached().len(), 1, "out of the layout, not floating");
        assert_eq!(m.shown_blocks(), [b[0]]);
        let told = m.apply(&Event::FloatsChanged {
            window: w[0],
            floats: vec![float(b[1], 20)],
        });
        assert_eq!(told, Change::Floats);
        assert!(m.detached().is_empty(), "a float is not detached");
        assert_eq!(m.shown_blocks(), [b[0], b[1]]);
        assert_eq!(m.floats(), [float(b[1], 20)]);
    }

    #[test]
    fn floats_change_the_shown_window_only_when_they_differ() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let floats = |at: u8| Event::FloatsChanged {
            window: w[0],
            floats: vec![float(b[1], at)],
        };
        assert_eq!(m.apply(&floats(20)), Change::Floats);
        assert_eq!(m.apply(&floats(20)), Change::None, "told again");
        assert_eq!(m.apply(&floats(30)), Change::Floats, "moved");
        let other = Event::FloatsChanged {
            window: w[1],
            floats: vec![float(b[2], 5)],
        };
        assert_eq!(m.apply(&other), Change::Strip, "another window's floats");
        assert_eq!(m.floats(), [float(b[1], 30)], "the shown window's own");
        let none = Event::FloatsChanged {
            window: w[0],
            floats: Vec::new(),
        };
        assert_eq!(m.apply(&none), Change::Floats);
        assert!(m.floats().is_empty());
    }

    #[test]
    fn a_window_of_floats_alone_is_alive() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        let floats = |floats| Event::FloatsChanged {
            window: w[0],
            floats,
        };
        let untiled = Event::LayoutChanged {
            window: w[0],
            layout: None,
            zoomed: None,
        };
        // Its tile goes, its block floats: the window stays, as a layout.
        assert_eq!(m.apply(&floats(vec![float(b[0], 20)])), Change::Floats);
        assert_eq!(m.apply(&untiled), Change::Layout, "not handed over");
        assert_eq!(m.shown_blocks(), [b[0]]);
        // The server may say the float first, then that the tile went.
        let mut m = model(s, &w, &b);
        m.apply(&Event::BlockClosed { block: b[0] });
        assert_eq!(m.apply(&untiled), Change::Emptied(w[1]), "nothing shown");
        assert_eq!(
            m.apply(&floats(vec![float(b[0], 20)])),
            Change::Layout,
            "a float is the whole scene of a window with no tile"
        );
        // Its last float closes: it is emptied as a window with no block is.
        assert_eq!(m.apply(&floats(Vec::new())), Change::Emptied(w[1]));
    }

    #[test]
    fn a_window_of_floats_alone_is_a_neighbour_to_hand_over_to() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut m = model(s, &w, &b);
        m.apply(&Event::LayoutChanged {
            window: w[1],
            layout: None,
            zoomed: None,
        });
        m.apply(&Event::FloatsChanged {
            window: w[1],
            floats: vec![float(b[1], 20)],
        });
        m.apply(&Event::BlockClosed { block: b[0] });
        let told = m.apply(&Event::LayoutChanged {
            window: w[0],
            layout: None,
            zoomed: None,
        });
        assert_eq!(told, Change::Emptied(w[1]), "it shows its float");
    }

    #[test]
    fn a_floats_entry_and_a_later_window_entry_keep_the_floats() {
        let (s, w, b) = (
            SessionId::from_uuid(Uuid::new_v4()),
            ids(WindowId::from_uuid),
            ids(BlockId::from_uuid),
        );
        let mut list = list(s, &w[..1], &b[..1], w[0]);
        list.push(Message::Entry {
            req: 1,
            entry: Entry::Floats {
                window: w[0],
                floats: vec![float(b[1], 25)],
            },
        });
        let mut m = Model::from_list(&list, b[0], "box".into(), true).expect("a model");
        assert_eq!(m.floats(), [float(b[1], 25)]);
        // A List answered again says the window first.
        let again = window(w[0], s, "w0", b[0]);
        let Message::Entry { entry, .. } = &again else {
            unreachable!("window() makes an entry");
        };
        m.take(entry);
        assert_eq!(m.floats(), [float(b[1], 25)]);
        // A reconnect lists afresh: the floats come with it.
        let relisted = m.relisted(&list);
        assert_eq!(relisted.floats(), [float(b[1], 25)]);
    }
}
