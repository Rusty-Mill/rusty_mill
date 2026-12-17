// The page half of rusty_board_web: canvas, input, fetch and the token. The
// wasm module paints the columns and decides what to read; it never sees the
// token, which is attached here, to each request, as ui.html does.
const POLL_MS = 5000;
const KEYS = { ArrowUp: 1, ArrowDown: 2, ArrowLeft: 3, ArrowRight: 4, r: 5, p: 6, Tab: 6, Enter: 7 };
const TOKEN_KEY = "rusty-board-token";

const canvas = document.getElementById("board");
const ctx = canvas.getContext("2d");
const sign = document.getElementById("sign");
const decoder = new TextDecoder();
const encoder = new TextEncoder();

let token = null;
try {
  const hash = new URLSearchParams(location.hash.slice(1)).get("token");
  if (hash) {
    localStorage.setItem(TOKEN_KEY, hash);
    history.replaceState(null, "", location.pathname + location.search);
  }
  token = localStorage.getItem(TOKEN_KEY);
} catch {
  // Storage may be blocked: the token then lasts for this page only.
}

const { instance } = await WebAssembly.instantiateStreaming(fetch("rusty_board_web.wasm"), {});
const x = instance.exports;
const host = x.brd_new();
if (!host) throw new Error("the interface font could not be loaded");
document.getElementById("rung").textContent = "CPU canvas";

function readText(ptr, len) {
  return decoder.decode(new Uint8Array(x.memory.buffer, ptr, len));
}

function reply(seq, ok, text) {
  const bytes = encoder.encode(text);
  const ptr = x.brd_alloc(bytes.length || 1);
  new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
  x.brd_reply(host, seq, ok ? 1 : 0, ptr, bytes.length);
  x.brd_free(ptr, bytes.length || 1);
}

const DEADLINE_MS = 15000;

function askForToken(why) {
  return new Promise((resolve) => {
    document.getElementById("why").textContent = why;
    sign.classList.add("open");
    const input = document.getElementById("token");
    input.value = "";
    input.focus();
    document.getElementById("signform").onsubmit = (e) => {
      e.preventDefault();
      sign.classList.remove("open");
      canvas.focus();
      resolve(input.value.trim());
    };
  });
}

async function call(op, args) {
  for (;;) {
    const sent = token;
    const headers = { "content-type": "application/json" };
    if (sent) headers.authorization = "Bearer " + sent;
    // One deadline covers the request and its body, so a stalled server fails the read.
    const stop = AbortSignal.timeout(DEADLINE_MS);
    const r = await fetch("/api/" + op, { method: "POST", headers, body: args ?? "{}", signal: stop });
    const text = await r.text();
    if (r.status !== 401) return { ok: r.ok, statusText: r.statusText, text };
    // A 401 for a token since replaced is retried with the current one.
    if (sent === token) {
      token = await askForToken(sent ? "That token was refused. Enter a current one." : "This board needs a token.");
      try { localStorage.setItem(TOKEN_KEY, token); } catch { /* page-only token */ }
    }
  }
}

let pumping = false;
async function pump() {
  if (pumping) return;
  pumping = true;
  try {
    for (let seq = x.brd_ask(host); seq; seq = x.brd_ask(host)) {
      const len = x.brd_alloc(8);
      const op = readText(x.brd_ask_op(len), new Uint32Array(x.memory.buffer, len, 1)[0]);
      const args = readText(x.brd_ask_args(len), new Uint32Array(x.memory.buffer, len, 1)[0]);
      x.brd_free(len, 8);
      try {
        const r = await call(op, args || undefined);
        reply(seq, r.ok, r.ok ? r.text : errorText(r.text, r.statusText));
      } catch (e) {
        reply(seq, false, String(e.message || e));
      }
    }
  } finally {
    pumping = false;
  }
  paint();
}

function errorText(text, fallback) {
  try { return JSON.parse(text).error || fallback; } catch { return fallback; }
}

function paint() {
  if (!x.brd_frame(host)) return;
  const size = x.brd_frame_size(host);
  const w = size >>> 16, h = size & 0xffff;
  const pixels = new Uint8ClampedArray(x.memory.buffer, x.brd_frame_ptr(host), w * h * 4);
  ctx.putImageData(new ImageData(new Uint8ClampedArray(pixels), w, h), 0, 0);
}

function resize() {
  const dpr = window.devicePixelRatio || 1;
  canvas.width = Math.max(1, Math.round(window.innerWidth * dpr));
  canvas.height = Math.max(1, Math.round(window.innerHeight * dpr));
  x.brd_resize(host, canvas.width, canvas.height, Math.round(dpr * 1000));
  paint();
}

window.addEventListener("resize", resize);
canvas.addEventListener("keydown", (e) => {
  const code = KEYS[e.key];
  if (!code || e.ctrlKey || e.metaKey || e.altKey) return;
  e.preventDefault();
  x.brd_key(host, code);
  paint();
  pump();
});
setInterval(() => {
  if (document.visibilityState !== "visible") return;
  x.brd_poll(host);
  pump();
}, POLL_MS);

resize();
canvas.focus();
x.brd_start(host);
pump();
