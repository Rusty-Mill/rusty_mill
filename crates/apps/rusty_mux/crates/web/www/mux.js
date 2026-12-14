// rusty_mux web client, C15 W2: attach to one block over C56's WebSocket and
// paint its screen. All protocol work is in rusty_mux_web.wasm; this file
// moves bytes, turns keys into bytes and draws cells. Serve this folder with rusty_mux_web.wasm
// beside it (cargo build -p rusty_mux_web --target wasm32-unknown-unknown --release).
const FG_DEFAULT = 1 << 14, BG_DEFAULT = 1 << 15;
const BOLD = 1 << 1, UNDERLINE = 1 << 4, REVERSE = 1 << 6, HIDDEN = 1 << 7, WIDE_TRAILER = 1;
const THEME = { fg: "#d8dbe6", bg: "#11131a" };
const FONT = "16px ui-monospace, Menlo, Consolas, monospace";

const $ = (id) => document.getElementById(id);
const hex = (n) => "#" + (n & 0xffffff).toString(16).padStart(6, "0");
const bytesOf = (s) => Uint8Array.from(s.replace(/-/g, "").match(/../g) ?? [], (h) => parseInt(h, 16));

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

let cell = null; // the last painted cell size in px, what the window is divided by

function paint(view) {
  const cv = $("screen"), g = cv.getContext("2d");
  const size = x.mux_size(view), cols = size >>> 16, rows = size & 0xffff;
  g.font = FONT;
  const cw = Math.ceil(g.measureText("M").width), ch = 20;
  cell = { cw, ch };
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
  const up = x.mux_scrolled(view);
  $("scrolled").hidden = up === 0;
  $("scrolled").textContent = `Scrolled up ${up} of ${x.mux_history(view)} lines. Typing or Shift+End returns to the live screen.`;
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

// Keys to the bytes a terminal program expects. Modifiers other than Ctrl and
// Alt on letters are not sent (W3 limits, D684).
const NAMED = {
  Enter: "\r", Backspace: "\x7f", Tab: "\t", Escape: "\x1b",
  Delete: "\x1b[3~", PageUp: "\x1b[5~", PageDown: "\x1b[6~",
};
// Cursor keys: `ESC [ x`, or `ESC O x` while the program has DECCKM on.
const CURSOR = { ArrowUp: "A", ArrowDown: "B", ArrowRight: "C", ArrowLeft: "D", Home: "H", End: "F" };
const APP_CURSOR = 1; // bit 0 of mux_modes

let modes = () => 0; // the current connection's terminal modes

function keyBytes(e) {
  if (e.isComposing || e.metaKey) return null;
  if (CURSOR[e.key]) return (modes() & APP_CURSOR ? "\x1bO" : "\x1b[") + CURSOR[e.key];
  if (NAMED[e.key]) return NAMED[e.key];
  if ([...e.key].length !== 1) return null;
  if (e.ctrlKey && /^[a-zA-Z[\\\]^_@]$/.test(e.key)) return String.fromCharCode(e.key.toUpperCase().charCodeAt(0) & 31);
  if (e.ctrlKey) return null;
  return e.altKey ? "\x1b" + e.key : e.key;
}

let typing = () => {};
let pasting = () => {};
let current = null; // the socket the handlers below belong to

// The screen is the keyboard stop (Tab reaches it, Shift+Tab leaves it). Keys
// go to the block only while it is captured, by click or Enter/Space on the
// screen with a connection; Ctrl+] hands them back (Tab is a terminal key then).
function capture() {
  if (current) $("keys").focus();
}
$("screen").addEventListener("click", capture);
$("screen").addEventListener("keydown", (e) => {
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    capture();
  }
});
$("keys").addEventListener("focus", () => $("screen").classList.add("capturing"));
$("keys").addEventListener("blur", () => $("screen").classList.remove("capturing"));
$("keys").addEventListener("keydown", (e) => {
  if (e.ctrlKey && e.key === "]") {
    e.preventDefault();
    $("screen").focus();
    return;
  }
  if (e.shiftKey && !e.ctrlKey && !e.altKey && SCROLL_KEYS[e.key] && cell) {
    e.preventDefault();
    scrolling(SCROLL_KEYS[e.key]());
    return;
  }
  const s = keyBytes(e);
  if (s === null) return;
  e.preventDefault();
  typing(s);
});
$("keys").addEventListener("compositionend", (e) => {
  typing(e.data);
  e.target.value = "";
});
$("keys").addEventListener("paste", (e) => {
  e.preventDefault();
  pasting(e.clipboardData.getData("text"));
});

// Window resize: the block has one size for all clients, so only the lease
// holder asks for it, and only when the window changes (never at attach).
// The screen follows the server's BlockResized event, not this request.
let resizing = () => {};
let fitTimer = 0;
function fit() {
  if (!current || !cell) return;
  const cv = $("screen");
  const cols = Math.max(Math.floor((innerWidth - cv.offsetLeft - 8) / cell.cw), 1);
  const rows = Math.max(Math.floor((innerHeight - cv.offsetTop - 8) / cell.ch), 1);
  resizing(cols, rows);
}
addEventListener("resize", () => {
  clearTimeout(fitTimer);
  fitTimer = setTimeout(fit, 150);
});

// Mouse: while the program asks for reports (?1000, ?1002, ?1003) the screen's
// pointer events go to it as typing; Shift keeps them for the page (the usual
// way to select text). A press or wheel step asks for the lease like a key;
// motion alone never does.
const tracking = () => (modes() >> 2) & 3; // 0 off, 1 click, 2 drag, 3 any
let mousing = () => {}; // (action 0 press 1 release 2 move, button, mods, col, row)
const down = []; // the buttons pressed on the screen, oldest first
let lastCell = "";
let lastAt = { col: 0, row: 0 }; // the cell of the last report, where a forced release goes
const modsOf = (e) => (e.altKey ? 2 : 0) | (e.ctrlKey ? 4 : 0);
function report(e, action, button) {
  const cv = $("screen"), r = cv.getBoundingClientRect();
  const col = Math.min(Math.max(Math.floor((e.clientX - r.left) / cell.cw), 0), Math.floor(cv.width / cell.cw) - 1);
  const row = Math.min(Math.max(Math.floor((e.clientY - r.top) / cell.ch), 0), Math.floor(cv.height / cell.ch) - 1);
  if (action === 2 && lastCell === `${col},${row},${button}`) return;
  lastCell = `${col},${row},${button}`;
  lastAt = { col, row };
  mousing(action, button, modsOf(e), col, row);
}
// Forget every pressed button. With `send`, the program is told each was
// released first (the page lost the real release: blur, or the pointer let go
// outside the window); a replaced view never is, its press belongs to the old one.
function releaseAll(send) {
  const held = down.splice(0).reverse();
  lastCell = "";
  if (send && current) for (const b of held) mousing(1, b, 0, lastAt.col, lastAt.row);
}
const reporting = (e) => current && cell && tracking() > 0 && !e.shiftKey;
const dragging = () => down.at(-1) ?? 3; // the newest button held, 3 for none
$("screen").addEventListener("mousedown", (e) => {
  if (!reporting(e) || e.button > 2) return;
  e.preventDefault();
  if (!down.includes(e.button)) down.push(e.button);
  lastCell = "";
  report(e, 0, e.button);
});
addEventListener("mouseup", (e) => {
  const at = down.indexOf(e.button);
  if (at < 0) return;
  down.splice(at, 1); // the button released, not the newest one
  if (current && cell) report(e, 1, e.button); // a release closes its press even with Shift now down
});
addEventListener("blur", () => releaseAll(true));
addEventListener("mousemove", (e) => {
  if (down.length && e.buttons === 0) releaseAll(true); // the release happened where the page could not see it
  if (reporting(e) && (down.length || e.target === $("screen"))) report(e, 2, dragging());
});
// Scrollback is local to this page: the wheel (when the program is not
// tracking the mouse, or Shift is held) and Shift+PageUp/PageDown/Home/End
// move the view through history; typing returns to the live screen.
let scrolling = () => {};
const rowsShown = () => Math.round($("screen").height / cell.ch);
$("screen").addEventListener("wheel", (e) => {
  if (!current || !cell || e.deltaY === 0) return; // sideways gestures are not wheel steps
  e.preventDefault();
  if (reporting(e)) return report(e, 0, e.deltaY < 0 ? 4 : 5);
  const lines = e.deltaMode === 1 ? e.deltaY : e.deltaY / cell.ch;
  scrolling(-Math.sign(lines) * Math.max(1, Math.round(Math.abs(lines))));
}, { passive: false });
const SCROLL_KEYS = { PageUp: () => rowsShown() - 1, PageDown: () => 1 - rowsShown(), Home: () => 2 ** 30, End: () => -(2 ** 30) };
$("screen").addEventListener("contextmenu", (e) => {
  if (reporting(e)) e.preventDefault();
});

let retry = () => {};
let flush = () => {};
$("retry").addEventListener("click", () => retry());

// Reconnect (D44): a dropped connection is retried for 30 s, the server's
// grace, with the client id and token the last Welcome gave. The server then
// keeps this client (shares, lease), and the page attaches again and gets a
// fresh checkpoint. Typing asks for the lease again (D46, D684).
const GRACE_MS = 30000;
let wanted = null; // the connection the user asked for: { block, url, token }
let again = null; // the pending reconnect timer

function connect(resume, since) {
  const { block, url, token } = wanted;
  const ws = new WebSocket(url);
  current = ws;
  releaseAll(false); // a press on the old view is not this view's
  ws.binaryType = "arraybuffer";
  const view = x.mux_new();
  flush = () => {
    const n = x.mux_out_len(view);
    if (n) ws.send(new Uint8Array(x.memory.buffer, x.mux_out(view), n).slice());
    x.mux_sent(view);
  };
  typing = (text) => {
    const bytes = new TextEncoder().encode(text), p = put(bytes);
    const r = x.mux_input(view, p, bytes.length);
    x.mux_free(p, bytes.length);
    if (r < 0) return fail(view, ws);
    flush();
    if (x.mux_ready(view)) paint(view); // typing leaves the scrollback
  };
  modes = () => x.mux_modes(view);
  scrolling = (lines) => {
    if (x.mux_scroll(view, lines)) paint(view);
  };
  mousing = (action, button, mods, col, row) => {
    if (x.mux_mouse(view, action, button, mods, col, row) < 0) return fail(view, ws);
    flush();
  };
  resizing = (cols, rows) => {
    const fitted = x.mux_fit(cols, rows); // what the server accepts (its size limits)
    if (x.mux_resize(view, fitted >>> 16, fitted & 0xffff) < 0) return fail(view, ws);
    flush();
  };
  pasting = (text) => {
    const bytes = new TextEncoder().encode(text), p = put(bytes);
    const r = x.mux_paste(view, p, bytes.length); // wrapped when the program asked (?2004)
    x.mux_free(p, bytes.length);
    if (r < 0) return fail(view, ws);
    flush();
    if (x.mux_ready(view)) paint(view);
  };
  ws.onopen = () => {
    if (current !== ws) return;
    $("status").textContent = resume ? "Reconnected, attaching…" : "Connected, attaching…";
    ws.send(bytesOf(token)); // C56: the token is the first 32 bytes
    const p = put(block);
    let r;
    if (resume) {
      const c = put(resume.client), t = put(resume.token);
      r = x.mux_resume(view, p, c, t);
      x.mux_free(c, 16);
      x.mux_free(t, 16);
    } else r = x.mux_start(view, p);
    x.mux_free(p, 16);
    if (r < 0) return fail(view, ws);
    flush();
  };
  ws.onmessage = (m) => {
    if (current !== ws) return;
    x.mux_now(performance.now()); // wasm32 has no clock of its own (D682)
    const bytes = new Uint8Array(m.data), p = put(bytes);
    const r = x.mux_push(view, p, bytes.length);
    x.mux_free(p, bytes.length);
    if (r < 0) return fail(view, ws);
    if (r === 2) $("status").textContent = `Typing refused: ${errorText(view)}. The owner must grant this client the lease (C14, C77).`;
    else if (r === 3) $("status").textContent = `Resize refused: ${errorText(view)}.`;
    else if (r > 0) return refused(view);
    $("retry").hidden = true;
    flush();
    if (x.mux_ready(view)) {
      if (r !== 2 && r !== 3) $("status").textContent = x.mux_lease(view) === 2 ? "Attached, typing (lease held)." : "Attached. Click the screen and type.";
      paint(view);
      since = null; // attached: a later drop starts a new grace
    }
  };
  ws.onclose = () => {
    // What the next connection resumes with: read it before the view goes.
    const c = x.mux_alloc(16), t = x.mux_alloc(16);
    const ok = x.mux_takeover(view, c, t) === 0;
    const next = ok && { client: new Uint8Array(x.memory.buffer, c, 16).slice(), token: new Uint8Array(x.memory.buffer, t, 16).slice() };
    x.mux_free(c, 16);
    x.mux_free(t, 16);
    const mine = current === ws;
    if (mine) {
      typing = pasting = resizing = mousing = scrolling = retry = flush = () => {}; // the view is about to be freed
      modes = () => 0;
      current = null;
      releaseAll(false);
      if (document.activeElement === $("keys")) $("screen").focus(); // never leave focus on a dead capture
    }
    x.mux_drop(view);
    if (!mine) return;
    const failed = $("status").textContent.startsWith("Error") || $("status").textContent.startsWith("Refused");
    const t0 = since ?? performance.now();
    const left = GRACE_MS - (performance.now() - t0);
    if (failed || (!next && !resume) || left <= 0) {
      if (!failed) $("status").textContent = "Disconnected.";
      return;
    }
    $("status").textContent = `Reconnecting (${Math.ceil(left / 1000)} s left)…`;
    again = setTimeout(() => {
      again = null;
      if (wanted) connect(next || resume, t0);
    }, Math.min(1000, left));
  };
}

$("f").addEventListener("submit", (e) => {
  e.preventDefault();
  const block = bytesOf($("block").value);
  if (block.length !== 16) {
    $("status").textContent = "Error: the block id is not a uuid.";
    return;
  }
  clearTimeout(again);
  wanted = { block, url: $("url").value, token: $("token").value };
  if (current) {
    const old = current;
    current = null; // its close is not ours to retry
    old.close();
  }
  // The old connection's view is freed when its socket closes: nothing may
  // reach it from now on, Retry included.
  typing = pasting = resizing = mousing = scrolling = retry = flush = () => {};
  modes = () => 0;
  $("retry").hidden = true;
  connect(null, null);
});
