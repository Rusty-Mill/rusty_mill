// The accessibility mirror (www/mirror.js) against a stand-in DOM: no browser.
// Run: node tests/mirror_test.mjs
import assert from "node:assert/strict";
import { makeMirror } from "../www/mirror.js";

class Node {
  constructor(tag) { this.tag = tag; this.attrs = {}; this.children = []; this.parent = null; this.textContent = ""; }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  removeAttribute(k) { delete this.attrs[k]; }
  appendChild(k) { k.remove(); k.parent = this; this.children.push(k); }
  insertBefore(k, ref) {
    k.remove();
    k.parent = this;
    const i = ref ? this.children.indexOf(ref) : this.children.length;
    this.children.splice(i, 0, k);
  }
  remove() { if (this.parent) this.parent.children.splice(this.parent.children.indexOf(this), 1); this.parent = null; }
  replaceChildren(...k) { for (const c of [...this.children]) c.remove(); k.forEach((c) => this.appendChild(c)); }
  // Whether this is still part of `top`'s tree.
  connected(top) { return this === top || (this.parent ? this.parent.connected(top) : false); }
  // The text a reader would get, in order, skipping what is `hidden`.
  text() {
    if ("hidden" in this.attrs) return "";
    return [this.textContent, ...this.children.map((k) => k.text())].filter(Boolean).join("\n");
  }
  all(tag) { return [...(this.tag === tag ? [this] : []), ...this.children.flatMap((k) => k.all(tag))]; }
}
const doc = { createElement: (t) => new Node(t) };

const shown = {
  project: "wheelhouse", status: "ready", why: "",
  heads: [{ label: "Ready", count: 2, picked: true }, { label: "Done", count: 0, picked: false }],
  lines: [{ title: "<img src=x onerror=alert(1)>", detail: "#1", picked: true }, { title: "Second", detail: "", picked: false }],
  needs: [{ title: "Pick one", detail: "", picked: false }], needs_total: 3,
  stones: [{ title: "G6", done: 2, total: 5, blocked: 1 }],
  detail: null, toast: null,
};

const root = new Node("div");
const m = makeMirror(doc, root);
assert.equal(m.update(JSON.stringify(shown)), true);
const text = root.text();
for (const want of ["Mill Board: wheelhouse", "Ready: 2", "Waiting on Nano (3)", "Pick one", "G6: 2 of 5 done, 1 blocked", "Second"])
  assert.ok(text.includes(want), `${want} in ${text}`);
assert.ok(text.includes("<img src=x onerror=alert(1)> (#1)"), "card text stays text");
assert.equal(root.all("img").length, 0, "no element was made from card text");
const bar = root.all("li").find((l) => l.attrs.role === "progressbar");
assert.deepEqual([bar.attrs["aria-valuenow"], bar.attrs["aria-valuemax"]], ["2", "5"]);
assert.equal(root.all("li").filter((l) => l.attrs["aria-current"] === "true").length, 2, "the picked column and card");

assert.equal(m.update(JSON.stringify(shown)), false, "the same text changes nothing");
assert.equal(m.update("not json"), false, "bad text keeps what is there");
assert.ok(root.text().includes("Second"));

// An open card replaces the lists; a failed read says why.
m.update(JSON.stringify({ ...shown, detail: ["First card", "Ready"], status: "failed", why: "no token" }));
const open = root.text();
assert.ok(open.includes("First card") && open.includes("no token"), open);
assert.ok(!open.includes("Second"), "the lists are hidden while a card is open");
console.log("mirror ok");

// Continuity (review of #2533): an unrelated update leaves the nodes a reader
// may be on where they are. Keep a reference to an unchanged card row, then
// change only the toast, another row, and the status.
{
  const root = new Node("div");
  const m = makeMirror(doc, root);
  m.update(JSON.stringify(shown));
  const cards = root.all("section")[3];
  const [first, second] = cards.children[1].children;
  const [statusLine, toastLine] = root.all("p");
  const list = root.all("ul").map((u) => u);
  const next = {
    ...shown, toast: "Moved", status: "loading",
    lines: [shown.lines[0], { title: "Second", detail: "#2 changed", picked: false }],
  };
  assert.equal(m.update(JSON.stringify(next)), true);
  assert.ok(first.connected(root) && cards.children[1].children[0] === first, "the unchanged row is the same element");
  assert.ok(second.connected(root) && cards.children[1].children[1] === second, "a changed row keeps its element");
  assert.equal(second.textContent, "Second (#2 changed)");
  assert.ok(statusLine.connected(root) && toastLine.connected(root), "status and toast stay put");
  assert.equal(toastLine.textContent, "Moved");
  assert.deepEqual(root.all("ul"), list, "no list was rebuilt");
  // A new card at the front moves the old rows; it does not replace them.
  m.update(JSON.stringify({ ...next, lines: [{ title: "New", detail: "", picked: false }, ...next.lines] }));
  assert.ok(first.connected(root) && second.connected(root));
  assert.deepEqual(cards.children[1].children.map((n) => n.textContent.split(" ")[0]), ["New", "<img", "Second"]);
  // A card that left the board is removed.
  m.update(JSON.stringify({ ...next, lines: [next.lines[0]] }));
  assert.ok(!second.connected(root));
  console.log("mirror continuity ok");
}
