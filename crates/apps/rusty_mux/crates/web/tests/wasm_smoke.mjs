// Runs the wasm build on a recorded stream: a checkpoint, Ready, then live
// output, pushed in odd pieces. It fails if the module traps (wasm32 has no
// clock, so any `Instant::now()` in the engine would) or the screen is wrong.
// Usage: node wasm_smoke.mjs path/to/rusty_mux_web.wasm
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const wasm = readFileSync(process.argv[2]);
const fixture = readFileSync(new URL("fixture.bin", import.meta.url));
const { instance } = await WebAssembly.instantiate(wasm, {});
const x = instance.exports;

const view = x.mux_new();
x.mux_now(1234.5);
for (let at = 0; at < fixture.length; at += 61) {
  const piece = fixture.subarray(at, at + 61);
  const p = x.mux_alloc(piece.length);
  new Uint8Array(x.memory.buffer, p, piece.length).set(piece);
  assert.equal(x.mux_push(view, p, piece.length), 0);
  x.mux_free(p, piece.length);
}
assert.equal(x.mux_ready(view), 1);
const size = x.mux_size(view);
assert.equal(size >>> 16, 20);
assert.equal(size & 0xffff, 5);
const cells = new Uint32Array(x.memory.buffer, x.mux_cells(view), 20 * 5 * 4);
const row = (y) => String.fromCodePoint(...Array.from({ length: 20 }, (_, i) => cells[(y * 20 + i) * 4] || 32)).trimEnd();
assert.equal(row(0), "hello red");
assert.equal(row(1), "second 你");
assert.equal(row(2), "live line");
x.mux_drop(view);
console.log("wasm smoke ok");
