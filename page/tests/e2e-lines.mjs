// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Two scenes of e2e.mjs. "ondemand": the Signal tree and the list of the Dante output blocks are drawn
// by the module's second part, so they open on a slow connection, and say so while it cannot be fetched.
// "danteout": the Dante output blocks, from the "+" to a routed channel, in order, on two real engines;
// the Dante devices are made up here, and announce what every one does over multicast DNS.
import { execFileSync } from "node:child_process";
import dgram from "node:dgram";
import { existsSync, mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { newSendPlan, normalUrl, outputColKey, portCountPlan, portsOf, routePlan, sendsOf } from "../page.mjs";

/** Stands between a page and the module's second part: `slow` for so many ms, or `gone`. */
const BETWEEN = (how) => `(() => {
  const real = window.fetch;
  window.__part = { how: ${JSON.stringify(how)}, asked: 0 };
  window.fetch = async (what, ...more) => {
    if (!String(what?.url ?? what).includes("_rest.wasm")) return real(what, ...more);
    window.__part.asked += 1;
    if (window.__part.how === "gone") throw new TypeError("no way there");
    await new Promise((r) => setTimeout(r, window.__part.how));
    return real(what, ...more);
  };
})()`;

export async function onDemand(browser, t) {
  const { ok, until, startEngine, checker, freePort, firstSend, viewport, PAGE } = t;
  const web = await freePort();
  const A = await startEngine("OD", ["--page", PAGE], web);
  await firstSend(await checker(A), "Slow desk");
  const url = `http://127.0.0.1:${A.web}/`;
  await viewport(browser, false);
  const tree = () => browser.evaluate(`(() => { const t = document.getElementById('tree'); return { text: t.hidden ? '' : t.textContent, roots: t.querySelectorAll('tr.root').length }; })()`);
  const open = async (how) => {
    const stop = await browser.before(BETWEEN(how));
    await browser.navigate("about:blank");
    await browser.navigate(`${url}#tree`);
    return stop;
  };
  // Opened at the tree itself, over a connection on which the second part takes 5 s.
  let stop = await open(5000);
  await until("the tree says Loading", async () => (await tree()).text === "Loading");
  ok(true, "on demand: on a slow connection the Signal tree says Loading");
  await until("and is drawn", async () => (await tree()).roots > 0, 30000);
  const none = await browser.evaluate(`getComputedStyle(document.getElementById('dante-out')).display`);
  ok(none === "none", `on demand: with no Dante device there is no section Dante out on the screen (${none})`);
  const once = await browser.evaluate(`window.__part.asked`);
  ok(once === 1, `on demand: then it is drawn, with nothing pressed; the part was fetched once (${once})`);
  await stop();
  // The part cannot be fetched: said, and tried again until it comes.
  stop = await open("gone");
  const said = await until("the tree says why", async () => {
    const { text } = await tree();
    return text.startsWith("This view could not be loaded") ? text : null;
  });
  ok(said.endsWith("Trying again."), `on demand: it says that it could not be loaded ("${said}")`);
  const matrix = await browser.evaluate(`location.hash = '#'; new Promise((r) => setTimeout(() => r(document.querySelectorAll('#matrix button.x').length), 600))`);
  ok(matrix > 0, `on demand: the matrix is there meanwhile (${matrix} crosspoints)`);
  await browser.evaluate(`location.hash = '#tree'; window.__part.how = 0`);
  await until("the tree, once it can be fetched", async () => (await tree()).roots > 0, 60000);
  ok(true, "on demand: once the part can be fetched the tree is drawn, with no reload");
  await stop();
  await browser.navigate("about:blank");
}

// --- made-up Dante devices

// An engine lets in peers of private networks alone, and a documentation address is none.
export const HERE = "10.0.0.1";
/** A second computer: the desk of the pictures, the rack that takes the blocks over. */
export const THERE = "10.0.0.2";
const name = (parts) => Buffer.concat([...parts.map((p) => Buffer.concat([Buffer.from([Buffer.byteLength(p)]), Buffer.from(p)])), Buffer.from([0])]);
const record = (owner, type, data, flush = true) => {
  const head = Buffer.alloc(10);
  head.writeUInt16BE(type, 0);
  head.writeUInt16BE(flush ? 0x8001 : 1, 2);
  head.writeUInt32BE(120, 4);
  head.writeUInt16BE(data.length, 8);
  return Buffer.concat([name(owner), head, data]);
};
/** What a Dante device named `label` with the clock identity `id` announces, at `address`. */
function announcement(label, id, address) {
  const service = ["_netaudio-cmc", "_udp", "local"];
  const instance = [label, ...service];
  const host = [`${label.replace(/\W+/g, "-")}`, "local"];
  const srv = Buffer.concat([Buffer.from([0, 0, 0, 0, 0x22, 0x60]), name(host)]);
  const txt = Buffer.concat([`id=${id}`, "mf=Example"].map((s) => Buffer.concat([Buffer.from([s.length]), Buffer.from(s)])));
  const head = Buffer.from([0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0]);
  return Buffer.concat([head, record(service, 12, name(instance), false), record(instance, 33, srv), record(instance, 16, txt), record(host, 1, Buffer.from(address.split(".").map(Number)))]);
}

/**
 * A cable of its own in this namespace. An engine sends a block on a wired link alone, and takes a veth for
 * none: it is shown a network card on a bus in the place where it looks (as scripts/test-dante-lines.py does).
 */
export function cable(addresses, temp) {
  const ip = (...a) => execFileSync("ip", a);
  // The cable of a scene before this one goes, both ends.
  const again = existsSync(join(temp, "net", "eth0"));
  if (again) ip("link", "del", "eth0");
  ip("link", "add", "eth0", "type", "veth", "peer", "name", "e2e1");
  for (const a of addresses) ip("addr", "add", `${a}/24`, "dev", "eth0");
  for (const d of ["eth0", "e2e1"]) ip("link", "set", d, "up");
  if (again) return;
  const card = join(temp, "net", "eth0");
  mkdirSync(join(card, "device"), { recursive: true });
  symlinkSync("/sys/bus/pci/drivers/lab", join(card, "device", "driver"));
  for (const [file, holds] of Object.entries({ type: "1", flags: "0x1003", carrier: "1", speed: "1000" })) writeFileSync(join(card, file), `${holds}\n`);
  execFileSync("mount", ["--bind", join(temp, "net"), "/sys/class/net"]);
}

/** Announces the made-up Dante devices (as `devices` has them then) once a second, on the cable of `at`, until the function it gives is called. */
export async function announced(devices, at = HERE) {
  const mdns = dgram.createSocket({ type: "udp4", reuseAddr: true });
  await new Promise((r) => mdns.bind(5353, r));
  mdns.setMulticastInterface(at);
  const telling = setInterval(() => devices.forEach((d) => mdns.send(announcement(...d), 5353, "224.0.0.251")), 1000);
  return () => {
    clearInterval(telling);
    mdns.close();
  };
}

const AMPS = [["Stage left amp", "020000fffe000001", "192.0.2.31"], ["Stage right amp", "020000fffe000002", "192.0.2.32"]];

/**
 * The pictures of the matrix and its key, with several devices: a computer, a desk, two amps with ordinary
 * outputs, a Dante device, a send that nobody sees and an output that is silent; as wide as the design's, in
 * the dark, and on a phone: E2E_SCENE=clearpictures with SCREENSHOTS.
 */
export async function clearPictures(browser, t) {
  const { until, startEngine, checker, freePort, viewport, cellAt, settled, lockTo, screenshot, PAGE, SHOTS, temp } = t;
  cable([HERE, THERE], temp);
  const web = await freePort(HERE);
  const set = [
    ["Booth", HERE, "", "Playback", ["--page", PAGE, "--card", "null"]],
    ["FOH desk", THERE, "Front of House", "FOH mix", []],
    ["Stage rack", THERE, "Stage", "Vocals", []],
    ["Lobby speakers", THERE, "", "", []],
  ];
  const [engines, peers] = [[], []];
  for (const [i, [name, at, place, send, more]] of set.entries()) {
    const extra = i ? ["--no-announce", "--allow-page", `http://${HERE}:${web}`] : [];
    engines.push(await startEngine(`cp${i}`, ["--domain", "42", ...extra, ...more], i ? await freePort(at) : web, { name, at }));
    const p = await checker(engines[i]);
    peers.push(p);
    if (!i) for (const output of [true, false]) for (const op of portCountPlan(p, output, 2).ops) await p.call(op.method, op.args);
    await until("its channels", () => portsOf(p.snapshot()).inputs.length === 2 && portsOf(p.snapshot()).outputs.length === 2);
    for (const [k, n] of ["Left", "Right"].entries()) await p.setPortName(false, k + 1, n);
    if (place) await p.setRole(place);
    if (send) for (const op of newSendPlan(p, send, [1, 2]).ops) await p.call(op.method, op.args);
  }
  const [booth, , , lobby] = peers;
  const still = await announced(AMPS.slice(0, 1));
  try {
    // What Lobby speakers plays is on no network.
    for (const op of routePlan(lobby.snapshot(), { name: "Lobby mic", channel: 1, output: 1 }, true).ops) await lobby.call(op.method, op.args);
    await until("a block can be made", () => booth.danteBlocks && !booth.danteBlocks.wait && (booth.devicesFound ?? []).some((d) => d.name === "Stage left amp"), 60000);
    const url = `http://${HERE}:${web}/?${engines.slice(1).map((e) => `engine=${encodeURIComponent(e.ws)}`).join("&")}`;
    const open = async (phone) => {
      await viewport(browser, phone, phone ? 390 : 1280, phone ? 1400 : 1500);
      await browser.navigate("about:blank");
      await browser.navigate(url);
      await until("the page", () => browser.evaluate(`document.querySelectorAll('#matrix th.device:not(.lost)').length >= 4 && !document.getElementById('dante-out').hidden && !document.querySelector('#matrix').textContent.includes('—')`), 30000);
    };
    const press = async (row, e, output) => {
      await settled(browser);
      const at = await cellAt(browser, row, outputColKey(normalUrl(e.ws), output));
      await settled(browser);
      await browser.click(at);
      await sleep(1500);
    };
    const shot = async (name) => {
      await browser.evaluate(`document.activeElement?.blur(); window.scrollTo(0, 0)`);
      if (browser.move) await browser.move({ x: 5, y: 5 });
      await sleep(1500);
      await screenshot(browser, join(SHOTS, `${name}.png`));
    };
    await open(false);
    await lockTo(browser, "direct");
    await booth.changeBlocks("addDanteBlock", ["s", "Stage left amp"], ["h", 2], ["a", booth.deviceInfo.aid]);
    const line = await until("the block", () => booth.danteBlocks?.blocks[0]);
    await until("its columns", () => browser.evaluate(`Boolean(document.querySelector('#matrix th.device a[href*="block"]'))`), 30000);
    for (const [row, i, output] of [["Playback 1", 1, 1], ["Playback 2", 1, 2], ["FOH mix 1", 2, 1], ["FOH mix 2", 2, 2], ["Vocals 1", 0, 1], ["Vocals 1", 0, 2]]) await press(row, engines[i], output);
    for (const n of [1, 2]) await press(`FOH mix ${n}`, engines[0], 40000 + 8 * (line.number - 1) + n - 1);
    await until("sent", () => booth.danteBlocks.blocks[0].channels.every((c) => c.state === 2 && !c.text), 60000);
    // As the page opens, a while after.
    await sleep(6000);
    for (const [name, phone, dark] of [["built-light", false, false], ["built-dark", false, true], ["built-phone", true, false], ["built-phone-dark", true, true]]) {
      if (browser.dark) await browser.dark(dark);
      await open(phone);
      await sleep(2500);
      await browser.evaluate(`document.querySelector('.matrix-wrap').scrollTop = 0`);
      await shot(name);
    }
    await browser.evaluate(`(() => { const g = document.querySelector('.phone-grid'); g.style.maxHeight = '360px'; g.scrollTop = 1e4; })()`);
    await shot("built-phone-scrolled");
    if (browser.dark) await browser.dark(false);
    await open(false);
    await browser.evaluate(`location.hash = '#tree'`);
    await shot("built-tree");
  } finally {
    still();
  }
}

export async function danteOut(browser, t) {
  const { ok, until, startEngine, checker, freePort, viewport, cellAt, settled, lockTo, screenshot, PAGE, SHOTS, temp } = t;
  cable([HERE], temp);
  const web = await freePort(HERE);
  const card = ["--domain", "42", "--card", "null"];
  const A = await startEngine("DO", ["--page", PAGE, "--kind", "node", ...card], web, { name: "Booth", at: HERE });
  const B = await startEngine("DP", ["--kind", "conductor", "--allow-page", `http://${HERE}:${web}`, ...card], 8080, { name: "Rack PC", at: THERE, host: "rack-pc" });
  const [a, b] = [await checker(A), await checker(B)];
  for (const output of [true, false]) for (const op of portCountPlan(a, output, 2).ops) await a.call(op.method, op.args);
  await until("its channels", () => portsOf(a.snapshot()).inputs.length === 2 && portsOf(a.snapshot()).outputs.length === 2);
  for (const op of newSendPlan(a, "Console mix", [1, 2]).ops) await a.call(op.method, op.args);
  const still = await announced(AMPS);
  const blocks = (p) => p.danteBlocks?.blocks ?? [];
  const shot = async (name) => {
    if (!SHOTS) return;
    await browser.evaluate("window.scrollTo(0, 0)");
    await screenshot(browser, join(SHOTS, `dante-out-${name}.png`));
  };
  try {
    await until("a block can be added", () => a.danteBlocks && !a.danteBlocks.wait && b.danteBlocks && !b.danteBlocks.wait && (a.devicesFound ?? []).some((d) => d.name === AMPS[0][0]), 60000);
    await viewport(browser, false);
    await browser.navigate(`http://${HERE}:${web}/?engine=${encodeURIComponent(B.ws)}`);
    const plus = `document.querySelector('#matrix button.add')`;
    await until("the +", () => browser.evaluate(`Boolean(${plus})`), 30000);
    const body = () => browser.evaluate(`document.getElementById('dante-body').innerText.replace(/\\s+/g, ' ')`);
    const button = (words, of = "#dante-body") => `[...document.querySelectorAll('${of} button')].find((b) => b.textContent === ${JSON.stringify(words)} || b.getAttribute('aria-label') === ${JSON.stringify(words)})`;
    const press = async (words, of) => {
      await until(`the button ${words}`, () => browser.evaluate(`Boolean(${button(words, of)}) && !${button(words, of)}.disabled`), 30000);
      await browser.evaluate(`${button(words, of)}.click()`);
    };
    const question = () => until("a question", () => browser.evaluate(`document.getElementById('confirm').open ? document.getElementById('confirm-text').textContent : null`));
    const yes = () => browser.evaluate(`document.getElementById('confirm-yes').click()`);
    const heads = () => browser.evaluate(`[...document.querySelectorAll('#matrix th.device a[href*="block"]')].map((x) => x.textContent).join()`);
    const open = () => browser.evaluate(`document.getElementById('dante-out').open = true`);
    await open();
    ok(await browser.evaluate(`${plus}.disabled && ${plus}.getAttribute('aria-label') === 'Add Dante output block'`), "Dante out: Locked, none can be added");
    await lockTo(browser, "direct");
    const add = async (name, size) => {
      await until("the + is free", () => browser.evaluate(`Boolean(${plus}) && !${plus}.disabled`));
      await browser.evaluate(`${plus}.click()`);
      await until("the form", () => browser.evaluate(`Boolean(document.querySelector('.callout.form'))`), 10000);
      await press(`${size} ch`, ".callout.form");
      await browser.evaluate(`document.querySelector('.callout.form input').value = ${JSON.stringify(name)}`);
      if (name === "Stage amps") await shot("add");
      await browser.evaluate(`document.querySelector('.callout.form button.small').click()`);
      return until(name, () => blocks(a).find((x) => x.name === name), 20000);
    };
    // The same form from the section under the matrix; the size chosen is filled in.
    const own = `document.querySelector('#dante-out [data-focus="add"]')`;
    await until("the section's own add button", () => browser.evaluate(`Boolean(${own}) && !${own}.disabled`));
    await browser.evaluate(`${own}.click()`);
    await until("the form in the section", () => browser.evaluate(`Boolean(document.querySelector('#dante-out .callout.form.here'))`));
    await press("4 ch", ".callout.form");
    const seen = await browser.evaluate(`[...document.querySelectorAll('.callout.form .sizes button')].map((b) => [b.textContent, getComputedStyle(b).backgroundColor])`);
    ok(new Set(seen.map((x) => x[1])).size === 2 && seen.filter((x) => x[1] === seen[2][1]).length === 1, `Dante out: the section adds a block too, and the size chosen stands out (${JSON.stringify(seen)})`);
    await shot("add-here");
    await browser.evaluate(`${own}.click()`);
    await until("the form is closed", () => browser.evaluate(`!document.querySelector('.callout.form')`));
    const stage = await add("Stage amps", 8);
    ok(stage.channels.length === 8 && stage.home === a.deviceInfo.aid, `Dante out: the + adds Stage amps, 8 ch, on the engine of the page (${stage.group})`);
    await until("its columns", async () => (await heads()) === "Stage amps");
    ok(true, "Dante out: it is a column group by its name");
    await until("it is sent", () => blocks(a)[0]?.state === 1, 60000);

    // Opened: a label, and the delay.
    await browser.evaluate(`document.querySelector('#matrix th.device a[href*="block"]').click()`);
    const label = `document.querySelector('#device input[data-edit="block-label"][data-id="1"]')`;
    await until("its view", () => browser.evaluate(`Boolean(${label}) && !${label}.disabled`));
    await browser.evaluate(`(() => { const i = ${label}; i.focus(); i.value = 'Amp L'; i.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await until("the label", () => blocks(a)[0]?.channels[0].label === "Amp L");
    const steps = await until("the steps", () => browser.evaluate(`(() => { const t = document.getElementById('device').innerText.replace(/\\s+/g, ' '); return t.includes('Amp L = Stage amps, channel 1') ? t : null; })()`));
    ok(steps.includes("RTP Multicast Address Prefix") && steps.includes(stage.group), "Dante out: its view has the label, the address and the steps in Dante Controller");
    await shot("block");
    await press("10 ms", "#device");
    await until("the delay's question", () => browser.evaluate(`document.getElementById('confirm-yes').textContent === "Change" && document.getElementById('confirm-yes').closest('dialog').open`));
    ok(blocks(a)[0]?.delay === 5, "Dante out: another delay asks first");
    await yes();
    await until("the delay", () => blocks(a)[0]?.delay === 10);
    ok(true, "Dante out: the delay is the block's own");
    await browser.evaluate(`location.hash = '#'`);
    await until("the label in the matrix", () => browser.evaluate(`Boolean(document.querySelector('#matrix th.ch[title="Amp L"]'))`));

    // Routed at its crosspoint; never said to play.
    const col = outputColKey(normalUrl(A.ws), 40000 + 8 * (stage.number - 1));
    await settled(browser);
    const at = await cellAt(browser, "Console mix 2", col);
    await settled(browser);
    await browser.click(at);
    await until("the route", () => blocks(a)[0]?.channels[0].source.channel === 2);
    const title = await until("the crosspoint is grey", () => browser.evaluate(`(() => { const b = document.querySelector('#matrix button.x[aria-pressed="true"][data-col=${JSON.stringify(col)}]'); return b?.dataset.kind === 'unknown' && b.title.includes('not reported') ? b.title : null; })()`), 60000);
    ok(true, `Dante out: a press routes Console mix 2 to Amp L, sent and never said to play ("${title}")`);
    await shot("matrix");

    // The heads of the blocks' columns stick with the others.
    const stuck = await browser.evaluate(`(async () => {
      const w = document.querySelector('.matrix-wrap');
      w.style.maxHeight = '430px';
      w.scrollTop = 90;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const rows = [...document.querySelectorAll('#matrix thead tr')].map((tr) => ({ tops: new Set([...tr.cells].map((c) => Math.round(c.getBoundingClientRect().top))).size, shown: [...new Set([...tr.cells].map((c) => getComputedStyle(c).display))].join() }));
      const scrolled = w.scrollTop;
      w.scrollTop = 0;
      w.style.maxHeight = '';
      return { scrolled, rows };
    })()`);
    ok(stuck.scrolled > 0 && stuck.rows.every((r) => r.tops === 1 && r.shown === "table-cell"), `Dante out: scrolled, every head cell of a row stands at one height (${JSON.stringify(stuck)})`);

    // The order: by the keyboard, and dragged.
    const foyer = await add("Foyer", 2);
    await until("both groups", async () => (await heads()) === "Stage amps,Foyer");
    await until("both rows", async () => /1 Stage amps 8 ch .*2 Foyer 2 ch/.test(await body()), 30000);
    const grip = (uid) => `document.querySelector('#dante-body [data-focus="place ${uid}"]')`;
    await browser.evaluate(`${grip(foyer.uid)}.focus(); ${grip(foyer.uid)}.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', altKey: true, bubbles: true }))`);
    await until("the groups swap", async () => (await heads()) === "Foyer,Stage amps", 20000);
    ok((await browser.evaluate(`document.activeElement?.dataset.focus`)) === `place ${foyer.uid}`, "Dante out: Alt and an arrow move a block, the matrix follows, and the keyboard stays on it");
    await browser.evaluate(`(() => {
      const g = ${grip(foyer.uid)};
      g.setPointerCapture = () => {};
      const y = document.querySelector('#dante-body ol.blocks').lastElementChild.getBoundingClientRect().bottom;
      const ev = (type, clientY) => g.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, pointerId: 1, clientY }));
      ev('pointerdown', g.getBoundingClientRect().top);
      ev('pointermove', y);
      ev('pointerup', y);
    })()`);
    await until("they swap back", async () => (await heads()) === "Stage amps,Foyer", 20000);
    ok(true, "Dante out: dragged by its number, a block goes where it is dropped");

    // The second engine: into the chain, and what is changed here is there, with no page of its own.
    const chosen = `document.querySelector('#dante-body select[data-focus="add engine"]')`;
    await until("Rack PC is offered", () => browser.evaluate(`Boolean(${chosen}) && !${chosen}.disabled`), 60000);
    await browser.evaluate(`(() => { const s = ${chosen}; s.value = ${JSON.stringify(b.deviceInfo.aid)}; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await until("both engines have the blocks", () => blocks(b).length === 2 && blocks(b)[0].channels[0].label === "Amp L", 60000);
    ok(true, "Dante out: an engine added to the chain has the blocks from the other engine");
    await until("the chain's rows", async () => /1 Booth node .*2 Rack PC conductor/.test(await body()), 30000);
    await shot("list");
    await press("Take over now");
    const take = await question();
    ok(take.startsWith("Rack PC sends Stage amps and Foyer from now on, at the same addresses."), `Dante out: Take over now asks first ("${take}")`);
    await yes();
    await until("Rack PC sends both", () => blocks(b).length === 2 && blocks(b).every((x) => x.state === 1), 60000);
    ok(blocks(b)[0].group === stage.group, "Dante out: Rack PC sends them, at the same address");
    await until("the list says who", async () => /1 Stage amps 8 ch Rack PC/.test(await body()), 30000);
    // Its home given back: sent away from it, so Rebalance is offered, and moves it.
    await browser.evaluate(`document.querySelector('#dante-body a[data-focus="name ${stage.uid}"]').click()`);
    const home = `document.querySelector('#device select[data-edit="block-home"]')`;
    await until("its home", () => browser.evaluate(`Boolean(${home}) && !${home}.disabled`));
    await browser.evaluate(`(() => { const s = ${home}; s.value = ${JSON.stringify(a.deviceInfo.aid)}; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await until("the home", () => blocks(a).find((x) => x.uid === stage.uid)?.home === a.deviceInfo.aid);
    await browser.evaluate(`location.hash = '#'`);
    if (blocks(b).find((x) => x.uid === stage.uid)?.state === 1) {
      await press("Rebalance");
      ok((await question()).startsWith("Move blocks back to their homes"), "Dante out: Rebalance asks first");
      await yes();
    }
    await until("Booth sends it again", () => blocks(a).find((x) => x.uid === stage.uid)?.state === 1, 60000);
    ok(true, "Dante out: Rebalance brings a block back to its home");

    // Removed after its question, on both.
    await browser.evaluate(`document.querySelector('#dante-body a[data-focus="name ${foyer.uid}"]').click()`);
    await press("Remove", "#device");
    ok((await question()).startsWith("Remove Foyer? Its receivers go silent."), "Dante out: Remove asks first");
    await yes();
    await until("it is gone from both", () => blocks(a).length === 1 && blocks(b).length === 1, 30000);
    await until("and its columns", async () => (await heads()) === "Stage amps");
    ok(true, "Dante out: removed, a block is gone from both engines and the matrix");
    await viewport(browser, true, 390, 844);
    await sleep(1500);
    const wide = await browser.evaluate(`document.documentElement.scrollWidth - document.documentElement.clientWidth`);
    ok(wide <= 0, `Dante out: on a phone nothing stands out at the side (${wide})`);
    if (SHOTS) await browser.evaluate(`document.getElementById('dante-out').scrollIntoView()`);
    if (SHOTS) await screenshot(browser, join(SHOTS, "dante-out-phone.png"));
    await viewport(browser, false);
  } finally {
    still();
  }
}
