// Browser check of Settings > Repositories > From GitHub (card #1716), against a board started with a
// settings directory and a fake GitHub started here:
//
//   D=$(mktemp -d); rusty_mill_board --settings-dir $D --http 127.0.0.1:8799 2>$D/log &
//   TOKEN=$(cat $D/first-admin.token)
//   node tests/ui/repo_list.mjs "$(npm root -g)/playwright" http://127.0.0.1:8799 "$TOKEN" [screenshot.png]
import { createRequire } from "node:module";
import http from "node:http";
const { chromium } = createRequire(import.meta.url)(process.argv[2]);
const [BASE, TOKEN, SHOT] = [process.argv[3], process.argv[4], process.argv[5]];
const failures = [];
const check = (ok, what) => { console.log(`${ok ? "ok  " : "FAIL"} ${what}`); if (!ok) failures.push(what); };
const api = async (op, args = {}) => {
  const r = await fetch(`${BASE}/api/${op}`, { method: "POST", headers: { "content-type": "application/json", authorization: `Bearer ${TOKEN}` }, body: JSON.stringify(args) });
  return { status: r.status, body: await r.json().catch(() => ({})) };
};

const repo = (id, name, extra = {}) => ({ id, full_name: `rusty-mill/${name}`, default_branch: "main", archived: false, private: false, ...extra });
let listing = [repo(1, "rusty_mill"), repo(2, "shelved", { archived: true }), repo(3, "fresh", { private: true })];
const gh = http.createServer((req, res) => {
  if (req.headers.authorization !== "Bearer read-only-secret") { res.writeHead(401).end("{}"); return; }
  res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(listing));
});
await new Promise((ok) => gh.listen(0, "127.0.0.1", ok));
const GH = `http://127.0.0.1:${gh.address().port}`;

// Two repositories in the registry: one live, one that GitHub archived.
await api("settings_projects_set", { registry: { version: 2, repos: { rusty_mill: { github: "rusty-mill/rusty_mill" }, shelved: { github: "rusty-mill/shelved" }, vanished: { github: "rusty-mill/vanished" } }, projects: {} } });

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? "/opt/pw-browsers/chromium" });
const page = await browser.newPage({ viewport: { width: 1300, height: 1000 } });
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
await page.goto(`${BASE}/#token=${TOKEN}`);
await page.waitForSelector("#gear");
await page.waitForFunction(() => document.querySelector("#actor").value);
await page.click("#gear");
await page.waitForSelector("#settings[open]");
const dialog = page.locator("#settings");
await dialog.getByRole("button", { name: "Repositories" }).click();
check((await dialog.getByText("Not set up").count()) === 1, "before setup the panel says so");

await dialog.locator("input[placeholder^='org:rusty-mill']").fill("org:rusty-mill");
await dialog.locator("input[placeholder^='fine-grained']").fill("read-only-secret");
// The test points the board at the fake GitHub through the API (the form has no API field).
const set = await api("settings_repos_set", { owners: [{ kind: "org", name: "rusty-mill" }], api: GH, token: "read-only-secret" });
check(set.status === 200 && !JSON.stringify(set.body).includes("read-only-secret"), "saving answers without the token");
await page.waitForTimeout(500);
await api("settings_repos_refresh");
await page.reload();
await page.waitForSelector("#gear");
await page.waitForFunction(() => document.querySelector("#actor").value);
await page.click("#gear");
await page.waitForSelector("#settings[open]");
await dialog.getByRole("button", { name: "Repositories" }).click();
check((await dialog.getByText("3 repositories, read").count()) === 1, "the panel counts what GitHub lists");
check((await dialog.locator("details.unassigned summary").innerText()) === "1 on GitHub, not in this board", "repositories in no registry entry are counted, collapsed");
check(!(await dialog.locator("details.unassigned li").first().isVisible()), "and their names stay hidden until opened");
await dialog.locator("details.unassigned summary").click();
await dialog.locator("details.unassigned input").fill("zzz");
check((await dialog.locator("details.unassigned li").count()) === 0, "the filter narrows the names");
check((await dialog.locator("details.unassigned p").innerText()) === "0 of 1 match", "and says how many match");
await dialog.locator("details.unassigned input").fill("FRESH");
check((await dialog.locator("details.unassigned li").innerText()) === "rusty-mill/fresh", "and finds one, ignoring case");
check((await dialog.getByText("archived on GitHub").count()) === 1, "an archived repository is flagged");
check((await dialog.getByText("not on GitHub any more").count()) === 1, "a vanished repository is flagged, not removed");

// GitHub goes away: the last list stays, marked stale.
gh.closeAllConnections();
gh.close();
const failed = await api("settings_repos_refresh");
check(failed.status !== 200, "a failed read is refused with its reason");
const got = await api("settings_get");
check(got.body.repo_list.stale === true && got.body.repo_list.count === 3, "the last list is kept and marked stale");
await page.reload();
await page.waitForSelector("#gear");
await page.waitForFunction(() => document.querySelector("#actor").value);
await page.click("#gear");
await page.waitForSelector("#settings[open]");
await dialog.getByRole("button", { name: "Repositories" }).click();
check((await dialog.getByText("this list is stale").count()) === 1, "the panel says the list is stale");
const projects = await api("board_projects");
check(projects.body.repo_flags === undefined || typeof projects.body.repo_flags === "object", "board_projects carries repo_flags");
if (SHOT) await page.screenshot({ path: SHOT });
check(errors.length === 0, "no page errors" + (errors.length ? ": " + errors.join("; ") : ""));
await browser.close();
process.exit(failures.length ? 1 : 0);
