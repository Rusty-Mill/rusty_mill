// The page half of rusty_board_web: canvas, input, fetch and the token. A wasm
// module paints the columns and decides what to read; it never sees the
// token, which is attached here, to each request, as ui.html does.
//
// Two rungs, one interface (`be`): WebGPU when `navigator.gpu` works, else the
// CPU canvas. The WebGPU module is a second download, made only when asked.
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

async function cpuRung() {
  const { instance } = await WebAssembly.instantiateStreaming(fetch("rusty_board_web.wasm"), {});
  const x = instance.exports;
  const host = x.brd_new();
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
  const mod = await import("./rusty_board_web_gpu.js");
  await mod.default();
  const dpr = window.devicePixelRatio || 1;
  setSize(dpr);
  const b = await mod.Board.create(canvas, canvas.width, canvas.height);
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

let be;
async function choose() {
  try {
    be = await gpuRung();
  } catch (e) {
    console.info("WebGPU rung unavailable:", e);
    freshCanvas();
    be = await cpuRung();
  }
  document.getElementById("rung").textContent = be.name;
}

// The GPU went away mid-session: carry on with the CPU rung.
async function fallBack(e) {
  console.warn("WebGPU rung failed, using the CPU canvas:", e);
  freshCanvas();
  be = await cpuRung();
  document.getElementById("rung").textContent = be.name;
  resize();
  canvas.focus();
  be.start();
  pump();
}

function paint() {
  try {
    be.frame();
  } catch (e) {
    if (be.name === "WebGPU") fallBack(e);
    else throw e;
  }
}

function resize() {
  const dpr = window.devicePixelRatio || 1;
  setSize(dpr);
  be.resize(canvas.width, canvas.height, Math.round(dpr * 1000));
  paint();
}

function onKey(e) {
  const code = KEYS[e.key];
  if (!code || e.ctrlKey || e.metaKey || e.altKey) return;
  e.preventDefault();
  be.key(code);
  paint();
  pump();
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
    for (let ask = be.ask(); ask; ask = be.ask()) {
      try {
        const r = await call(ask.op, ask.args || undefined);
        be.reply(ask.seq, r.ok, r.ok ? r.text : errorText(r.text, r.statusText));
      } catch (e) {
        be.reply(ask.seq, false, String(e.message || e));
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

window.addEventListener("resize", resize);
setInterval(() => {
  if (document.visibilityState !== "visible") return;
  be.poll();
  pump();
}, POLL_MS);

// On the body, so a replaced canvas keeps working; the token field is left alone.
document.body.addEventListener("keydown", (e) => {
  if (e.target.tagName !== "INPUT") onKey(e);
});

await choose();
resize();
canvas.focus();
be.start();
pump();
