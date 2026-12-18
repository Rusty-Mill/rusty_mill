// Browser regression for the page's keyboard behaviour (review of #2468):
//   - a font that cannot be fetched takes the page to the failure dialog, which
//     keeps the focus, leaves Tab and Enter to the browser, and Enter on Reload
//     reloads the page;
//   - with a renderer live, the board's keys still work.
// Needs `playwright` and a Chromium (CI installs them in the mux web tests
// folder for the mux browser checks; locally NODE_PATH can point at a global
// install). Usage: node failure_dialog.mjs <staged page folder>
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import assert from "node:assert/strict";

const dir = process.argv[2];
assert.ok(dir, "usage: node failure_dialog.mjs <staged page folder>");
const muxTests = new URL("../../rusty_mux/crates/web/tests/package.json", import.meta.url);
const { chromium } = createRequire(existsSync(muxTests) ? muxTests : import.meta.url)("playwright");

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };

// Serves the staged page, a board that answers every read with an error, and
// optionally without one file.
async function serve(missing) {
  const loads = { index: 0 };
  const server = createServer((q, r) => {
    if (q.url.startsWith("/api/")) return r.writeHead(500, { "content-type": "application/json" }).end('{"error":"no board here"}');
    const name = q.url.split(/[?#]/)[0].replace(/^\/$/, "/index.html").slice(1);
    if (name === "index.html") loads.index++;
    if (name === missing || !existsSync(join(dir, name))) return r.writeHead(404).end();
    const ext = name.slice(name.lastIndexOf("."));
    r.writeHead(200, { "content-type": types[ext] || "application/octet-stream" }).end(readFileSync(join(dir, name)));
  });
  await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
  return { loads, url: `http://127.0.0.1:${server.address().port}/`, close: () => server.close() };
}

// Records, per key, whether the page called preventDefault on it.
const watchKeys = (page) => page.evaluate(() => {
  window.__keys = [];
  window.addEventListener("keydown", (e) => window.__keys.push([e.key, e.defaultPrevented]));
});
const keys = (page) => page.evaluate(() => window.__keys);

const browser = await chromium.launch();
try {
  // A rejected font: the failure dialog, with the focus on Reload.
  {
    const site = await serve("InstrumentSans-Medium.ttf");
    const page = await browser.newPage();
    await page.goto(site.url);
    await page.waitForSelector("#fail.open");
    assert.match(await page.textContent("#failwhy"), /InstrumentSans-Medium\.ttf/, "the dialog names the file");
    assert.equal(await page.textContent("#rung"), "unavailable");
    await page.waitForTimeout(500); // startup must not take the focus afterwards
    assert.equal(await page.evaluate(() => document.activeElement.id), "reload", "Reload keeps the focus");
    await watchKeys(page);
    await page.keyboard.press("Tab");
    await page.keyboard.press("Shift+Tab");
    assert.ok((await keys(page)).length >= 2 && (await keys(page)).every(([, prevented]) => !prevented), "Tab is left to the browser");
    await page.focus("#reload");
    const before = site.loads.index;
    await Promise.all([page.waitForNavigation(), page.keyboard.press("Enter")]);
    assert.equal(site.loads.index, before + 1, "Enter on Reload reloads the page (so the page left Enter to the browser)");
    await page.waitForSelector("#fail.open");
    assert.equal(await page.evaluate(() => document.activeElement.id), "reload");
    await page.close();
    site.close();
  }

  // A renderer live: the board's own keys are handled.
  {
    const site = await serve(undefined);
    const page = await browser.newPage();
    await page.goto(site.url);
    await page.waitForFunction(() => ["CPU canvas", "WebGPU"].includes(document.getElementById("rung").textContent));
    assert.equal(await page.evaluate(() => document.activeElement.id), "board", "the canvas has the focus");
    await watchKeys(page);
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("Tab");
    assert.deepEqual(await keys(page), [["ArrowRight", true], ["Tab", true]], "the board's keys are taken");
    assert.equal(await page.evaluate(() => document.getElementById("fail").classList.contains("open")), false);
    await page.close();
    site.close();
  }
  console.log("failure dialog ok");
} finally {
  await browser.close();
}
