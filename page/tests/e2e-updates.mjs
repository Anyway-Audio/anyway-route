// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Is there a newer version? (e2e.mjs, the scene "updates"): with two real engines, one of which keeps an
// answer from before, the page says it, the order of updating, and turns the question off. No engine asks
// the site: these are no released programs.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pageOf } from "./e2e-take.mjs";

export async function versionsKnown(browser, t) {
  const { ok, until, startEngine, freePort, temp, PAGE, SHOTS, screenshot } = t;
  const web = await freePort();
  const allow = ["--page", PAGE, "--allow-page", `http://127.0.0.1:${web}`];
  mkdirSync(join(temp, "UA"), { recursive: true });
  const file = join(temp, "UA", "versions");
  const day = Math.floor(Date.now() / 86_400_000);
  const at = Math.floor(Date.now() / 1000);
  writeFileSync(file, `format = 1\nlook = true\nchanges = 0\nasked = ${at}\nheard = ${at}\n\n[newest]\nversion = "9.9.9"\nday = ${day}\nby = "${"0b".repeat(16)}"\n`);
  const A = await startEngine("UA", allow, web, { name: "Studio A" });
  const B = await startEngine("UB", [...allow, "--no-version-check"], await freePort(), { name: "Rack Pi" });
  const page = pageOf(browser, t, `http://127.0.0.1:${web}/?engine=${encodeURIComponent(B.ws)}`);
  const textOf = (id) => browser.evaluate(`(() => { const n = document.getElementById(${JSON.stringify(id)}); return !n || n.hidden || !n.checkVisibility() ? '' : n.innerText.replace(/\\s+/g, ' ').trim(); })()`);
  const shows = async (id, re, what, ms) => ok(await until(what, async () => re.test(await textOf(id)), ms).catch(() => false), `updates: ${what} (${JSON.stringify(await textOf(id))})`);
  await page.open(2);
  await shows("newer", /^9\.9\.9 is out\. This system runs \S+\. SHOW HIDE$/i, "the newer version is said", 20000);
  await browser.evaluate(`document.querySelector('#settings summary').click()`);
  await shows("settings", /Look for new versions One computer asks anyway\.audio once a day\. It sends nothing about you\. Nothing is installed\. Newest: 9\.9\.9\. Asked today\./, "Settings says what is asked, and the answer");
  await shows("settings", /Rack Pi never asks: set on the computer\./, "and which computer never asks");
  if (SHOTS) {
    await browser.evaluate(`document.getElementById('settings').scrollIntoView({ block: 'center' })`);
    await screenshot(browser, `${SHOTS}/settings.png`);
  }
  await t.pressOn(browser, "#newer-show");
  await shows("link-panel", /Update order: one at a time, the next once this one is Live again\.[^]*Rack Pi · [^]*Studio A · /, "Show gives the order: the page's own computer last");
  if (SHOTS) await screenshot(browser, `${SHOTS}/update-order.png`);
  await browser.evaluate(`document.getElementById('link-sign')?.click(); document.getElementById('newer-hide').click()`);
  ok((await textOf("newer")) === "", "updates: Hide takes the line away");
  ok(await browser.evaluate(`document.getElementById('look').disabled`), "updates: locked, the switch takes no press");
  await t.lockTo(browser, "direct");
  await until("the switch free", () => browser.evaluate(`!document.getElementById('look').disabled`), 5000);
  await browser.evaluate(`document.getElementById('look').click()`);
  await until("the engine keeps the switch", () => /^look = false$/m.test(readFileSync(file, "utf8")), 10000);
  await shows("settings", /Look for new versions One computer asks [^]*Nothing is installed\.$/, "off, only what it would do stands there");
  ok(await browser.evaluate(`!document.getElementById('look').checked`), "updates: the switch is off");
  ok(browser.errors.length === 0, `updates: no script errors${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  A.child.kill();
  B.child.kill();
}
