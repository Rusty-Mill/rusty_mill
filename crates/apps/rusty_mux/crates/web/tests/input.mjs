// Browser regression for what the page sends (C15 follow-ups): cursor keys and
// paste follow the program's modes (DECCKM, bracketed paste). The server is a
// mock that plays recorded streams (`fixtures/`, kept current by
// `round_trip.rs::the_browser_fixtures_are_current`) over a mocked socket.
// Needs the `playwright` package and a Chromium. Usage: node input.mjs
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const { chromium } = createRequire(import.meta.url)("playwright");
const WELCOME = Buffer.from("0000002981148080300b1002020202020202020202020202020202491003030303030303030303030303030303", "hex");
const fixture = (n) => readFileSync(new URL("fixtures/" + n, import.meta.url));

const here = new URL("../", import.meta.url);
const wasm = new URL("../../../../../../target/wasm32-unknown-unknown/release/rusty_mux_web.wasm", import.meta.url);
const files = { "/index.html": ["index.html", "text/html"], "/mux.js": ["mux.js", "text/javascript"] };
const server = createServer((q, r) => {
  const f = files[q.url === "/" ? "/index.html" : q.url];
  if (q.url === "/rusty_mux_web.wasm") return r.writeHead(200, { "content-type": "application/wasm" }).end(readFileSync(wasm));
  if (!f) return r.writeHead(404).end();
  r.writeHead(200, { "content-type": f[1] }).end(readFileSync(new URL("www/" + f[0], here)));
}).listen(0);

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 900, height: 700 } });
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
const sent = []; // what the page sent after its token and Hello/Attach, in order
let total = 0; // every message on every socket, the token and Hello included
let socket;
await page.routeWebSocket(/.*/, (ws) => {
  socket = ws;
  let n = 0;
  ws.onMessage((m) => {
    n++;
    total++;
    const b = Buffer.from(m);
    if (n === 2) ws.send(WELCOME); // the Hello
    else if (n === 3) ws.send(fixture("screen.bin")); // the Attach
    else if (n === 4) ws.send(fixture("done2.bin")); // the first AcquireLease
    else if (n > 4) sent.push(b);
  });
});
await page.goto(`http://127.0.0.1:${server.address().port}/`);
const waitFor = async (cond, what) => {
  for (let i = 0; i < 100; i++) {
    if (await cond()) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error("timed out: " + what);
};
// The bytes of the `Input` the page sent last, as text, once there are `count`.
const typed = async (count) => {
  await waitFor(() => sent.length >= count, `${count} inputs`);
  return sent[count - 1].toString("latin1");
};

await page.fill("#url", "wss://127.0.0.1:1");
await page.fill("#token", "ab".repeat(32));
await page.fill("#block", "00000000-0000-0000-0000-000000000001");
await page.click("form button:first-of-type");
await page.waitForFunction(() => document.getElementById("status").textContent.includes("Attached"));
await page.click("#screen"); // capture the keyboard
const paste = (text) =>
  page.evaluate((t) => {
    const data = new DataTransfer();
    data.setData("text", t);
    document.getElementById("keys").dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, text);

// Modes off: normal cursor keys, plain paste. (The first typing asks for the lease.)
await page.keyboard.press("ArrowUp");
assert.match(await typed(1), /\x1b\[A/);
await paste("a\nb");
assert.match(await typed(2), /a\nb$/);
assert.doesNotMatch(await typed(2), /\x1b\[200~/);

// DECCKM and ?2004 on: SS3 cursor keys, bracketed paste.
socket.send(fixture("modes_on.bin"));
await waitFor(() => page.evaluate(() => [...document.querySelectorAll("canvas")].length), "canvas"); // the page is alive
await new Promise((r) => setTimeout(r, 200));
await page.keyboard.press("ArrowUp");
assert.match(await typed(3), /\x1bOA/);
await page.keyboard.press("Home");
assert.match(await typed(4), /\x1bOH/);
await paste("ls\n");
assert.match(await typed(5), /\x1b\[200~ls\n\x1b\[201~/);

// Resize: the lease holder asks when the window changes; the screen follows
// the server's event, not the request.
const width = () => page.evaluate(() => document.getElementById("screen").width);
const before = await width();
await page.setViewportSize({ width: 500, height: 400 });
await waitFor(() => sent.length === 6, "a Resize after the window changed");
assert.equal(await width(), before, "the screen waits for the server");
socket.send(fixture("resized.bin"));
await waitFor(async () => (await width()) * 2 === before * 3, "the screen to follow the event (20 to 30 columns)");

// Mouse: nothing is sent until the program asks; then presses, drags and the
// wheel go as SGR reports, and Shift keeps the mouse for the page.
const box = await page.locator("#screen").boundingBox();
const [cw, ch] = await page.evaluate(() => [document.getElementById("screen").width / 30, 20]); // 30 columns after the resize
const at = (col, row) => [box.x + col * cw + cw / 2, box.y + row * ch + ch / 2];
const count = sent.length;
await page.mouse.move(...at(3, 1));
await page.mouse.down();
await page.mouse.up();
await new Promise((r) => setTimeout(r, 200));
assert.equal(sent.length, count, "no reports while the program has not asked");

socket.send(fixture("mouse_on.bin"));
await new Promise((r) => setTimeout(r, 200));
await page.mouse.move(...at(3, 1));
await page.mouse.down();
assert.match(await typed(count + 1), /\x1b\[<0;4;2M/, "press at column 4, row 2");
await page.mouse.move(...at(5, 1));
assert.match(await typed(count + 2), /\x1b\[<32;6;2M/, "drag");
await page.mouse.up();
assert.match(await typed(count + 3), /\x1b\[<0;6;2m/, "release");
// Overlapping buttons: each release names the button actually let go.
await page.mouse.move(...at(1, 1));
await page.mouse.down({ button: "left" });
assert.match(await typed(count + 4), /\x1b\[<0;2;2M/);
await page.mouse.down({ button: "right" });
assert.match(await typed(count + 5), /\x1b\[<2;2;2M/);
await page.mouse.up({ button: "left" });
assert.match(await typed(count + 6), /\x1b\[<0;2;2m/, "left release, not the newest button's");
await page.mouse.up({ button: "right" });
assert.match(await typed(count + 7), /\x1b\[<2;2;2m/);
// A sideways wheel gesture is not a wheel step.
await page.evaluate(() => {
  const cv = document.getElementById("screen"), r = cv.getBoundingClientRect();
  cv.dispatchEvent(new WheelEvent("wheel", { deltaX: 30, deltaY: 0, clientX: r.left + 5, clientY: r.top + 5, bubbles: true, cancelable: true }));
});
await new Promise((r) => setTimeout(r, 200));
assert.equal(sent.length, count + 7, "nothing for a sideways wheel");
const base = count + 7; // reports so far: press, drag, release, then the overlap four
await page.mouse.move(...at(7, 2)); // no button at ?1002: nothing
await page.keyboard.down("Shift");
await page.mouse.down(); // Shift keeps the press for the page
await page.mouse.up();
await page.keyboard.up("Shift");
await page.mouse.wheel(0, -100);
assert.match(await typed(base + 1), /\x1b\[<64;8;3M/, "wheel up");
assert.equal(sent.length, base + 1, "nothing else was sent");
socket.send(fixture("mouse_off.bin"));
await new Promise((r) => setTimeout(r, 200));
await page.mouse.down();
await page.mouse.up();
await new Promise((r) => setTimeout(r, 200));
assert.equal(sent.length, base + 1, "nothing once the program stops asking");

// Scrollback: local to the page. With no mouse tracking the wheel and
// Shift+PageUp/Down/Home/End move through history; typing returns.
const note = () => page.evaluate(() => { const e = document.getElementById("scrolled"); return e.hidden ? "" : e.textContent; });
socket.send(fixture("lines.bin")); // 20 more lines: plenty of history for the 4-row screen
await new Promise((r) => setTimeout(r, 200));
assert.equal(await note(), "", "at the live screen");
await page.mouse.move(...at(2, 1));
await page.mouse.wheel(0, -60); // 3 lines of 20 px up
await waitFor(async () => (await note()).startsWith("Scrolled up 3 of "), "the wheel to scroll 3 lines");
// Wheel events made by hand: CI's browser coalesces real ones in ways that vary.
const wheel = (deltaY) =>
  page.evaluate((dy) => {
    const cv = document.getElementById("screen"), r = cv.getBoundingClientRect();
    cv.dispatchEvent(new WheelEvent("wheel", { deltaY: dy, deltaMode: 0, clientX: r.left + 5, clientY: r.top + 5, bubbles: true, cancelable: true }));
  }, deltaY);
const count2 = sent.length;
await page.keyboard.press("Shift+PageUp");
await new Promise((r) => setTimeout(r, 300));
await waitFor(async () => (await note()).startsWith("Scrolled up 6 of "), "Shift+PageUp to scroll a page minus one (3)");
await wheel(20); // wheel down: nearer the live screen
await waitFor(async () => Number((await note()).match(/up (\d+) of/)?.[1] ?? 99) < 6, "wheel down");
await page.keyboard.press("Shift+Home");
await waitFor(async () => /Scrolled up (\d+) of \1 lines/.test(await note()), "the oldest line");
await page.keyboard.press("Shift+End");
await waitFor(async () => (await note()) === "", "Shift+End to the live screen");
assert.equal(sent.length, count2, "scrolling sends nothing to the program");
await wheel(-40);
await waitFor(async () => (await note()).startsWith("Scrolled up "), "scrolled again");
await page.keyboard.press("a");
await waitFor(async () => (await note()) === "", "typing returns to the live screen");

// Mouse lifecycle: a press the page never sees released must not linger.
// (a) The window loses focus while a button is down, and the release happens
// outside the page: the program is told, and later movement without a button
// is not a drag.
const nap = (ms) => new Promise((r) => setTimeout(r, ms));
socket.send(fixture("mouse_on.bin"));
await nap(200);
const n0 = sent.length;
await page.mouse.move(...at(3, 1));
await page.mouse.down();
assert.match(await typed(n0 + 1), /\x1b\[<0;4;2M/, "press");
await page.evaluate(() => window.dispatchEvent(new Event("blur")));
assert.match(await typed(n0 + 2), /\x1b\[<0;4;2m/, "blur releases what is held");
await page.mouse.up(); // the real release arrives after the blur: nothing left to release
await page.mouse.move(...at(6, 2));
await page.mouse.move(...at(7, 3));
await nap(300);
assert.equal(sent.length, n0 + 2, "later movement without a button is not sent as a drag");

// (b) The view is replaced (the socket drops and the page reconnects) between
// press and release: the new view never hears of the old press.
await page.mouse.move(...at(3, 1));
await page.mouse.down();
assert.match(await typed(n0 + 3), /\x1b\[<0;4;2M/, "press on the old view");
const old = socket;
old.close();
await waitFor(() => socket !== old && socket, "the page to reconnect");
await page.waitForFunction(() => document.getElementById("status").textContent.includes("Attached"));
socket.send(fixture("mouse_on.bin"));
await nap(200);
const t0 = total;
await page.mouse.up();
await page.mouse.move(...at(5, 1));
await nap(300);
assert.equal(total, t0, "the replacement view reports nothing for the old press");
// Ordinary press, drag and release still work on the new view (its screen is 20 columns wide).
const box2 = await page.locator("#screen").boundingBox();
const cw2 = (await width()) / 20;
const at2 = (col, row) => [box2.x + col * cw2 + cw2 / 2, box2.y + row * 20 + 10];
const n1 = sent.length;
await page.mouse.move(...at2(3, 1));
await page.mouse.down();
assert.match(await typed(n1 + 1), /\x1b\[<0;4;2M/, "press on the new view");
await page.mouse.move(...at2(5, 1));
assert.match(await typed(n1 + 2), /\x1b\[<32;6;2M/, "drag");
await page.mouse.up();
assert.match(await typed(n1 + 3), /\x1b\[<0;6;2m/, "release");

assert.deepEqual(errors, []);
await browser.close();
server.close();
console.log("input ok");
