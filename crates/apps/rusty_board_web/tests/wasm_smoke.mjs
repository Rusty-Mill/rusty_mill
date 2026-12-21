// Runs the wasm build against a canned board: a start asks for the board's
// projects, columns and cards in turn, the replies paint the columns, and a
// reply for a read no longer out is dropped. It fails if the module traps
// (wasm32 has no clock, so any `Instant::now()` in the engine would) or the
// picture is wrong. Build with `cargo build -p rusty_board_web --target
// wasm32-unknown-unknown --profile web`.
// Usage: node wasm_smoke.mjs path/to/rusty_board_web.wasm
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const wasm = readFileSync(process.argv[2]);
const { instance } = await WebAssembly.instantiate(wasm, {});
const x = instance.exports;

const bodies = {
  board_projects: '{"projects":{"wheelhouse":{}}}',
  board_columns: '{"columns":[{"id":"ready","label":"Ready","kind":"queue"},{"id":"done","label":"Done","kind":"done"}]}',
  board_list: '{"cards":[{"number":1,"title":"First card","project":"wheelhouse","column":"ready","tags":[]}]}',
  board_milestones: '{"milestones":[]}',
  board_events: '{"events":[],"cursor":"0"}',
  board_whoami: '{"authenticated":true,"capabilities":[]}',
};

const text = (ptr, len) => new TextDecoder().decode(new Uint8Array(x.memory.buffer, ptr, len));
function reply(host, seq, ok, body) {
  const bytes = new TextEncoder().encode(body);
  const p = x.brd_alloc(bytes.length);
  new Uint8Array(x.memory.buffer, p, bytes.length).set(bytes);
  assert.equal(x.brd_reply(host, seq, ok, p, bytes.length), 0);
  x.brd_free(p, bytes.length);
}
function ask(host) {
  const seq = x.brd_ask(host);
  if (!seq) return null;
  const len = x.brd_alloc(8);
  const op = text(x.brd_ask_op(len), new Uint32Array(x.memory.buffer, len, 1)[0]);
  const args = text(x.brd_ask_args(len), new Uint32Array(x.memory.buffer, len, 1)[0]);
  x.brd_free(len, 8);
  return { seq, op, args };
}

// The page fetches the font files; the module is given their bytes.
const faces = ["InstrumentSans-Regular.ttf", "InstrumentSans-Medium.ttf"].map((n) =>
  readFileSync(new URL(`../../../libs/ui/rusty_render/assets/fonts/${n}`, import.meta.url)));
function put(bytes) {
  const p = x.brd_alloc(bytes.length);
  new Uint8Array(x.memory.buffer, p, bytes.length).set(bytes);
  return p;
}
const [rp, mp] = faces.map(put);
const host = x.brd_new(rp, faces[0].length, mp, faces[1].length);
assert.ok(host, "the fonts loaded");
assert.equal(x.brd_new(0, 0, 0, 0), 0, "no fonts, no host");
x.brd_resize(host, 480, 320, 1000);
x.brd_frame(host);
const blank = new Uint8Array(x.memory.buffer, x.brd_frame_ptr(host), 480 * 320 * 4).slice();

x.brd_start(host);
const ops = [];
for (let a = ask(host); a; a = ask(host)) {
  ops.push(a.op);
  assert.ok(a.op in bodies, `a read the board knows: ${a.op}`);
  if (a.op === "board_list") assert.equal(JSON.parse(a.args).project, "wheelhouse");
  reply(host, a.seq, 1, bodies[a.op]);
}
assert.deepEqual(ops.slice(0, 2), ["board_projects", "board_columns"]);
assert.ok(ops.includes("board_list"));

const mirror = (host) => {
  const len = x.brd_alloc(8);
  const json = text(x.brd_mirror(host, len), new Uint32Array(x.memory.buffer, len, 1)[0]);
  x.brd_free(len, 8);
  return JSON.parse(json);
};
{
  const m = mirror(host);
  assert.equal(m.project, "wheelhouse");
  assert.ok(m.lines[0].title.includes("First card"), "the mirror carries the cards the canvas draws");
  assert.deepEqual(m.heads.map((h) => h.label), ["Ready", "Done"]);
}
assert.equal(x.brd_frame(host), 1, "new cards repaint");
assert.equal(x.brd_frame_size(host), (480 << 16) | 320);
const rgba = new Uint8Array(x.memory.buffer, x.brd_frame_ptr(host), 480 * 320 * 4);
assert.notDeepEqual(Array.from(rgba), Array.from(blank), "the cards changed the picture");
assert.equal(rgba[3], 0, "the corner lets through");
assert.equal(rgba[(160 * 480 + 240) * 4 + 3], 255, "the middle is solid");
assert.equal(x.brd_frame(host), 0, "nothing changed since");

assert.equal(x.brd_key(host, 99), -1, "an unknown key");
x.brd_start(host);
const again = ask(host);
reply(host, again.seq + 5, 1, bodies.board_projects);
assert.equal(ask(host), null, "a stranger's answer starts nothing");
x.brd_drop(host);
console.log("wasm smoke ok");
