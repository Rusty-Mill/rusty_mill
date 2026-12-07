// Browser check of the StretchText card view (#765): the card dialog unfolds Title, Summary, Body, Prompt in place.
//
//   rusty_mill_board --http 127.0.0.1:8797 &           # open board, loopback
//   node tests/ui/stretch.mjs "$(npm root -g)/playwright" http://127.0.0.1:8797
//
// Needs Playwright and a Chromium (set CHROMIUM=/path if it is not at /opt/pw-browsers/chromium).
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
const page = await (await browser.newContext({ viewport: { width: 1300, height: 800 } })).newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));

const full = (await api("card_add", { title: "Stretch full", body: "the long description" })).card;
await api("card_update", { id: full.id, prompt: "Build it.", summary: "short summary" });
await api("card_add", { title: "Stretch bare", body: "" });
await page.goto(BASE);
await page.waitForSelector(".card");
await page.fill("#actor", "tester");

await page.locator(".card", { hasText: "Stretch full" }).click();
const dlg = page.locator("#dlg"), st = dlg.locator(".st");
check((await st.getAttribute("data-level")) === "1", "opens at the Summary rung");
check(await st.getByText("short summary").isVisible(), "Summary rung shows the summary");
check(await st.locator("section", { hasText: "the long description" }).evaluate((n) => n.inert && !n.classList.contains("on")), "Body rung is folded");

await st.getByRole("button", { name: "Unfold to Body" }).click();
check(await st.getByText("the long description").isVisible(), "Unfold opens the Body in place");
await st.getByRole("button", { name: "Unfold to Prompt" }).click();
check(await st.getByText("Build it.").isVisible(), "Unfold again opens the Prompt");
await st.getByRole("button", { name: "Title", exact: true }).focus();
await page.keyboard.press("End");
check((await st.getAttribute("data-level")) === "3", "End key goes to the deepest rung");
await page.keyboard.press("Home");
check((await st.getAttribute("data-level")) === "0", "Home key goes to the Title");

check(await dlg.getByLabel("prompt", { exact: true }).isVisible(), "the edit boxes are still there");
await dlg.getByRole("button", { name: "Dismiss" }).click();

await page.locator(".card", { hasText: "Stretch bare" }).click();
await dlg.locator(".st").getByRole("button", { name: "Unfold to Body" }).click();
check(await dlg.locator(".st").getByText("Not here: no description.").isVisible(), "a missing layer says so");

check(errors.length === 0, "no page errors" + (errors.length ? ": " + errors.join("; ") : ""));
await browser.close();
process.exit(failures.length ? 1 : 0);
