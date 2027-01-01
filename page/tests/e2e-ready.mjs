// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// "Ready check" in the browser (e2e.mjs, the scene "ready"): with two real engines the answer names
// both and what nobody looked at, a change that waits and an engine that goes each stand against it, and
// it is never plain "Ready" while anything is not checked.
import { newSendPlan, routePlan, sendsOf } from "../page.mjs";
import { pageOf } from "./e2e-take.mjs";

export async function readyCheck(browser, t) {
  const { ok, until, startEngine, checker, freePort, PAGE, SHOTS, screenshot, settled } = t;
  const web = await freePort();
  const allow = ["--page", PAGE, "--allow-page", `http://127.0.0.1:${web}`];
  const A = await startEngine("RA", allow, web, { name: "Console" });
  const B = await startEngine("RB", allow, await freePort(), { name: "Stagebox A" });
  const [ca, cb] = [await checker(A), await checker(B)];
  for (const op of newSendPlan(cb, "Stage", [1, 2]).ops) await cb.call(op.method, op.args);
  await until("the send", () => sendsOf(cb.snapshot()).length === 1);
  const page = pageOf(browser, t, `http://127.0.0.1:${web}/?engine=${encodeURIComponent(B.ws)}`);
  const panel = () => browser.evaluate(`(() => { const n = document.getElementById('trace'); return n.hidden ? '' : n.innerText.replace(/\\s+/g, ' '); })()`);
  const shows = async (re, what, ms) => ok(await until(what, async () => re.test(await panel()), ms).catch(() => false), `ready: ${what} (${JSON.stringify(await panel())})`);
  await page.open(2);
  await t.pressOn(browser, "#ready-go");
  await shows(/SEEN Console, Stagebox A/, "both devices are named as seen");
  await shows(/NOT CHECKED \d+ [^]*IGMP querier: [^]*?Console, Stagebox A/, "what both did not look at is one line of both");
  await shows(/No device list: open the set in Sets/, "with no set there is nothing to compare with");
  await shows(/NOT SEEN Dante receivers, receivers of other makers, loudspeakers/, "what cannot be seen is named");
  // Every answer the panel gives from here on is looked at: none is plain "Ready".
  await browser.evaluate(`window.__said = new Set(); new MutationObserver(() => { const p = document.querySelector('#trace-body p'); if (p) window.__said.add(p.textContent); }).observe(document.getElementById('trace-body'), { childList: true })`);
  // A route whose stream is there; then one engine stops.
  const route = { name: "Stage", channel: 1, output: 1 };
  await until("Stage known", () => !routePlan(ca.snapshot(), route, true).error);
  for (const op of routePlan(ca.snapshot(), route, true).ops) await ca.call(op.method, op.args);
  await settled(browser);
  await shows(/^Ready check CLOSE (Not ready: \d+ things?|Ready, \d+ things? not checked)/, "the answer stands first", 30000);
  // With the route played for a while, as good as it gets on this computer.
  await until("the packets counted", async () => !/not counted yet/.test(await panel()), 40000).catch(() => {});
  console.log(`     ready: ${JSON.stringify(await panel())}`);
  if (SHOTS) await screenshot(browser, `${SHOTS}/ready.png`);
  B.child.kill("SIGKILL");
  await shows(/^Ready check CLOSE Not ready: [^]*FAULTS 1 Not reachable Stagebox A/, "an engine that is gone stands against it", 60000);
  if (SHOTS) await screenshot(browser, `${SHOTS}/not-ready.png`);
  const said = await browser.evaluate(`[...window.__said]`);
  ok(said.length > 0 && said.every((s) => !/^Ready:/.test(s)), `ready: never plain "Ready" (${JSON.stringify(said)})`);
  await t.pressOn(browser, "#trace-close");
  ok((await panel()) === "", "ready: Close closes it");
  ok(browser.errors.length === 0, `ready: no script errors${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  ca.close();
  cb.close();
}
