// The packaging check rejects a font that ships without being fetched or a
// notice, and accepts it once its notice is there. Run: node tests/package_check_test.mjs
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const www = join(here, "..", "www");
const dir = mkdtempSync(join(tmpdir(), "board-web-"));
cpSync(www, dir, { recursive: true });
for (const f of ["rusty_board_web.wasm", "rusty_board_web_gpu_bg.wasm", "InstrumentSans-Regular.ttf",
  "InstrumentSans-Medium.ttf", "OFL.txt"]) writeFileSync(join(dir, f), "x");
writeFileSync(join(dir, "rusty_board_web_gpu.js"), "new URL('rusty_board_web_gpu_bg.wasm')");
const run = () => spawnSync("node", [join(here, "package_check.mjs"), dir], { encoding: "utf8" });

assert.equal(run().status, 0, run().stderr);
writeFileSync(join(dir, "JetBrainsMono-Regular.ttf"), "x");
const bad = run();
assert.notEqual(bad.status, 0, "an unlicensed extra font must fail");
assert.match(bad.stderr, /JetBrainsMono-Regular\.ttf ships without/);
writeFileSync(join(dir, "OFL-JetBrainsMono.txt"), "x");
assert.equal(run().status, 0, run().stderr);
console.log("package_check_test ok");
