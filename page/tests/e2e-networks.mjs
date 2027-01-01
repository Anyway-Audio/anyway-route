// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Join two networks, in the browser and on two cables of its own (e2e.mjs's network namespace): Rack Pi
// has a port in each; Booth is in Arena with it, Choir desk in Theatre, whose clock is the better one.

import { execFileSync } from "node:child_process";
import { cpSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { CLOCK_ROLE, routePlan, subscriptionsOf } from "../page.mjs";
import { cable, HERE } from "./e2e-lines.mjs";

const [RACK, BOOTH] = [11, 12].map((n) => HERE.replace(/\d+$/, n));
// A private subnet: the engines let in no page from any other.
const [THERE, CHOIR] = [11, 21].map((n) => HERE.replace(/\d+\.\d+$/, `1.${n}`));

/** The clock role of an engine, set as the page sets it. */
const role = (p, priority1) => p.setClockSettings(p.clock.domain, priority1, p.clock.settings.priority2, p.clock.settings.neverLead);

export async function joinNetworks(browser, t) {
  const { ok, until, startEngine, checker, freePort, viewport, lockTo, screenshot, settled, PAGE, SHOTS, temp } = t;
  const ip = (...a) => execFileSync("ip", a);
  cable([RACK], temp);
  ip("link", "add", "eth1", "type", "veth", "peer", "name", "e2e2");
  ip("addr", "add", `${THERE}/24`, "dev", "eth1");
  ip("link", "set", "eth1", "up");
  cpSync(join(temp, "net", "eth0"), join(temp, "net", "eth1"), { recursive: true, verbatimSymlinks: true });
  const web = await freePort(RACK);
  const more = ["--domain", "43", "--card", "null", "--allow-page", `http://${RACK}:${web}`];
  const rack = await startEngine("JR", ["--page", PAGE, ...more], web, { name: "Rack Pi", at: RACK });
  const booth = await startEngine("JB", more, 8080, { name: "Booth", at: BOOTH, host: "booth" });
  const choir = await startEngine("JC", more, 8080, { name: "Choir desk", at: CHOIR, host: "choir", wire: "e2e2" });
  const cb = await checker(booth);
  const at = ["Version Check", "Networks Order", "Networks"].map((r) => cb.findRole(r));
  ok(at[1] === at[0] + 3 && at[2] === at[0] + 4, `networks: the two objects are where docs/aes70.md has them (${at})`);
  ok(choir.child.exitCode === null, "networks: three computers run, in two networks");

  await viewport(browser, false);
  await browser.navigate(`http://${RACK}:${web}/`);
  const panel = () => browser.evaluate(`(() => { const n = document.getElementById('trace'); return n.hidden ? '' : n.innerText.replace(/\\s+/g, ' '); })()`);
  const shows = async (re, what, ms = 30000) => ok(await until(what, async () => re.test(await panel()), ms).catch(() => false), `networks: ${what} (${JSON.stringify((await panel()).slice(0, 900))})`);
  const button = (words) => `[...document.querySelectorAll('#trace button')].find((b) => b.textContent === ${JSON.stringify(words)} && !b.disabled)`;
  const press = async (words, ms = 20000) => {
    await settled(browser);
    const done = await until(`the button ${words}`, () => browser.evaluate(`(() => { const b = ${button(words)}; if (b) b.click(); return Boolean(b); })()`), ms).catch(() => false);
    ok(done, `networks: ${words} is pressed`);
  };
  const type = (label, words) =>
    browser.evaluate(`(() => { const i = document.querySelector('#trace input[aria-label=${JSON.stringify(label)}]'); i.value = ${JSON.stringify(words)}; i.dispatchEvent(new Event('input')); })()`);
  const shot = async (name) => SHOTS && (await settled(browser), await screenshot(browser, join(SHOTS, `networks-${name}.png`)));
  await until("the page reads both", () => browser.evaluate(`document.querySelectorAll('#matrix th.device').length >= 2`), 40000);
  await lockTo(browser, "direct");
  await browser.evaluate(`document.getElementById('sets-go').click()`);
  await press("Join two networks");
  await shows(/AT .*10\.0\.1\.0\/24 PORT eth1 10\.0\.1\.11 LOOK AT THIS NETWORK/i, "the other port is offered");
  await shot("ports");
  await press("Look at this network");
  await shows(/THE OTHER NETWORK NAME SUBNET 10\.0\.1\.0\/24/i, "both networks are beside each other");

  // Which of the two clocks is the better one is in their identities: made the primary one where it is asked.
  await until("the look is done", () => browser.evaluate(`Boolean(${button("Join")} || ${button("Make Booth the primary clock")} || ${button("Make Rack Pi the primary clock")})`), 40000);
  const needs = /would win against/.test(await panel());
  if (needs) {
    await shot("clock");
    await browser.evaluate(`[...document.querySelectorAll('#trace button')].find((b) => /^Make .* the primary clock$/.test(b.textContent)).click()`);
  }
  await until("it can be joined", () => browser.evaluate(`Boolean(${button("Join")})`), 60000);
  await press("Join");
  await shows(/A network needs a name/, "without names it is refused");
  await type("This network: name", "Arena");
  await type("The other network: name", "Theatre");
  await sleep(2500);
  ok((await browser.evaluate(`document.querySelector('#trace input[aria-label="The other network: name"]').value`)) === "Theatre", "networks: a typed name stays while the facts are read anew");
  ok(!/A network needs a name/.test(await panel()), "networks: with the names typed the refusal is gone");
  await shot("question");
  await viewport(browser, true);
  await shot("question-phone");
  await viewport(browser, false);
  await press("Join");
  await shows(/THEATRE Time of (Rack Pi|Booth, through Rack Pi)/i, "Theatre has Arena's time", 90000);
  await shows(/STREAMS IN THEATRE.*STREAM Choir desk 10\.0\.1\.21/i, "its stream is listed", 60000);
  await press("Bring over");
  await shows(/BROUGHT OVER TO ARENA STREAM Choir desk \(Theatre\) Playing, 8 ms later/i, "it is brought over and plays", 60000);
  await shot("joined");

  // In Arena it is a stream like any other.
  const stream = { name: "Choir desk (Theatre)", channel: 1, output: 1 };
  await until("Booth knows it", () => !routePlan(cb.snapshot(), stream, true).error, 40000);
  for (const op of routePlan(cb.snapshot(), stream, true).ops) await cb.call(op.method, op.args);
  const plays = await until("Booth plays it", () => {
    const s = subscriptionsOf(cb.snapshot()).find((x) => x.name === stream.name);
    return s && cb.states?.find((x) => x.id === s.id)?.fine === 3;
  }, 40000).catch(() => false);
  ok(plays, `networks: Booth plays Theatre's stream (${JSON.stringify(cb.states)})`);
  await browser.evaluate(`document.getElementById('trace-close').click()`);

  // The matrix: under Theatre and the device there, not under Rack Pi's address.
  const rows = () => browser.evaluate(`[...document.querySelectorAll('#matrix tbody tr')].map((tr) => tr.className.split(' ')[0] + ' ' + tr.querySelector('th').innerText.replace(/\\s+/g, ' ').trim())`);
  const grid = async (re, what, ms = 30000) => ok(await until(what, async () => re.test((await rows()).join("\n")), ms).catch(() => false), `networks: ${what} (${JSON.stringify(await rows())})`);
  await grid(/^loc . Arena 2 devices$/m, "home stands under its name");
  await grid(/^loc . Theatre \d+ devices? · time from (Rack Pi|Booth)(, within \d+ ms)?\ndevice . Choir desk\ngroup . Choir desk ?2 ch ?\+8 ms\nchannel /m, "what came over stands under Theatre and its device");
  const shown = (await rows()).join("\n");
  ok(!shown.includes(RACK) && !shown.includes("(Theatre)"), "networks: nothing stands under the address of the computer that joins");
  ok(await browser.evaluate(`document.getElementById('over-key').getClientRects().length > 0`), "networks: +8 ms is in the key");
  const tabs = () => browser.evaluate(`[...document.querySelectorAll('#tabs a')].map((a) => a.textContent)`);
  ok(/^Matrix,Tree,Clocks,Networks,Alerts\d*$/.test((await tabs()).join()), `networks: the tab is there (${await tabs()})`);
  await shot("matrix");
  const cell = `document.querySelector('#matrix button.x[aria-pressed="true"]')`;
  ok(await browser.evaluate(`${cell}.closest('tr').querySelector('th').dataset.row.includes('(Theatre)')`), "networks: the route is on the row of what came over");

  // Its trace: the step between the networks. Locked, a tap on a route opens it.
  await lockTo(browser, "locked");
  await browser.evaluate(`${cell}.click()`);
  await shows(/SEND Choir desk · channel 1.* OVER Rack Pi · Theatre to Arena \+8 ms ENDS RECEIVE Booth/i, "its trace goes over Rack Pi");
  await shot("trace");
  await browser.evaluate(`document.getElementById('trace-close').click()`);
  await viewport(browser, true);
  await shot("matrix-phone");
  ok(await browser.evaluate(`document.documentElement.scrollWidth <= innerWidth`), "networks: five tabs fit on a phone");

  // The tab holds the screen.
  const tab = (name) => browser.evaluate(`[...document.querySelectorAll('#tabs a')].find((a) => a.textContent.startsWith('${name}')).click()`);
  const view = () => browser.evaluate(`document.getElementById('networks-body').innerText.replace(/\\s+/g, ' ')`);
  const says = async (re, what, ms = 30000) => ok(await until(what, async () => re.test(await view()), ms).catch(() => false), `networks: ${what} (${JSON.stringify((await view()).slice(0, 900))})`);
  await tab("Networks");
  await says(/ARENA Clock .* THEATRE Time of .* BROUGHT OVER TO ARENA|Brought over to Arena/i, "the tab has the join");
  await says(/Choir desk \(Theatre\) Playing, 8 ms later Choir desk · 10\.0\.1\.21 · 2 ch · 239\.[\d.]+:5004 Plays: Booth 1/, "a stream says whose it is and what plays it");
  await shot("tab-phone");
  await viewport(browser, false);
  await shot("tab");
  await lockTo(browser, "direct");

  const alerts = () => browser.evaluate(`[...document.querySelectorAll('#alerts .alert')].map((a) => a.innerText.replace(/\\s+/g, ' '))`);
  const alert = async (re, what, ms = 30000) => ok(await until(what, async () => (await alerts()).some((a) => re.test(a)), ms).catch(() => false), `networks: ${what} (${JSON.stringify(await alerts())})`);
  const noAlert = async (re, what, ms) => ok(await until(what, async () => !(await alerts()).some((a) => re.test(a)), ms).catch(() => false), `networks: ${what} (${JSON.stringify(await alerts())})`);
  const opens = async (re) => {
    await settled(browser);
    await browser.evaluate(`[...document.querySelectorAll('#alerts a[data-alert]')].find((a) => ${re}.test(a.textContent)).click()`);
    ok(await until("the tab", () => browser.evaluate(`location.hash === '#networks' && !document.getElementById('view-networks').hidden`), 5000).catch(() => false), "networks: the alert leads to the join");
  };

  // The cable to Theatre is out.
  const link = (to) => execFileSync("nsenter", ["-t", String(choir.child.pid), "-n", "ip", "link", "set", "eth0", to]);
  const CABLE = /no cable to the joined network: Theatre, port eth1, 10\.0\.1\.11\. Sound from Theatre is silent/;
  link("down");
  await says(/THEATRE No cable.* SINCE \d\d:\d\d/i, "a pulled cable is said");
  await says(/Silent: Booth 1/, "what is silent is named");
  await says(/TO DO Plug in the cable: Rack Pi, eth1/i, "what to do is said");
  await shot("no-cable");
  await tab("Alerts");
  await alert(CABLE, "a pulled cable is an alert");
  await shot("no-cable-alert");
  await opens(CABLE);
  await tab("Matrix");
  await grid(/^loc . Theatre no cable since \d\d:\d\d$/m, "it is said at Theatre in the matrix");
  ok(await until("the fault in the line", () => browser.evaluate(`/^Theatre: no cable since/.test(document.getElementById('status').textContent)`), 15000).catch(() => false), "networks: it is said in the line");
  ok((await tabs()).includes("Networks"), "networks: the tab stays while the join is broken");
  await shot("no-cable-matrix");
  await viewport(browser, true);
  await shot("no-cable-phone");
  await browser.dark?.(true);
  await shot("no-cable-phone-dark");
  await viewport(browser, false);
  await shot("no-cable-dark");
  await browser.dark?.(false);
  link("up");
  await tab("Alerts");
  await noAlert(CABLE, "the cable back, its alert is gone", 30000);
  await tab("Matrix");
  await grid(/^loc . Theatre \d+ devices? · time from/m, "Theatre has the time again", 90000);

  // Another clock leads there.
  const cc = await checker(choir);
  const CLOCK = /another clock leads in the joined network: Theatre, .* leads\. Sound from Theatre is silent/;
  await until("the clock of Choir desk is known", () => cc.clock, 20000);
  await role(cc, CLOCK_ROLE.primary);
  await tab("Alerts");
  await alert(CLOCK, "another clock that leads is an alert", 60000);
  await opens(CLOCK);
  await says(/THEATRE .* leads\. Sound from Theatre is silent/i, "it is said whose clock leads");
  await shot("other-clock");
  await role(cc, CLOCK_ROLE.auto);
  await tab("Alerts");
  await noAlert(CLOCK, "it gives way, and its alert is gone", 90000);

  await tab("Networks");
  await says(/End join/i, "the join can be ended here");
  const inTab = async (words) => {
    await settled(browser);
    await until(words, () => browser.evaluate(`(() => { const b = [...document.querySelectorAll('#networks-body button')].find((b) => b.textContent === '${words}' && !b.disabled); b?.click(); return Boolean(b); })()`), 20000);
  };
  await inTab("End join");
  await says(/go silent\. Theatre finds a clock of its own again\./, "the end is asked about");
  await inTab("End join");
  await says(/LOOK AT THIS NETWORK|is in one network/i, "they are no longer joined");
  await tab("Matrix");
  ok(await until("no tab", async () => !(await tabs()).includes("Networks"), 20000).catch(() => false), "networks: with nothing joined there is no tab");
  ok(!/Arena|Theatre \d/.test((await rows()).join("\n")), "networks: and no group in the matrix");
}
