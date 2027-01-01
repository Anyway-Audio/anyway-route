// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Join two networks, in the browser and on two cables of its own (e2e.mjs's network namespace): Rack Pi
// has a port in each; Booth is in Arena with it, Choir desk in Theatre, whose clock is the better one.

import { execFileSync } from "node:child_process";
import { cpSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { routePlan, subscriptionsOf } from "../page.mjs";
import { cable, HERE } from "./e2e-lines.mjs";

const [RACK, BOOTH] = [11, 12].map((n) => HERE.replace(/\d+$/, n));
const [THERE, CHOIR] = ["198.51.100.11", "198.51.100.21"];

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
  await shows(/AT .*198\.51\.100\.0\/24 PORT eth1 198\.51\.100\.11 LOOK AT THIS NETWORK/i, "the other port is offered");
  await shot("ports");
  await press("Look at this network");
  await shows(/THE OTHER NETWORK NAME SUBNET 198\.51\.100\.0\/24/i, "both networks are beside each other");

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
  await shows(/STREAMS IN THEATRE.*STREAM Choir desk 198\.51\.100\.21/i, "its stream is listed", 60000);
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
  await shot("matrix");
  ok(!(await browser.evaluate(`document.body.innerText`)).includes(CHOIR), "networks: no device of Theatre is among Arena's");

  // The cable to Theatre is out.
  execFileSync("nsenter", ["-t", String(choir.child.pid), "-n", "ip", "link", "set", "eth0", "down"]);
  await browser.evaluate(`document.getElementById('sets-go').click()`);
  await press("Join two networks");
  await shows(/THEATRE No cable/i, "a pulled cable is said", 30000);
  await shot("no-cable");
  await press("End join");
  await shows(/go silent\. Theatre finds a clock of its own again\./, "the end is asked about");
  await press("End join");
  await shows(/LOOK AT THIS NETWORK|is in one network/i, "they are no longer joined");
}
