// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Replace a computer, in the browser and on a cable of its own (e2e.mjs's network namespace): FOH is
// killed, a spare takes its place with its sends and routes, and the killed one is started again.

import { execFileSync, spawnSync } from "node:child_process";
import dgram from "node:dgram";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { newSendPlan, routePlan, sendsOf, subscriptionsOf } from "../page.mjs";
import { placeState } from "../replace.mjs";
import { cable, HERE } from "./e2e-lines.mjs";

const [BOOTH, FOH, SPARE, SECOND] = [11, 12, 13, 14].map((n) => HERE.replace(/\d+$/, n));
const [PLAYS, SILENT] = [1, 3];

/** A switch: this namespace's own cable goes into it, and one more for each computer plugged in. */
function aSwitch(temp) {
  const ip = (...a) => execFileSync("ip", a);
  // An earlier scene's cable goes (e2e-lines.mjs).
  spawnSync("ip", ["link", "del", "eth0"], { stdio: "ignore" });
  spawnSync("umount", ["/sys/class/net"], { stdio: "ignore" });
  const folder = join(temp, "switch");
  mkdirSync(folder);
  cable([BOOTH], folder);
  ip("link", "add", "sw0", "type", "bridge", "mcast_snooping", "0");
  ip("link", "set", "sw0", "up");
  ip("link", "set", "e2e1", "master", "sw0");
  let n = 1;
  return () => {
    n += 1;
    ip("link", "add", `sw${n}`, "type", "veth", "peer", "name", `e2e${n}`);
    ip("link", "set", `sw${n}`, "master", "sw0", "up");
    return `e2e${n}`;
  };
}

/** Counts the RTP packets to `group` by their sender. */
async function listen(group, port, at) {
  const from = new Map();
  let last = 0;
  let gap = 0;
  const s = dgram.createSocket({ type: "udp4", reuseAddr: true });
  s.on("message", (_, r) => {
    from.set(r.address, (from.get(r.address) ?? 0) + 1);
    const now = performance.now();
    if (last) gap = Math.max(gap, now - last);
    last = now;
  });
  await new Promise((done) => s.bind(port, group, done));
  s.addMembership(group, at);
  return { from, count: (a) => from.get(a) ?? 0, gap: () => gap, fresh: () => ((gap = 0), (last = performance.now())), close: () => s.close() };
}

export async function replaceComputer(browser, t) {
  const { ok, until, startEngine, checker, freePort, viewport, lockTo, screenshot, settled, PAGE, SHOTS, temp } = t;
  const plug = aSwitch(temp);
  const web = await freePort(BOOTH);
  const more = ["--domain", "43", "--allow-page", `http://${BOOTH}:${web}`];
  const run = async (label, name, at, again = false) =>
    at === BOOTH
      ? startEngine(label, ["--page", PAGE, ...more], web, { name, at })
      : startEngine(label, more, 8080, { name, at, again, host: name.toLowerCase(), wire: plug() });
  const booth = await run("RB", "Booth", BOOTH);
  const foh = await run("RF", "FOH", FOH);
  const [cb, cf] = [await checker(booth), await checker(foh)];
  const stateOf = async (p) => placeState(await p.askRoutes(8));
  const heard = (p, out) => subscriptionsOf(p.snapshot()).flatMap((s) => s.map.filter(([, x]) => x.Index === out).map(([ch]) => `${s.name} ${ch}`)).join(" + ") || "off";
  const route = async (p, name, channel, output) => {
    await until(`${name} known`, () => !routePlan(p.snapshot(), { name, channel, output }, true).error, 30000);
    for (const op of routePlan(p.snapshot(), { name, channel, output }, true).ops) await p.call(op.method, op.args);
    await until(`${name} routed`, () => heard(p, output) === `${name} ${channel}`);
  };
  for (const [p, name] of [[cf, "Stage mix"], [cb, "Talkback"]]) {
    for (const op of newSendPlan(p, name, [1, 2]).ops) await p.call(op.method, op.args);
    await until(`the send ${name}`, () => sendsOf(p.snapshot()).some((s) => s.name === name));
  }
  await route(cb, "Stage mix", 1, 1);
  await route(cf, "Talkback", 2, 2);
  // State 3 (playing), and no alert about it.
  const told = (p) => JSON.stringify([p.states, p.alerts]);
  const plays = (p, name) =>
    until(`${name} plays`, () => {
      const s = subscriptionsOf(p.snapshot()).find((x) => x.name === name);
      return s && p.states?.find((x) => x.id === s.id)?.fine === 3;
    }, 25000).then(() => true, () => false);
  ok(await plays(cf, "Talkback"), `replace: FOH plays what it is routed (${told(cf)})`);
  const id = (await stateOf(cf)).id;
  // The others keep a copy of it: read every minute.
  const file = async () => (await fetch(`http://${BOOTH}:${web}/listen/system.anyway`)).json();
  const copy = await until("Booth keeps a copy of FOH", async () => (await file()).devices.find((d) => d.id === id && d.patch.includes("Talkback") && d.patch.includes("Stage mix")), 100000);
  ok(copy.name === "FOH", "replace: with nothing saved by a person, the other computer keeps a copy of FOH");

  const address = await until("the send's address", () => (cf.sendStates ?? []).map((x) => x.destination ?? "").find((x) => x.includes(":")));
  const [group, port] = [address.split(":")[0], Number(address.split(":")[1])];
  const wire = await listen(group, port, BOOTH);
  await until("FOH sends", () => wire.count(FOH) > 100);

  // The page of Booth; the spare is switched on beside it.
  const spare = await run("RS", "Spare", SPARE);
  const cs = await checker(spare);
  await viewport(browser, false);
  await browser.navigate(`http://${BOOTH}:${web}/`);
  const panel = () => browser.evaluate(`(() => { const n = document.getElementById('trace'); return n.hidden ? '' : n.innerText.replace(/\\s+/g, ' '); })()`);
  const shows = async (re, what, ms = 30000) => ok(await until(what, async () => re.test(await panel()), ms).catch(() => false), `replace: ${what} (${JSON.stringify(await panel())})`);
  const press = async (words) => {
    await settled(browser);
    const done = await until(`the button ${words}`, () => browser.evaluate(`(() => { const b = [...document.querySelectorAll('#trace button')].find((b) => b.textContent === ${JSON.stringify(words)} && !b.disabled); if (b) b.click(); return Boolean(b); })()`)).catch(() => false);
    ok(done, `replace: ${words} is pressed`);
  };
  const shot = async (name) => SHOTS && (await settled(browser), await screenshot(browser, join(SHOTS, `replace-${name}.png`)));
  const choose = async (label, words) => {
    const is = `[...document.querySelectorAll('#trace select[aria-label="${label}"] option')].find((o) => o.textContent === ${JSON.stringify(words)} && !o.disabled)`;
    await until(`${words} offered as ${label}`, () => browser.evaluate(`Boolean(${is})`), 30000);
    await browser.evaluate(`(() => { const o = ${is}; o.parentElement.value = o.value; o.parentElement.dispatchEvent(new Event('change')); })()`);
  };
  await until("the page reads all three", () => browser.evaluate(`document.querySelectorAll('#matrix th.device').length >= 2`), 40000);
  await lockTo(browser, "direct");
  await browser.evaluate(`document.getElementById('sets-go').click()`);
  await press("Replace a computer");
  await shows(/Kept on Booth · .*BROKEN .*FOH · on/i, "with FOH on, it is not offered as broken");

  foh.child.stoppedByTest = true;
  foh.child.kill("SIGKILL");
  // It is offered where somebody looks: in the alerts, and on its own page.
  await browser.evaluate(`(() => { for (let i = 0; i < 2 && !document.getElementById('trace').hidden; i++) document.getElementById('trace-close').click(); location.hash = '#alerts'; })()`);
  ok(await until("offered in the alerts", () => browser.evaluate(`(() => { const b = document.querySelector('#alerts-away button[data-replace="${id}"]'); return Boolean(b && b.getClientRects().length && /FOH No answer/i.test(b.closest('li').innerText.replace(/\\s+/g, ' '))); })()`), 90000).catch(() => false), "replace: the alerts say that FOH does not answer, with Replace");
  await shot("alerts");
  await browser.evaluate(`document.querySelector('#alerts-away button').click()`);
  await shows(/TAKEN OVER NAME FOH .*1 send · 1 received stream/i, "pressed, FOH is the broken one and its place is shown", 90000);
  await choose("New computer", "Spare");
  await shot("chosen");
  await press("Replace");
  await shows(/Spare becomes FOH\. Its own sends end\. FOH must be switched off\./, "the question says what ends");
  await press("Replace");
  await shows(/Spare is now FOH/, "the page says it is done", 60000);
  await shot("done");
  await until("the spare is read anew", () => cs.reachable && cs.identity?.name === "FOH" && sendsOf(cs.snapshot()).length === 1, 30000);
  const now = await stateOf(cs);
  ok(now.id === id && now.state === PLAYS && now.number > 0, `replace: the spare has the old device ID and plays (${JSON.stringify(now)})`);
  ok(sendsOf(cs.snapshot())[0].name === "Stage mix" && heard(cs, 2) === "Talkback 2", "replace: the spare has FOH's send and route");
  ok(heard(cb, 1) === "Stage mix 1", "replace: Booth's route from FOH is as it was");
  await until("the spare sends to the same group", () => wire.count(SPARE) > 200, 30000);
  ok(await plays(cb, "Stage mix"), `replace: Booth plays the stream again (${told(cb)})`);
  ok(await plays(cs, "Talkback"), `replace: the spare plays what FOH played (${told(cs)})`);

  // The old one comes back: not one packet of it, and what plays goes on.
  await sleep(1000);
  const before = wire.count(FOH);
  wire.fresh();
  const back = await run("RF", "FOH", FOH, true);
  const cr = await checker(back);
  await until("the old one is silent", async () => (await stateOf(cr)).state === SILENT, 20000);
  await sleep(8000);
  const silent = await stateOf(cr);
  ok(cr.deviceInfo.aid !== id && silent.other.includes(SPARE), `replace: the old one answers with another ID and names who plays (${cr.deviceInfo.aid} ${JSON.stringify(silent)})`);
  ok(wire.count(FOH) === before, `replace: it sends no packet of the stream (${wire.count(FOH) - before})`);
  ok(wire.gap() < 200, `replace: the one that plays goes on without a break (longest gap ${wire.gap().toFixed(1)} ms)`);
  ok((await stateOf(cs)).state === PLAYS, "replace: the spare still plays");
  ok((cr.alerts ?? []).some((a) => a.kind === 53 && a.level === 2), `replace: the old one reports the fault (${JSON.stringify(cr.alerts)})`);
  await shows(/FOH \(replaced\).*STATE Silent.*Taken by another computer.*\d\.13/i, "the page shows the old one and who has its place");
  ok(await plays(cs, "Talkback"), `replace: and the spare still plays what FOH played (${told(cs)} ${JSON.stringify(cs.health)})`);
  await shot("returned");
  await browser.evaluate(`(() => { for (let i = 0; i < 2 && !document.getElementById('trace').hidden; i++) document.getElementById('trace-close').click(); location.hash = '#alerts'; })()`);
  ok(await until("the alert leads there", () => browser.evaluate(`(() => { const b = [...document.querySelectorAll('#alerts button')].find((b) => b.textContent === 'Play here or new identity'); if (b) b.click(); return Boolean(b); })()`)).catch(() => false), "replace: its alert leads to Play here and New identity");
  await press("New identity");
  await shows(/becomes a new computer with no routes/, "a new identity is asked about");
  await press("New identity");
  await until("the old one is a computer of its own", async () => (await stateOf(cr)).state === PLAYS && (await stateOf(cr)).id !== id, 40000);
  ok(sendsOf(cr.snapshot()).every((s) => s.name !== "Stage mix"), "replace: with a new identity it is a computer without FOH's send");

  // A place whose computer still sends is not given away.
  const other = await run("R2", "Second", SECOND);
  const co = await checker(other);
  const all = await file();
  const d = all.devices.find((x) => x.id === id);
  const { placeBytes } = await import("../replace.mjs");
  const { inputBytes } = await import("../page.mjs");
  await co.askRoutes(7, 2, placeBytes(inputBytes, d, now.number));
  await until("it has looked", async () => (await stateOf(co)).state === PLAYS, 20000);
  const refused = await stateOf(co);
  ok(refused.id !== id && refused.other !== "", `replace: a place that plays elsewhere is not taken (${JSON.stringify(refused)})`);
  wire.close();
}
