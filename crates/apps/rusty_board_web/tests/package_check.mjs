// Checks the folder the CI uploads as the page: everything the page loads is
// in it, beside the page, at the name the page asks for. Run:
//   node tests/package_check.mjs <folder>
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.argv[2];
assert.ok(dir, "usage: node package_check.mjs <folder>");
const has = (name) => existsSync(join(dir, name));

// The page's own files, and what it loads at run time.
const expected = [
  "index.html", "board.js", "driver.js", "auth.js", "mirror.js",
  "rusty_board_web.wasm",
  "rusty_board_web_gpu.js", "rusty_board_web_gpu_bg.wasm",
  "InstrumentSans-Regular.ttf", "InstrumentSans-Medium.ttf", "OFL.txt",
];
for (const name of expected) assert.ok(has(name), `${name} is beside the page`);

// Every file name the scripts mention resolves in the folder: a rename in
// board.js or a wasm-bindgen output change fails here, not in a browser.
const mentioned = new Set();
for (const script of ["board.js", "driver.js", "auth.js", "mirror.js"]) {
  const src = readFileSync(join(dir, script), "utf8");
  for (const m of src.matchAll(/["'`](?:\.\/)?([A-Za-z0-9_-]+\.(?:wasm|ttf|js))["'`]/g)) mentioned.add(m[1]);
}
for (const name of mentioned) assert.ok(has(name), `the page asks for ${name}, which is missing`);
// wasm-bindgen's glue loads its wasm by the module's own name.
assert.match(readFileSync(join(dir, "rusty_board_web_gpu.js"), "utf8"), /rusty_board_web_gpu_bg\.wasm/);

// Nothing ships that the page does not fetch, unless it carries its own
// notice: a font beside the page is either asked for by a script or has an
// `OFL-<Family>.txt` (family = the name before the first `-`). A wildcard copy
// cannot ship a font without its licence (card #2001).
for (const f of readdirSync(dir).filter((n) => n.endsWith(".ttf"))) {
  const notice = `OFL-${f.split("-")[0]}.txt`;
  assert.ok(mentioned.has(f) || has(notice), `${f} ships without being fetched or a notice (${notice})`);
}

console.log("package ok: " + [...mentioned].sort().join(", "));
