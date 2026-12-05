// Browser check of the search box: number, words, tag:, by: and in: narrow the board; the address keeps the query.
//
//   D=$(mktemp -d); echo '{"demo": ["crates/apps/demo"]}' > $D/p.json
//   rusty_mill_board --settings-dir $D --projects $D/p.json --http 127.0.0.1:8799 2>$D/log &
//   node tests/ui/search.mjs "$(npm root -g)/playwright" http://127.0.0.1:8799 "$(cat $D/first-admin.token)"
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)(process.argv[2]);
const [BASE, TOKEN] = [process.argv[3], process.argv[4]];
const failures = [];
const check = (ok, what) => { console.log(`${ok ? "ok  " : "FAIL"} ${what}`); if (!ok) failures.push(what); };
const api = async (op, args = {}) => {
  const r = await fetch(`${BASE}/api/${op}`, { method: "POST", headers: { "content-type": "application/json", authorization: `Bearer ${TOKEN}` }, body: JSON.stringify(args) });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(`${op}: ${j.error}`);
  return j;
};
const a = (await api("card_add", { title: "alpha widget", tags: ["red"] })).card;
await api("card_add", { title: "beta gadget", tags: ["blue"] });
await api("card_add", { title: `refs #${a.number} and version ${a.number}` });

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? "/opt/pw-browsers/chromium" });
const page = await browser.newPage({ viewport: { width: 1300, height: 900 } });
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
await page.goto(`${BASE}/#token=${TOKEN}`);
await page.waitForSelector(".card");
const titles = async () => (await page.locator(".card b").allInnerTexts()).map((t) => t.replace(/^#\d+ /, "")).sort();
const search = async (q) => { await page.fill("#q", q); await page.waitForTimeout(150); return titles(); };

check((await titles()).length === 3, "no query: all cards show");
check((await search("widget")).join() === "alpha widget", "a word matches the title");
check((await search("tag:blue")).join() === "beta gadget", "tag: matches a tag");
check((await search(`#${a.number}`)).join() === "alpha widget", "#N matches the number only, not a title that mentions it");
check((await search(String(a.number))).length === 2, "a bare number matches the number and title text");
check((await search("alpha gadget")).length === 0, "every term must match");
check((await search("by:nobody")).length === 0, "by: with no holder shows nothing");
check((await search("in:nowhere")).length === 0, "in: an unknown column shows nothing");
await search("gadget");
check(new URL(page.url()).searchParams.get("q") === "gadget", "the address keeps the query");
await page.reload();
await page.waitForSelector(".card");
check((await page.inputValue("#q")) === "gadget" && (await titles()).join() === "beta gadget", "a reload restores it");
check((await search("")).length === 3, "clearing shows all");
// The roadmap lanes follow the search. Needs a project `demo` (see the header): a fresh page with it chosen,
// one card in it, the lane asserted to exist (no skipping), a no-match query hiding it, clearing restoring it.
await api("card_add", { title: "lane probe", project: "demo" });
const ctx = await browser.newContext({ viewport: { width: 1300, height: 900 } });
await ctx.addInitScript(() => { try { localStorage.setItem("project", "demo"); } catch {} });
const rm = await ctx.newPage();
rm.on("pageerror", (e) => errors.push(String(e)));
await rm.goto(`${BASE}/#token=${TOKEN}`);
await rm.waitForSelector(".card");
await rm.click("#view");
await rm.waitForSelector(".roadmap h3");
const lanes = async () => (await rm.locator("[data-lane] .card b").allInnerTexts()).filter((t) => t.includes("lane probe")).length;
check((await rm.locator(".roadmap h3").innerText()) === "Roadmap · demo", "the roadmap is for the chosen project");
check((await lanes()) === 1, "the lane shows the card");
await rm.fill("#q", "zzz-no-such-card");
await rm.waitForTimeout(400);
check((await lanes()) === 0, "a no-match query hides it from the lanes");
await rm.fill("#q", "probe");
await rm.waitForTimeout(400);
check((await lanes()) === 1, "a matching query keeps it");
await rm.fill("#q", "");
await rm.waitForTimeout(400);
check((await lanes()) === 1, "clearing restores it");
check(errors.length === 0, `no page errors ${errors.join()}`);
await browser.close();
process.exit(failures.length ? 1 : 0);
