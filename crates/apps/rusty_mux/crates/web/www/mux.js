// rusty_mux web client, C15 W2: attach to one block over C56's WebSocket and
// paint its screen. All protocol work is in rusty_mux_web.wasm; this file
// moves bytes and draws cells. Serve this folder with rusty_mux_web.wasm
// beside it (cargo build -p rusty_mux_web --target wasm32-unknown-unknown --release).
const FG_DEFAULT = 1 << 14, BG_DEFAULT = 1 << 15;
const BOLD = 1 << 1, UNDERLINE = 1 << 4, REVERSE = 1 << 6, HIDDEN = 1 << 7, WIDE_TRAILER = 1;
const THEME = { fg: "#d8dbe6", bg: "#11131a" };
const FONT = "16px ui-monospace, Menlo, Consolas, monospace";

const $ = (id) => document.getElementById(id);
const hex = (n) => "#" + (n & 0xffffff).toString(16).padStart(6, "0");
const bytesOf = (s) => Uint8Array.from(s.replace(/-/g, "").match(/../g), (h) => parseInt(h, 16));

const { instance } = await WebAssembly.instantiateStreaming(fetch("rusty_mux_web.wasm"));
const x = instance.exports;

function put(bytes) {
  const p = x.mux_alloc(bytes.length);
  new Uint8Array(x.memory.buffer, p, bytes.length).set(bytes);
  return p;
}

const uuid = (b) => {
  const h = Array.from(b, (v) => v.toString(16).padStart(2, "0")).join("");
  return [h.slice(0, 8), h.slice(8, 12), h.slice(12, 16), h.slice(16, 20), h.slice(20)].join("-");
};

function errorText(view) {
  return new TextDecoder().decode(new Uint8Array(x.memory.buffer, x.mux_error(view), x.mux_error_len(view)));
}

function fail(view, ws) {
  $("status").textContent = "Error: " + errorText(view);
  ws.close();
}

function paint(view) {
  const cv = $("screen"), g = cv.getContext("2d");
  const size = x.mux_size(view), cols = size >>> 16, rows = size & 0xffff;
  g.font = FONT;
  const cw = Math.ceil(g.measureText("M").width), ch = 20;
  if (cv.width !== cols * cw || cv.height !== rows * ch) {
    cv.width = cols * cw;
    cv.height = rows * ch;
    g.font = FONT;
  }
  const cells = new Uint32Array(x.memory.buffer, x.mux_cells(view), cols * rows * 4);
  g.textBaseline = "middle";
  for (let i = 0; i < cols * rows; i++) {
    const [cp, fg, bg, flags] = cells.subarray(i * 4, i * 4 + 4);
    let f = flags & FG_DEFAULT ? THEME.fg : hex(fg), b = flags & BG_DEFAULT ? THEME.bg : hex(bg);
    if (flags & REVERSE) [f, b] = [b, f];
    const px = (i % cols) * cw, py = Math.floor(i / cols) * ch;
    g.fillStyle = b;
    g.fillRect(px, py, cw, ch);
    if (flags & (WIDE_TRAILER | HIDDEN) || cp === 32 || cp === 0) continue;
    g.fillStyle = f;
    g.font = (flags & BOLD ? "bold " : "") + FONT;
    g.fillText(String.fromCodePoint(cp), px, py + ch / 2);
    if (flags & UNDERLINE) g.fillRect(px, py + ch - 3, cw, 1);
  }
  const c = x.mux_cursor(view);
  if (c >>> 31) {
    g.strokeStyle = THEME.fg;
    g.strokeRect(((c >>> 16) & 0x7fff) * cw + 0.5, (c & 0xffff) * ch + 0.5, cw - 1, ch - 1);
  }
}

// A guest sees a session only once its owner shares it with this client (C14).
function refused(view) {
  const id = x.mux_alloc(16);
  x.mux_client(view, id);
  const me = uuid(new Uint8Array(x.memory.buffer, id, 16));
  x.mux_free(id, 16);
  $("status").textContent = `Refused: ${errorText(view)}. This client is ${me}; share a session with it (share-session), then retry.`;
  $("retry").hidden = false;
  retry = () => {
    $("retry").hidden = true;
    x.mux_attach(view);
    flush();
  };
}

let retry = () => {};
let flush = () => {};
$("retry").addEventListener("click", () => retry());

$("f").addEventListener("submit", (e) => {
  e.preventDefault();
  const ws = new WebSocket($("url").value);
  ws.binaryType = "arraybuffer";
  const view = x.mux_new();
  flush = () => {
    const n = x.mux_out_len(view);
    if (n) ws.send(new Uint8Array(x.memory.buffer, x.mux_out(view), n).slice());
    x.mux_sent(view);
  };
  ws.onopen = () => {
    $("status").textContent = "Connected, attaching…";
    ws.send(bytesOf($("token").value)); // C56: the token is the first 32 bytes
    const p = put(bytesOf($("block").value));
    if (x.mux_start(view, p) < 0) return fail(view, ws);
    x.mux_free(p, 16);
    flush();
  };
  ws.onmessage = (m) => {
    x.mux_now(performance.now()); // wasm32 has no clock of its own (D682)
    const bytes = new Uint8Array(m.data), p = put(bytes);
    const r = x.mux_push(view, p, bytes.length);
    x.mux_free(p, bytes.length);
    if (r < 0) return fail(view, ws);
    if (r > 0) return refused(view);
    $("retry").hidden = true;
    flush();
    if (x.mux_ready(view)) {
      $("status").textContent = "Attached (view only).";
      paint(view);
    }
  };
  ws.onclose = () => {
    if (!$("status").textContent.startsWith("Error")) $("status").textContent = "Disconnected.";
    x.mux_drop(view);
  };
});
