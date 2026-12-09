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
const CLIENT = Buffer.alloc(16, 2), TOKEN = Buffer.alloc(16, 3);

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
const sockets = []; // each: { ws, sent: [Buffer] }
await page.routeWebSocket(/.*/, (ws) => {
  const s = { ws, sent: [] };
  sockets.push(s);
  ws.onMessage((m) => {
    s.sent.push(Buffer.from(m));
    if (s.sent.length === 2) ws.send(WELCOME); // token, then Hello: answer it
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
assert.equal(hello.includes(CLIENT) && hello.includes(TOKEN), true, "the Hello names the client and its token: " + hello.toString("hex"));
assert.match(await status(), /Reconnected|attaching/);
await waitFor(() => sockets[1].sent.length === 3, "Attach after the second Welcome");

// Dropped again: it resumes with the token the second Welcome gave.
sockets[1].ws.close();
await waitFor(() => sockets.length === 3);

// Connecting somewhere else ends the retrying: no third reconnect follows.
await page.fill("#url", "wss://127.0.0.1:2");
await page.click("form button:first-of-type");
await waitFor(() => sockets.length === 4);
assert.equal(sockets[3].sent[0]?.length ?? 32, 32);
sockets[3].ws.close();
await waitFor(() => sockets.length === 5);
await until("Reconnect");

assert.deepEqual(errors, []);
await browser.close();
server.close();
console.log("reconnect ok");
