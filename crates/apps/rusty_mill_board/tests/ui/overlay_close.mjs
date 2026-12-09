// Browser check of overlay closing: backdrop click, click inside, Escape, Close control, unsaved edits,
// selection drag, focus return, the unsaved-edits toast above the dialog, no dead Tab stops on cards.
//
//   rusty_mill_board --http 127.0.0.1:8799 &           # open board, loopback
//   node tests/ui/overlay_close.mjs "$(npm root -g)/playwright" http://127.0.0.1:8799
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)(process.argv[2]);
const BASE = process.argv[3] ?? "http://127.0.0.1:8799";
const api = async (op, args = {}) => {
  const r = await fetch(`${BASE}/api/${op}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ actor: "other", role: "human", ...args }) });
  const j = await r.json(); if (!r.ok) throw new Error(`${op}: ${j.error}`); return j;
};
const failures = [];
const check = (ok, what) => { console.log(`${ok ? "ok  " : "FAIL"} ${what}`); if (!ok) failures.push(what); };
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? "/opt/pw-browsers/chromium" });
await api("card_add", { title: "Overlay card", body: "x".repeat(300) });
for (const [w, h] of [[1300, 800], [390, 700]]) {
  const page = await browser.newPage({ viewport: { width: w, height: h } });
  const errors = []; page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto(BASE); await page.waitForSelector(".card"); await page.fill("#actor", "tester");
  const card = page.locator(".card", { hasText: "Overlay card" }).first(), dlg = page.locator("#dlg");
  const open = async () => { await card.click(); await dlg.waitFor(); };
  const isOpen = () => dlg.evaluate((d) => d.open);
  const outside = () => page.mouse.click(2, 2);
  const tag = `@${w}`;
  await open(); await dlg.locator("textarea").first().click();
  check(await isOpen(), `click inside keeps it open ${tag}`);
  await outside(); check(!(await isOpen()), `backdrop click closes ${tag}`);
  check(await page.evaluate(() => document.activeElement?.classList.contains("card")), `focus returns to the card ${tag}`);
  await open(); await page.keyboard.press("Escape"); check(!(await isOpen()), `Escape closes ${tag}`);
  await open(); await dlg.evaluate((d) => (d.scrollTop = d.scrollHeight));
  const x = dlg.getByRole("button", { name: "close card", exact: true });
  check(await x.isVisible() && (await x.boundingBox()).y < 200, `Close control visible when scrolled ${tag}`);
  await x.click(); check(!(await isOpen()), `Close control closes ${tag}`);
  await open(); await dlg.locator("input").first().fill("edited title"); await outside();
  check(await isOpen(), `unsaved edit: backdrop click keeps it open ${tag}`);
  // The "Unsaved edits" toast must be seen: on top of the modal dialog, not behind its backdrop.
  const toast = page.locator("#toast");
  check(await toast.isVisible() && (await toast.textContent()).includes("Unsaved edits"), `unsaved-edits toast shown ${tag}`);
  check(await toast.evaluate((t) => { const r = t.getBoundingClientRect(); const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return t.contains(hit); }), `toast is on top of the dialog ${tag}`);
  check((await dlg.locator("input").first().inputValue()) === "edited title", `unsaved text kept ${tag}`);
  await page.keyboard.press("Escape");
  await open(); const ta = dlg.locator("textarea").first(), b = await ta.boundingBox();
  await page.mouse.move(b.x + 20, b.y + 10); await page.mouse.down(); await page.mouse.move(2, 2); await page.mouse.up();
  check(await isOpen(), `selection drag ending outside keeps it open ${tag}`);
  // Cards take focus back but are not dead Tab stops: Tab from the search box never lands on one.
  await page.keyboard.press("Escape");
  check(await page.evaluate(() => [...document.querySelectorAll(".card")].every((c) => c.tabIndex < 0)), `cards are not Tab stops ${tag}`);
  // Full-screen settings: a toast is above it, and survives the sheet redrawing; it leaves with the sheet.
  const onTop = () => toast.evaluate((t) => { const r = t.getBoundingClientRect(); return t.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); });
  await page.locator("#gear").click(); await page.locator("#settings").waitFor();
  await page.evaluate(() => toast("settings probe"));
  check(await toast.isVisible() && await onTop(), `toast is on top of settings ${tag}`);
  await page.evaluate(() => drawSettings());
  check(await toast.isVisible() && await onTop(), `toast survives a settings redraw ${tag}`);
  await page.keyboard.press("Escape");
  check(!(await page.locator("#settings").evaluate((d) => d.open)) && await toast.isVisible() && await onTop(), `toast stays visible after settings closes ${tag}`);
  check(errors.length === 0, `no page errors ${tag} ${errors.join(";")}`);
  await page.close();
}
await browser.close();
if (failures.length) { console.error(`${failures.length} failed`); process.exit(1); }
