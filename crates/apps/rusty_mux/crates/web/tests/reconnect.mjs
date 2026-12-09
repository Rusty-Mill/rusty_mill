// Browser regression for reconnect (C15 W4, D44): when the connection drops
// after a Welcome with a token, the page reconnects by itself, presenting
// that client and token in the Hello, and stops when the user connects
// elsewhere. The server is a mock that sends one recorded Welcome (client
// 02.., token 03..; `WELCOME` below, made by `rusty_mux_proto::encode`).
// Needs the `playwright` package and a Chromium (run locally, see D684).
// Usage: node reconnect.mjs
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const { chromium } = createRequire(import.meta.url)("playwright");
const WELCOME = Buffer.from("0000002981148080300b1002020202020202020202020202020202491003030303030303030303030303030303", "hex");
const CLIENT = Buffer.alloc(16, 2), tokenOf = (n) => Buffer.alloc(16, 3 + n); // socket n is given token 3+n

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
const page = await browser.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
const welcome = (n) => Buffer.concat([WELCOME.subarray(0, WELCOME.length - 16), tokenOf(n)]);
const sockets = []; // each: { ws, sent: [Buffer] }
await page.routeWebSocket(/.*/, (ws) => {
  const s = { ws, sent: [] };
  sockets.push(s);
  ws.onMessage((m) => {
    s.sent.push(Buffer.from(m));
    // Token, then Hello: answer it, with a token of its own as a real server rotates it.
    if (s.sent.length === 2) ws.send(welcome(sockets.indexOf(s)));
  });
});
await page.goto(`http://127.0.0.1:${server.address().port}/`);
const status = () => page.evaluate(() => document.getElementById("status").textContent);
const waitFor = async (cond, what = "condition") => {
  for (let i = 0; i < 100; i++) {
    if (cond()) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error("timed out: " + what);
};
const until = (text) => page.waitForFunction((t) => document.getElementById("status").textContent.includes(t), text);

await page.fill("#url", "wss://127.0.0.1:1");
await page.fill("#token", "ab".repeat(32));
await page.fill("#block", "00000000-0000-0000-0000-000000000001");
await page.click("form button:first-of-type");
await waitFor(() => sockets.length === 1 && sockets[0].sent.length >= 2);
assert.equal(sockets[0].sent[0].length, 32, "the token goes first (C56)");
assert.equal(sockets[0].sent[1].includes(CLIENT), false, "a first Hello resumes nothing");
await waitFor(() => sockets[0].sent.length === 3, "Attach after Welcome");

// The connection drops: the page reconnects by itself, as the same client.
sockets[0].ws.close();
await waitFor(() => sockets.length === 2 && sockets[1].sent.length >= 2);
assert.equal(sockets[1].sent[0].toString("hex"), "ab".repeat(32), "the token goes first again");
const hello = sockets[1].sent[1];
assert.equal(hello.includes(CLIENT) && hello.includes(tokenOf(0)), true, "the Hello names the client and its token: " + hello.toString("hex"));
assert.match(await status(), /Reconnected|attaching/);
await waitFor(() => sockets[1].sent.length === 3, "Attach after the second Welcome");

// Dropped again: it resumes with the token the second Welcome gave, not the first.
sockets[1].ws.close();
await waitFor(() => sockets.length === 3 && sockets[2].sent.length >= 2);
const third = sockets[2].sent[1];
assert.equal(third.includes(CLIENT) && third.includes(tokenOf(1)), true, "the third Hello carries the rotated token: " + third.toString("hex"));
assert.equal(third.includes(tokenOf(0)), false, "and not the first one");
await waitFor(() => sockets[2].sent.length === 3, "Attach after the third Welcome");

// Connecting somewhere else while a retry is pending cancels it: the new
// destination gets a fresh Hello and the old one is never dialled again.
sockets[2].ws.close();
await until("Reconnecting"); // the timer is pending now
await page.fill("#url", "wss://127.0.0.1:2");
await page.click("form button:first-of-type");
await waitFor(() => sockets.length === 4 && sockets[3].sent.length >= 2);
assert.equal(sockets[3].ws.url(), "wss://127.0.0.1:2/");
assert.equal(sockets[3].sent[1].includes(CLIENT), false, "a fresh Hello, without the old client's credentials");
await new Promise((r) => setTimeout(r, 2500)); // longer than the retry delay
assert.equal(sockets.length, 4, "the cancelled retry never fires");
assert.equal(sockets.slice(3).every((x) => x.ws.url() === "wss://127.0.0.1:2/"), true);

// The new connection reconnects on its own account, with its own token.
sockets[3].ws.close();
await waitFor(() => sockets.length === 5 && sockets[4].sent.length >= 2);
assert.equal(sockets[4].ws.url(), "wss://127.0.0.1:2/");
assert.equal(sockets[4].sent[1].includes(tokenOf(3)), true, "resumes with the new connection's token");

assert.deepEqual(errors, []);
await browser.close();
server.close();
console.log("reconnect ok");
