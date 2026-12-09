// Browser regression for keyboard focus (review of C15 W3): the page must be
// usable without a mouse, before a connection and while keys are captured.
// Needs the `playwright` package and a Chromium (run locally; CI has neither,
// see D684). Usage: node keys_focus.mjs   (serves ../www and the wasm build
// at ../../../../../../target/wasm32-unknown-unknown/release/ by itself).
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

// `require`, so NODE_PATH finds a globally installed playwright.
const { chromium } = createRequire(import.meta.url)("playwright");

const here = new URL("../", import.meta.url);
const wasm = new URL("../../../../../../target/wasm32-unknown-unknown/release/rusty_mux_web.wasm", import.meta.url);
const files = { "/index.html": ["index.html", "text/html"], "/mux.js": ["mux.js", "text/javascript"] };
const server = createServer((q, r) => {
  const f = files[q.url === "/" ? "/index.html" : q.url];
  if (q.url === "/rusty_mux_web.wasm") return r.writeHead(200, { "content-type": "application/wasm" }).end(readFileSync(wasm));
  if (!f) return r.writeHead(404).end();
  r.writeHead(200, { "content-type": f[1] }).end(readFileSync(new URL("www/" + f[0], here)));
}).listen(0);
const base = `http://127.0.0.1:${server.address().port}/`;

const browser = await chromium.launch();
const page = await browser.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
// An accepting socket that says nothing: enough for "a connection exists".
const sockets = [];
await page.routeWebSocket(/.*/, (ws) => sockets.push(ws));
await page.goto(base);

const active = () => page.evaluate(() => document.activeElement.id || document.activeElement.tagName.toLowerCase());
const tabTo = async (id, key = "Tab") => {
  for (let i = 0; i < 12 && (await active()) !== id; i++) await page.keyboard.press(key);
  return active();
};

// Before a connection: Tab reaches the screen (visible ring), never the hidden textarea, and Shift+Tab leaves it.
assert.equal(await tabTo("screen"), "screen");
assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById("screen")).outlineColor !== "rgba(0, 0, 0, 0)"), true, "focus ring on the screen");
await page.keyboard.press("Enter"); // no connection: nothing to capture
assert.equal(await active(), "screen");
await page.keyboard.press("Tab");
assert.notEqual(await active(), "keys", "the hidden textarea is not in the tab order");
assert.equal(await tabTo("block", "Shift+Tab"), "block", "Shift+Tab walks back to the form");

// Connect (mocked socket), then capture with the keyboard.
await page.fill("#url", "wss://127.0.0.1:1");
await page.fill("#token", "0".repeat(64));
await page.fill("#block", "00000000-0000-0000-0000-000000000001");
await page.keyboard.press("Enter"); // submits the form
await page.waitForFunction(() => document.getElementById("status").textContent.includes("Connected"));
assert.equal(await tabTo("screen"), "screen");
await page.keyboard.press("Enter");
assert.equal(await active(), "keys", "Enter on the screen captures the keys");
assert.equal(await page.evaluate(() => document.getElementById("screen").classList.contains("capturing")), true);
await page.keyboard.press("Tab");
assert.equal(await active(), "keys", "Tab stays a terminal key while captured");
await page.keyboard.press("Shift+Tab");
assert.equal(await active(), "keys", "so does Shift+Tab");
await page.keyboard.press("Control+]");
assert.equal(await active(), "screen", "Ctrl+] gives the keys back");
assert.equal(await page.evaluate(() => document.getElementById("screen").classList.contains("capturing")), false);
await page.keyboard.press("Shift+Tab");
assert.notEqual(await active(), "keys", "and the page is walkable again");

// A click captures too; then the server closing the connection moves focus
// back to the screen and later keys reach nothing (no stale callback, no error).
await page.click("#screen");
assert.equal(await active(), "keys", "a click captures too");
sockets.at(-1).close();
await page.waitForFunction(() => document.getElementById("status").textContent === "Disconnected.");
assert.equal(await active(), "screen", "a closed connection never leaves focus on a dead capture");
assert.equal(await page.evaluate(() => document.getElementById("screen").classList.contains("capturing")), false);
await page.keyboard.press("Enter"); // no connection again: nothing to capture
assert.equal(await active(), "screen");
await page.keyboard.type("x");

// Reconnecting works after that, and captures again.
await page.fill("#url", "wss://127.0.0.1:2");
await page.keyboard.press("Shift+Tab");
await page.click("form button:first-of-type");
await page.waitForFunction(() => document.getElementById("status").textContent.includes("Connected"));
await page.click("#screen");
assert.equal(await active(), "keys", "a new connection captures");
assert.deepEqual(errors, []);
await browser.close();
server.close();
console.log("keys focus ok");
