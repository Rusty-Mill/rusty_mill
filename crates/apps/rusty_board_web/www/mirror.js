// The accessibility mirror (card #1835): the board as real DOM text, visually
// hidden, beside the canvas. A canvas has no text for a screen reader or
// find-in-page; the wasm host hands over what is on screen as JSON and this
// keeps a DOM in step with it. Card text comes from the board, so it is only
// ever set with textContent, never as markup. Read-only: nothing here has a
// handler.
//
// The DOM is built once and then updated in place: the status line, each
// section and each row keep their elements while the board polls, and only a
// row whose text changed is touched, so a reader positioned on one is not
// pulled off it by an unrelated update. Rows are matched by key: a card by its
// board id, a column or milestone by its label.
//
// `doc` is the document (a test passes a stand-in); `root` is the container.
export function makeMirror(doc, root) {
  let last = null;

  const el = (tag, attrs = {}) => {
    const e = doc.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
    return e;
  };
  // Touch a node only when its value changed.
  const text = (node, t) => { if (node.textContent !== t) node.textContent = t; };
  const attr = (node, k, v) => {
    if (v === null || v === undefined || v === false) { if (node.getAttribute(k) != null) node.removeAttribute(k); }
    else if (node.getAttribute(k) !== String(v)) node.setAttribute(k, String(v));
  };

  // Keep `parent`'s children equal to `items`, reusing the element of each
  // key already there; `fill(node, item)` updates one in place.
  function reconcile(parent, tag, items, keyOf, fill, rows) {
    const seen = new Map();
    const want = items.map((item) => {
      const base = keyOf(item);
      const n = (seen.get(base) ?? 0) + 1;
      seen.set(base, n);
      const key = `${base}\u0000${n}`;
      let node = rows.get(key);
      if (!node) { node = el(tag); rows.set(key, node); }
      fill(node, item);
      return [key, node];
    });
    const keep = new Set(want.map(([k]) => k));
    for (const [k, node] of rows) if (!keep.has(k)) { node.remove(); rows.delete(k); }
    want.forEach(([, node], i) => {
      if (parent.children[i] !== node) parent.insertBefore(node, parent.children[i] ?? null);
    });
  }

  const h1 = el("h1");
  const status = el("p", { role: "status" });
  const toast = el("p", { role: "status" });
  const article = el("article", { "aria-label": "Card detail" });
  const parasRows = new Map();
  const section = (heading) => {
    const sec = el("section");
    const h2 = el("h2");
    const ul = el("ul");
    sec.appendChild(h2);
    sec.appendChild(ul);
    return { sec, h2, ul, rows: new Map() };
  };
  const cols = section(), needs = section(), stones = section(), cards = section();
  const lists = [cols, needs, stones, cards];
  root.replaceChildren(h1, status, toast, article, ...lists.map((l) => l.sec));

  const current = (node, picked) => attr(node, "aria-current", picked ? "true" : null);
  const cardRow = (node, l) => {
    text(node, l.detail ? `${l.title} (${l.detail})` : l.title);
    current(node, l.picked);
  };

  function render(s) {
    text(h1, `Mill Board: ${s.project}`);
    text(status, s.status === "failed" ? `The board could not be read: ${s.why}` : s.status === "loading" ? "Reading the board" : s.status === "wrote" ? s.why : "");
    text(toast, s.toast ?? "");
    const open = Array.isArray(s.detail);
    attr(article, "hidden", open ? null : "");
    for (const l of lists) attr(l.sec, "hidden", open ? "" : null);

    reconcile(article, "p", open ? s.detail : [], (t) => t, (n, t) => text(n, t), parasRows);
    text(cols.h2, "Columns");
    reconcile(cols.ul, "li", s.heads, (h) => h.label, (n, h) => {
      text(n, `${h.label}: ${h.count}`);
      current(n, h.picked);
    }, cols.rows);
    text(needs.h2, `Waiting on Nano (${s.needs_total})`);
    // A card is its board id, so a rename or a new number keeps its row; a reply
    // with no ids falls back to the title.
    const cardKey = (l) => l.id || l.title;
    reconcile(needs.ul, "li", s.needs, cardKey, cardRow, needs.rows);
    text(stones.h2, "Milestones");
    reconcile(stones.ul, "li", s.stones, (m) => m.title, (n, m) => {
      attr(n, "role", "progressbar");
      attr(n, "aria-valuemin", 0);
      attr(n, "aria-valuemax", m.total);
      attr(n, "aria-valuenow", m.done);
      attr(n, "aria-label", m.title);
      text(n, `${m.title}: ${m.done} of ${m.total} done` + (m.blocked ? `, ${m.blocked} blocked` : ""));
    }, stones.rows);
    text(cards.h2, "Cards");
    reconcile(cards.ul, "li", s.lines, cardKey, cardRow, cards.rows);
  }

  return {
    /** Update from the host's JSON; the same text again changes nothing. */
    update(json) {
      if (!json || json === last) return false;
      let s;
      try { s = JSON.parse(json); } catch { return false; }
      last = json;
      render(s);
      return true;
    },
  };
}
