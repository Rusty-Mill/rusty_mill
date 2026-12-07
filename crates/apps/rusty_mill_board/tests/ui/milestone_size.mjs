// Browser check: a milestone's mark on the roadmap grows with the cards linked to it.
//
//   echo '{"rl": ["crates/apps/rocket_league"]}' > /tmp/p.json
//   rusty_mill_board --projects /tmp/p.json --http 127.0.0.1:8797 &
//   node tests/ui/milestone_size.mjs "$(npm root -g)/playwright" http://127.0.0.1:8797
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

const day = 864e5;
const small = (await api("milestone_add", { project: "rl", title: "Small", target_ms: Date.now() + 10 * day })).milestone;
const big = (await api("milestone_add", { project: "rl", title: "Big", target_ms: Date.now() + 20 * day })).milestone;
for (const [m, n] of [[small, 1], [big, 20]])
  for (let i = 0; i < n; i++) {
    const k = (await api("card_add", { title: `${m.title} ${i}`, project: "rl" })).card;
    await api("card_plan", { id: k.id, milestone: m.id });
  }

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? "/opt/pw-browsers/chromium" });
const page = await browser.newPage({ viewport: { width: 1300, height: 700 } });
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
await page.goto(BASE);
await page.waitForSelector(".card");
await page.selectOption("#project", "rl");
await page.click("#view");
await page.waitForSelector(".tl-mark.stone");
const width = async (t) => (await page.locator(`.tl-mark.stone[title^="${t}"]`).boundingBox()).width;
const [ws, wb] = [await width("Small"), await width("Big")];
check(wb > ws, `the 20-card milestone's mark is larger than the 1-card one (${wb.toFixed(1)} > ${ws.toFixed(1)})`);
check((await page.locator('.tl-mark.stone[title^="Big"]').getAttribute("title")).includes("0 of 20 done"), "the tooltip shows done of total");
check(errors.length === 0, `no page errors (${errors.join("; ")})`);
await browser.close();
if (failures.length) { console.error(`${failures.length} failed`); process.exit(1); }
console.log("all browser checks passed");
