// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// "Report" (e2e.mjs, the scene "report"): two real engines give their blanked reports to the page, which makes
// one file of them, with one code for one device, shows it, and saves it; an engine that stopped is named.
import { newSendPlan, routePlan, sendsOf } from "../page.mjs";
import { pageOf } from "./e2e-take.mjs";

export async function oneReport(browser, t) {
  const { ok, until, startEngine, checker, freePort, PAGE, SHOTS, screenshot, settled } = t;
  const web = await freePort();
  const allow = ["--page", PAGE, "--allow-page", `http://127.0.0.1:${web}`];
  const A = await startEngine("PA", allow, web, { name: "Quentin FOH" });
  const B = await startEngine("PB", [...allow, "--profile", "small"], await freePort(), { name: "Xanadu Stagebox" });
  const C = await startEngine("PC", allow, await freePort(), { name: "Zebra Spare" });
  const [ca, cb] = [await checker(A), await checker(B)];
  for (const op of newSendPlan(cb, "Wanda Mix", [1, 2]).ops) await cb.call(op.method, op.args);
  await until("the send", () => sendsOf(cb.snapshot()).length === 1);
  const route = { name: "Wanda Mix", channel: 1, output: 1 };
  await until("the stream known", () => !routePlan(ca.snapshot(), route, true).error);
  for (const op of routePlan(ca.snapshot(), route, true).ops) await ca.call(op.method, op.args);

  const engines = [B, C].map((e) => `engine=${encodeURIComponent(e.ws)}`).join("&");
  const page = pageOf(browser, t, `http://127.0.0.1:${web}/?${engines}`);
  await page.open(3);
  C.child.kill("SIGKILL");
  await browser.evaluate(`(() => {
    window.__blobs = new Map();
    window.__saved = [];
    const make = URL.createObjectURL;
    URL.createObjectURL = (b) => { const u = make.call(URL, b); window.__blobs.set(u, b); return u; };
    HTMLAnchorElement.prototype.click = function () { window.__saved.push([this.download, window.__blobs.get(this.href)]); };
    location.hash = '#alerts';
  })()`);
  const panel = () => browser.evaluate(`[...document.querySelectorAll('#trace, #sheet')].filter((n) => n.checkVisibility()).map((n) => n.innerText.replace(/\\s+/g, ' ')).join('')`);
  const shows = async (re, what, ms) => ok(await until(what, async () => re.test(await panel()), ms).catch(() => false), `report: ${what} (${JSON.stringify((await panel()).slice(0, 600))})`);
  const press = async (words) => {
    await settled(browser);
    await until(`the button ${words}`, () => browser.evaluate(`(() => { const b = [...document.querySelectorAll('#trace button, #sheet button')].find((b) => b.textContent === ${JSON.stringify(words)} && !b.disabled && b.checkVisibility()); if (b) b.click(); return Boolean(b); })()`));
  };
  await until("the button Report", () => browser.evaluate(`document.getElementById('report-go').checkVisibility()`));
  if (SHOTS) await screenshot(browser, `${SHOTS}/report-alerts.png`);
  await t.pressOn(browser, "#report-go");
  await shows(/Quentin FOH[^]*Xanadu Stagebox[^]*Zebra Spare/, "the engines are listed");
  await shows(/Zebra Spare[^]*?does not answer/, "the one that stopped is marked", 30000);
  if (SHOTS) await screenshot(browser, `${SHOTS}/report-choose.png`);
  await press("Make report");
  await shows(/NO REPORT FROM Zebra Spare 127.0.0.1 · does not answer[^]*Save report/i, "one press makes it, and says who gave none", 30000);
  await browser.evaluate(`document.querySelector('details.report summary').click()`);
  await until("the first part shown", () => browser.evaluate(`[...document.querySelectorAll('details.report pre')].some((p) => p.textContent.includes('== Patch'))`));
  if (SHOTS) await screenshot(browser, `${SHOTS}/report-shown.png`);
  await press("Save report");
  await press("Save code list");
  const saved = await browser.evaluate(`Promise.all(window.__saved.map(async ([name, b]) => [name, await b.text()]))`);
  const [[name, text], [listName, list]] = saved;
  ok(/^anyway-route-report-\d{14}\.txt$/.test(name) && listName === name.replace(".txt", "-names-KEEP-PRIVATE.txt"), `report: the files' names (${name}, ${listName})`);
  const parts = text.split("\n######## ");
  ok(parts.length === 3 && parts.slice(1).every((p) => /== State\nclock: [^]*== Computer\n[^]*== Patch\n[^]*== Log, the newest entries\n\d/.test(p)), `report: each part has the state, the computer, the patch and the log (${parts.length})`);
  const secrets = ["Quentin", "Xanadu", "Zebra", "Wanda", "PA/patch"].filter((w) => text.includes(w));
  ok(secrets.length === 0, `report: no name is in the file (${secrets.join(", ")})`);
  const code = (of) => list.split("\n").find((l) => l.endsWith(`  ${of}`))?.split("  ")[0];
  const mix = code("Wanda Mix");
  const both = mix && parts.slice(1).every((p) => new RegExp(`\\b${mix}\\b`).test(p));
  ok(both, `report: the stream has one code in both engines' parts (${mix})`);
  ok(new RegExp(`\\n${code("Zebra Spare")} at \\S+: no report: does not answer\\n`).test(text), "report: the engine without a report is named in the file by its code");
  ok(/^Never send this file/.test(list), "report: the code list says that it is private");
  ok(browser.errors.length === 0, `report: no script errors${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  ca.close();
  cb.close();
}
