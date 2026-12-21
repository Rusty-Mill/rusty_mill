// The page half of rusty_board_web: canvas, input, fetch and the token. A wasm
// module paints the columns and decides what to read; it never sees the
// token, which is attached here, to each request, as ui.html does.
//
// Two rungs, one interface (`be`): WebGPU when `navigator.gpu` works, else the
// CPU canvas. The WebGPU module is a second download, made only when asked.
import { makeAuth } from "./auth.js";
import { makeDriver } from "./driver.js";
import { makeMirror } from "./mirror.js";

const POLL_MS = 5000;
const KEYS = { ArrowUp: 1, ArrowDown: 2, ArrowLeft: 3, ArrowRight: 4, r: 5, p: 6, Tab: 6, Enter: 7 };
const TOKEN_KEY = "rusty-board-token";

let canvas = document.getElementById("board");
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


// ---- Rungs: each takes the canvas and returns the same few functions. ----

// The interface font's two faces: fetched once, cached by the browser, shared
// by both rungs. They are not in the wasm modules.
let fonts;
function loadFonts() {
  fonts ??= Promise.all(["InstrumentSans-Regular.ttf", "InstrumentSans-Medium.ttf"].map(async (name) => {
    const r = await fetch(name);
    if (!r.ok) throw new Error("the interface font " + name + " could not be fetched (" + r.status + ")");
    return new Uint8Array(await r.arrayBuffer());
  })).catch((e) => { fonts = undefined; throw e; });
  return fonts;
}

async function cpuRung() {
  const [{ instance }, [regular, medium]] = await Promise.all([
    WebAssembly.instantiateStreaming(fetch("rusty_board_web.wasm"), {}),
    loadFonts(),
  ]);
  const x = instance.exports;
  const put = (bytes) => {
    const p = x.brd_alloc(bytes.length);
    new Uint8Array(x.memory.buffer, p, bytes.length).set(bytes);
    return p;
  };
  const [rp, mp] = [put(regular), put(medium)];
  const host = x.brd_new(rp, regular.length, mp, medium.length);
  x.brd_free(rp, regular.length);
  x.brd_free(mp, medium.length);
  if (!host) throw new Error("the interface font could not be loaded");
  const ctx = canvas.getContext("2d");
  const text = (ptr, len) => decoder.decode(new Uint8Array(x.memory.buffer, ptr, len));
  return {
    name: "CPU canvas",
    resize: (w, h, milli) => x.brd_resize(host, w, h, milli),
    start: () => x.brd_start(host),
    poll: () => x.brd_poll(host),
    key: (code) => x.brd_key(host, code),
    ask() {
      const seq = x.brd_ask(host);
      if (!seq) return null;
      const len = x.brd_alloc(8);
      const op = text(x.brd_ask_op(len), new Uint32Array(x.memory.buffer, len, 1)[0]);
      const args = text(x.brd_ask_args(len), new Uint32Array(x.memory.buffer, len, 1)[0]);
      x.brd_free(len, 8);
      return { seq, op, args };
    },
    reply(seq, ok, body) {
      const bytes = encoder.encode(body);
      const ptr = x.brd_alloc(bytes.length || 1);
      new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
      x.brd_reply(host, seq, ok ? 1 : 0, ptr, bytes.length);
      x.brd_free(ptr, bytes.length || 1);
    },
    mirror() {
      const len = x.brd_alloc(8);
      const json = text(x.brd_mirror(host, len), new Uint32Array(x.memory.buffer, len, 1)[0]);
      x.brd_free(len, 8);
      return json;
    },
    frame() {
      if (!x.brd_frame(host)) return;
      const size = x.brd_frame_size(host);
      const w = size >>> 16, h = size & 0xffff;
      const pixels = new Uint8ClampedArray(x.memory.buffer, x.brd_frame_ptr(host), w * h * 4);
      ctx.putImageData(new ImageData(new Uint8ClampedArray(pixels), w, h), 0, 0);
    },
  };
}

async function gpuRung() {
  if (!navigator.gpu) throw new Error("no WebGPU");
  const [mod, [regular, medium]] = await Promise.all([import("./rusty_board_web_gpu.js"), loadFonts()]);
  await mod.default();
  const dpr = window.devicePixelRatio || 1;
  setSize(dpr);
  const b = await mod.Board.create(canvas, canvas.width, canvas.height, regular, medium);
  return {
    name: "WebGPU",
    resize: (w, h, milli) => b.resize(w, h, milli),
    start: () => b.start(),
    poll: () => b.poll(),
    key: (code) => b.key(code),
    ask() {
      const seq = b.ask();
      return seq ? { seq, op: b.ask_op(), args: b.ask_args() } : null;
    },
    reply: (seq, ok, body) => b.reply(seq, ok, body),
    mirror: () => b.mirror(),
    frame: () => b.frame(),
  };
}

function setSize(dpr) {
  canvas.width = Math.max(1, Math.round(window.innerWidth * dpr));
  canvas.height = Math.max(1, Math.round(window.innerHeight * dpr));
}

// A canvas that gave a WebGPU context cannot give a 2D one: start the CPU
// rung on a fresh canvas.
function freshCanvas() {
  const fresh = canvas.cloneNode(false);
  canvas.replaceWith(fresh);
  canvas = fresh;
}

// Nothing can draw the board: say so, and offer a reload.
function showFailure(cause) {
  console.error("Board page cannot draw:", cause);
  document.getElementById("rung").textContent = "unavailable";
  document.getElementById("failwhy").textContent = String((cause && cause.message) || cause);
  document.getElementById("fail").classList.add("open");
  document.getElementById("reload").focus();
}

const mirror = makeMirror(document, document.getElementById("mirror"));

const driver = makeDriver({
  gpuRung,
  cpuRung,
  call: (op, args) => call(op, args),
  errorText,
  swapCanvas: freshCanvas,
  label: (name) => { document.getElementById("rung").textContent = name; },
  warn: (...what) => console.warn(...what),
  shown: (json) => mirror.update(json),
  fail: showFailure,
  // The CPU rung took over after the GPU was lost: start it as at load.
  ready(next) {
    resize();
    canvas.focus();
    next.start();
    driver.pump();
  },
});

function resize() {
  const dpr = window.devicePixelRatio || 1;
  setSize(dpr);
  driver.use((be) => be.resize(canvas.width, canvas.height, Math.round(dpr * 1000)));
  driver.paint();
}

// The board's keys act only while a renderer is live and focus is on the page
// itself (the body or the canvas): a dialog's controls, the failure dialog's
// Reload above all, keep the browser's own Tab and Enter.
function onKey(e) {
  if (!driver.rung || (e.target !== document.body && e.target !== canvas)) return;
  const code = KEYS[e.key];
  if (!code || e.ctrlKey || e.metaKey || e.altKey) return;
  e.preventDefault();
  driver.use((be) => be.key(code));
  driver.paint();
  driver.pump();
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

// One deadline covers the request and its body, so a stalled server fails the read.
async function send(op, args, sent) {
  const headers = { "content-type": "application/json" };
  if (sent) headers.authorization = "Bearer " + sent;
  const stop = AbortSignal.timeout(DEADLINE_MS);
  const r = await fetch("/api/" + op, { method: "POST", headers, body: args ?? "{}", signal: stop });
  const text = await r.text();
  return { status: r.status, ok: r.ok, statusText: r.statusText, text };
}

const call = makeAuth({
  send,
  askToken: askForToken,
  saveToken(token) {
    try { localStorage.setItem(TOKEN_KEY, token); } catch { /* page-only token */ }
  },
  initial: token,
});

function errorText(text, fallback) {
  try { return JSON.parse(text).error || fallback; } catch { return fallback; }
}

window.addEventListener("resize", resize);
setInterval(() => {
  if (document.visibilityState !== "visible") return;
  driver.use((be) => be.poll());
  driver.pump();
}, POLL_MS);

// On the body, so a replaced canvas keeps working.
document.body.addEventListener("keydown", onKey);

try {
  await driver.choose();
} catch (e) {
  showFailure(e);
}
// With no renderer the failure dialog has the focus and keeps it.
if (driver.rung) {
  resize();
  canvas.focus();
  driver.use((be) => be.start());
  driver.pump();
}
