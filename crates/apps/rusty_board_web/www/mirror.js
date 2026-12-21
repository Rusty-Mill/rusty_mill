// The accessibility mirror (card #1835): the board as real DOM text, visually
// hidden, beside the canvas. A canvas has no text for a screen reader or
// find-in-page; the wasm host hands over what is on screen as JSON and this
// builds the elements. Card text comes from the board, so it is only ever set
// with textContent, never as markup. Read-only: nothing here has a handler.
//
// `doc` is the document (a test passes a stand-in); `root` is the container.
export function makeMirror(doc, root) {
  let last = null;

  const el = (tag, attrs = {}, text = "", kids = []) => {
    const e = doc.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
    if (text) e.textContent = text;
    for (const k of kids) e.appendChild(k);
    return e;
  };
  // A heading with its list, so the label is text a reader or find-in-page gets.
  const list = (label, items, item) =>
    el("section", {}, "", [el("h2", {}, label), el("ul", {}, "", items.map(item))]);
  const cardItem = (l) => el("li", l.picked ? { "aria-current": "true" } : {}, l.detail ? `${l.title} (${l.detail})` : l.title);

  function build(s) {
    const status = s.status === "failed" ? `The board could not be read: ${s.why}` : s.status === "loading" ? "Reading the board" : "";
    const parts = [el("h1", {}, `Mill Board: ${s.project}`), el("p", { role: "status" }, status)];
    if (s.toast) parts.push(el("p", { role: "status" }, s.toast));
    if (s.detail) {
      parts.push(el("article", { "aria-label": "Card detail" }, "", s.detail.map((t) => el("p", {}, t))));
    } else {
      parts.push(
        list("Columns", s.heads, (h) => el("li", h.picked ? { "aria-current": "true" } : {}, `${h.label}: ${h.count}`)),
        list(`Waiting on Nano (${s.needs_total})`, s.needs, cardItem),
        list("Milestones", s.stones, (m) =>
          el("li", { role: "progressbar", "aria-valuemin": 0, "aria-valuemax": m.total, "aria-valuenow": m.done, "aria-label": m.title },
            `${m.title}: ${m.done} of ${m.total} done` + (m.blocked ? `, ${m.blocked} blocked` : ""))),
        list("Cards", s.lines, cardItem),
      );
    }
    return parts;
  }

  return {
    /** Rebuild from the host's JSON; the same text again changes nothing. */
    update(json) {
      if (!json || json === last) return false;
      let s;
      try { s = JSON.parse(json); } catch { return false; }
      last = json;
      root.replaceChildren(...build(s));
      return true;
    },
  };
}
