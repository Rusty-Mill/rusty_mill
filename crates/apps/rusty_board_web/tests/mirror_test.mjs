// The accessibility mirror (www/mirror.js) against a stand-in DOM: no browser.
// Run: node tests/mirror_test.mjs
import assert from "node:assert/strict";
import { makeMirror } from "../www/mirror.js";

class Node {
  constructor(tag) { this.tag = tag; this.attrs = {}; this.kids = []; this.textContent = ""; }
  setAttribute(k, v) { this.attrs[k] = v; }
  appendChild(k) { this.kids.push(k); }
  replaceChildren(...k) { this.kids = k; }
  // The text a reader would get, in order.
  text() { return [this.textContent, ...this.kids.map((k) => k.text())].filter(Boolean).join("\n"); }
  all(tag) { return [...(this.tag === tag ? [this] : []), ...this.kids.flatMap((k) => k.all(tag))]; }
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
assert.ok(!open.includes("Second"), "the lists are gone while a card is open");
console.log("mirror ok");
