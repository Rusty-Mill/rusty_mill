// Browser check of #1755: select several cards, then move, park, tag or close them in one action.
//
//   rusty_mill_board --http 127.0.0.1:8797 &           # open board, loopback
//   node tests/ui/multi_select.mjs "$(npm root -g)/playwright" http://127.0.0.1:8797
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
const page = await (await browser.newContext({ viewport: { width: 390, height: 800 }, hasTouch: true })).newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));

const mk = async (t) => (await api("card_add", { title: `Bulk ${t}` })).card;
const [a, b, c] = [await mk("a"), await mk("b"), await mk("c")];
await api("card_move", { id: c.id, to: "ready" });   // c leaves Backlog
const get = async (x) => (await api("card_get", { id: x.id })).card;
const tile = (t) => page.locator(".card", { hasText: `Bulk ${t}` });
const bar = page.locator("#bulk");

await page.goto(BASE);
await page.waitForSelector(".card");
await page.fill("#actor", "tester");
check(await bar.isHidden(), "the action bar is hidden outside selection mode");
await page.click("#pick");
await tile("a").tap();
await tile("b").tap();
check((await bar.locator(".bn").textContent()) === "2 cards selected", "tapping cards selects them and shows the count");
check(await page.locator("#dlg[open]").count() === 0, "a tap while selecting does not open the card");

// empty selection
await bar.getByRole("button", { name: "Clear" }).click();
check(await bar.locator(".bgo").isDisabled(), "with nothing selected, Review is disabled");

// happy path: add a tag to a, b; c is in Ready
await tile("a").tap(); await tile("b").tap();
await bar.locator(".bk").selectOption("tag");
await bar.locator(".btag").fill("swept");
await bar.locator(".bgo").click();
check(await page.locator("#bulkd li").count() === 2 && await get(a).then((x) => !x.tags.includes("swept")), "the confirm step lists the cards and changes nothing yet");
await page.locator("#bulkd").getByRole("button", { name: /^Apply/ }).click();
await page.waitForSelector("#bulkd h2:has-text('changed')");
check((await get(a)).tags.includes("swept") && (await get(b)).tags.includes("swept"), "tag applied to every selected card");

await page.locator("#bulkd").getByRole("button", { name: "Close" }).click();

// partial refusal across two columns: A in Backlog, C in Work (phone shows one column at a time)
const work = (await api("board_columns")).columns.find((x) => x.kind === "work").id;
await api("card_claim", { id: c.id });
await api("card_move", { id: c.id, to: work });
const strip = (id) => page.locator(`#strip .patch[data-jump="${id}"]`);
await strip("backlog").tap();
await tile("a").tap();
await strip(work).tap();
await tile("c").waitFor();   // the board has caught up with the move
await tile("c").tap();
check((await bar.locator(".bn").textContent()) === "2 cards selected", "a selection survives switching columns on the phone strip");
await bar.locator(".bk").selectOption("close");
await bar.locator(".bgo").click();
const listed = await page.locator("#bulkd li").allTextContents();
check(listed.length === 2 && listed.some((t) => t.includes("Bulk a")) && listed.some((t) => t.includes("Bulk c")) && !listed.some((t) => t.includes("Bulk b")), "the confirm lists exactly A and C: " + listed.join(" | "));
check((await get(a)).column === "backlog" && (await get(c)).column === work, "neither card changes before Apply");
await page.locator("#bulkd").getByRole("button", { name: /^Apply/ }).click();
await page.waitForSelector("#bulkd h2:has-text('refused')");
check((await get(a)).column === "done", "the closable card closed");
check((await get(c)).column === work && (await page.locator("#bulkd li.no").count()) === 1, "the refused card is reported and left alone");
await page.locator("#bulkd").getByRole("button", { name: "Close" }).click();
check((await bar.locator(".bn").textContent()) === "1 card selected" && (await tile("c").locator(".pk").isChecked()), "only the refused card stays selected");
check(errors.length === 0, "no page errors: " + errors.join("; "));
await browser.close();
process.exit(failures.length ? 1 : 0);
