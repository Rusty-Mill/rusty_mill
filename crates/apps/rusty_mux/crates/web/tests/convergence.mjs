// The page in a real Chromium, driven by `rusty_mux_server/tests/web_browser.rs`
// against a real `--wss` server (C15 W5). The Rust side owns the session and
// decides what to check; this script is the page's hands and eyes. It reads
// one command per line on stdin and answers each with one JSON line:
//   refused        -> {client}   wait for "Refused" and name this client
//   retry          -> {}         press Retry attach (after the owner shared)
//   wait NEEDLE    -> {screen}   wait until the engine's screen shows NEEDLE
//   drop           -> {}         go offline and close the socket: the page's
//                                retries (D44) cannot connect until `release`
//   opened         -> {n}        how many sockets have opened since the start
//   release        -> {}         come back online; the next retry connects
//   quit           -> {}
// The screen is the cell buffer the page paints from (read through the wasm
// exports, which an init script wraps), as text, trailing blanks trimmed.
// Usage: node convergence.mjs WASM wss://ADDR BLOCK_UUID TOKEN_HEX
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { createInterface } from "node:readline";
import { readFileSync } from "node:fs";

const { chromium } = createRequire(import.meta.url)("playwright");
const [wasmPath, url, block, token] = process.argv.slice(2);
const here = new URL("../", import.meta.url);
const files = { "/index.html": ["index.html", "text/html"], "/mux.js": ["mux.js", "text/javascript"] };
const http = createServer((q, r) => {
  const f = files[q.url === "/" ? "/index.html" : q.url];
  if (q.url === "/rusty_mux_web.wasm") return r.writeHead(200, { "content-type": "application/wasm" }).end(readFileSync(wasmPath));
  if (!f) return r.writeHead(404).end();
  r.writeHead(200, { "content-type": f[1] }).end(readFileSync(new URL("www/" + f[0], here)));
}).listen(0, "127.0.0.1");

// The server's certificate is a throwaway one.
const browser = await chromium.launch({ args: ["--ignore-certificate-errors"] });
const context = await browser.newContext();
const page = await context.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
page.on("console", (m) => process.stderr.write("[page] " + m.text() + "\n"));
await page.addInitScript(() => {
  window.__sockets = [];
  window.__opened = 0;
  const Socket = window.WebSocket;
  window.WebSocket = class extends Socket {
    constructor(...a) {
      super(...a);
      window.__sockets.push(this);
      this.addEventListener("open", () => window.__opened++);
    }
  };
  window.__views = new Set(); // the page's live views, by wasm handle
  const instantiate = WebAssembly.instantiateStreaming;
  WebAssembly.instantiateStreaming = async (...a) => {
    const r = await instantiate.apply(WebAssembly, a);
    const ex = r.instance.exports;
    window.__x = ex;
    const wrap = {
      mux_new: (...b) => { const v = ex.mux_new(...b); window.__views.add(v); return v; },
      mux_drop: (v) => { window.__views.delete(v); return ex.mux_drop(v); },
    };
    return { module: r.module, instance: { exports: { ...ex, ...wrap } } };
  };
});
await page.goto(`http://127.0.0.1:${http.address().port}/`);

const status = () => page.evaluate(() => document.getElementById("status").textContent);
const screen = () =>
  page.evaluate(() => {
    const x = window.__x, view = [...window.__views].at(-1);
    if (view === undefined || !x.mux_ready(view)) return null;
    const size = x.mux_size(view), cols = size >>> 16, rows = size & 0xffff;
    const cells = new Uint32Array(x.memory.buffer, x.mux_cells(view), cols * rows * 4);
    const lines = [];
    for (let y = 0; y < rows; y++) {
      let line = "";
      for (let c = 0; c < cols; c++) line += String.fromCodePoint(cells[(y * cols + c) * 4] || 32);
      lines.push(line.trimEnd());
    }
    while (lines.length && lines.at(-1) === "") lines.pop();
    return lines.join("\n");
  });
const until = async (what, probe) => {
  for (let i = 0; i < 400; i++) {
    const got = await probe();
    if (got) return got;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`timed out: ${what}; status: ${await status()}`);
};

const commands = {
  async refused() {
    const m = await until("a refusal", async () => (await status()).match(/Refused.*This client is ([0-9a-f-]{36})/));
    return { client: m[1] };
  },
  async retry() {
    await page.click("#retry");
    return {};
  },
  async wait(needle) {
    return { screen: await until(`${needle} on screen`, async () => ((await screen()) ?? "").includes(needle) && (await screen())) };
  },
  async drop() {
    await context.setOffline(true); // the page's retries fail until release
    await page.evaluate(() => window.__sockets.at(-1).close());
    await until("the socket to close", () => page.evaluate(() => window.__sockets.at(-1).readyState === 3));
    return {};
  },
  async opened() {
    return { n: String(await page.evaluate(() => window.__opened)) };
  },
  async release() {
    await context.setOffline(false);
    return {};
  },
  async quit() {
    return {};
  },
};

await page.fill("#url", url);
await page.fill("#token", token);
await page.fill("#block", block);
await page.click("form button:first-of-type");

let code = 0;
for await (const line of createInterface({ input: process.stdin })) {
  const [name, ...rest] = line.split(" ");
  try {
    if (!commands[name]) throw new Error("unknown command " + name);
    const answer = await commands[name](rest.join(" "));
    if (errors.length) throw new Error("page error: " + errors.join("; "));
    console.log(JSON.stringify(answer));
  } catch (e) {
    console.log(JSON.stringify({ error: String(e.message ?? e) }));
    code = 1;
    break;
  }
  if (name === "quit") break;
}
await browser.close();
http.close();
process.exit(code);
