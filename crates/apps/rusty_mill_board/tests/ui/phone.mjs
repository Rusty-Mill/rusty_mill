// Browser check of #1754: at 390 px one column shows at a time, the strip switches columns, a card moves in two taps.
//
//   rusty_mill_board --http 127.0.0.1:8797 &           # open board, loopback
//   node tests/ui/phone.mjs "$(npm root -g)/playwright" http://127.0.0.1:8797
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)(process.argv[2]);
const BASE = process.argv[3] ?? "http://127.0.0.1:8797";

const api = async (op, args = {}) => {
  const r = await fetch(`${BASE}/api/${op}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ actor: "other", role: "human", ...args }) });
  const j = await r.json();
  if (!r.ok) throw new Error(`${op}: ${j.error}`);
  return j;
};
const failures = [];
const check = (ok, what) => { console.log(`${ok ? "ok  " : "FAIL"} ${what}`); if (!ok) failures.push(what); };

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? "/opt/pw-browsers/chromium" });
const ctx = await browser.newContext({ viewport: { width: 390, height: 800 }, hasTouch: true, isMobile: true });
const page = await ctx.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
page.on("dialog", (d) => d.accept());

const card = (await api("card_add", { title: "Phone test" })).card;
await api("card_add", { title: "Phone other" });
await page.goto(BASE);
await page.waitForSelector(".card");
await page.fill("#actor", "tester");

const visible = () => page.locator("#board > .col").evaluateAll((cs) => cs.filter((c) => getComputedStyle(c).display !== "none").map((c) => c.dataset.col));
check((await visible()).length === 1, "one column shows at a time: " + (await visible()).join());
const patches = await page.locator("#strip .patch").evaluateAll((ps) => ps.map((p) => [p.textContent, p.getBoundingClientRect().height, p.getBoundingClientRect().width]));
check(patches.length > 3 && patches.every(([t]) => /\d$/.test(t)), "the switcher shows every column with its count");
check(patches.every(([, h]) => h >= 44), "switcher taps are at least 44px tall");
check(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "no horizontal page overflow");

const ready = page.locator('#strip .patch[data-jump="ready"]');
await ready.tap();
check((await visible()).join() === "ready", "tapping Ready shows only Ready");
await page.locator('#strip .patch[data-jump="backlog"]').tap();
check((await visible()).join() === "backlog", "tapping Backlog shows only Backlog");

const q = page.locator(".card", { hasText: "Phone test" }).locator("select.qmove");
check((await q.boundingBox()).height >= 44, "the card's move picker is at least 44px tall");
await q.selectOption({ label: (await q.locator("option").allTextContents()).find((o) => o.startsWith("Ready")) });
await page.waitForFunction(async (id) => (await (await fetch("/api/card_get", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ actor: "o", role: "human", id }) })).json()).card.column === "ready", card.id);
check(true, "choosing Ready on the card moves it with card_move");
check(errors.length === 0, "no page errors: " + errors.join("; "));
await browser.close();
process.exit(failures.length ? 1 : 0);
