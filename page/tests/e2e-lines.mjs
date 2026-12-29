// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Two scenes of e2e.mjs. "ondemand": the Signal tree and the Dante lines' panel are drawn by the
// module's second part, so they open on a slow connection, and say so while it cannot be fetched.
// "lines": the Dante lines, from a Dante device found to its channel routed, with a real engine; the
// devices are made up here, and announce what every Dante device does over multicast DNS.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import dgram from "node:dgram";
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
  const none = await browser.evaluate(`getComputedStyle(document.getElementById('lines')).display`);
  ok(none === "none", `on demand: with no Dante device there is no section Dante lines on the screen (${none})`);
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
const HERE = "10.0.0.1";
/** A second computer: the desk of the pictures, the rack that takes the lines over. */
const THERE = "10.0.0.2";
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

/** Cable `n` of its own in this namespace, by a name that a wired one has: a line is sent on no other. */
function cable(addresses, n = 0) {
  const ip = (...a) => execFileSync("ip", a);
  const [near, far] = [`eth${2 * n}`, `e2e${2 * n + 1}`];
  ip("link", "add", near, "type", "veth", "peer", "name", far);
  for (const a of addresses) ip("addr", "add", `${a}/24`, "dev", near);
  for (const d of [near, far]) ip("link", "set", d, "up");
}

/** Announces the made-up Dante devices (as `devices` has them then) once a second, on the cable of `at`, until the function it gives is called. */
async function announced(devices, at = HERE) {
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
 * The pictures of the four moments (before, to do, done, fault), as wide as the design's, in the dark, and on
 * a phone: E2E_SCENE=dantepictures with SCREENSHOTS.
 */
export async function dantePictures(browser, t) {
  const { until, startEngine, checker, freePort, viewport, cellAt, settled, lockTo, screenshot, PAGE, SHOTS } = t;
  cable([HERE, THERE]);
  const web = await freePort(HERE);
  const set = [
    ["Booth", HERE, "", ["Left", "Right"], [["Playback", [1, 2]]]],
    ["FOH desk", THERE, "Front of House", ["Left", "Right", "Mon 1", "Mon 2"], [["FOH mix", [1, 2]], ["Monitors", [3, 4]]]],
  ];
  const peers = [];
  const engines = [];
  for (const [i, [name, at, place, inputs, sends]] of set.entries()) {
    const card = ["--card", "null", "--domain", "42"];
    const e = await startEngine(`dp${i}`, i ? ["--no-announce", "--allow-page", `http://${HERE}:${web}`, ...card] : ["--page", PAGE, ...card], i ? await freePort(at) : web, { sound: false, name, at });
    const p = await checker(e);
    engines.push(e);
    peers.push(p);
    await p.rename(name);
    for (const [output, names] of [[true, ["Out 1", "Out 2"]], [false, inputs]]) {
      for (const op of portCountPlan(p, output, names.length).ops) await p.call(op.method, op.args);
      await until("its channels", () => portsOf(p.snapshot())[output ? "outputs" : "inputs"].length === names.length);
      for (const [k, n] of names.entries()) await p.setPortName(output, k + 1, n);
    }
    if (place) await p.setRole(place);
    for (const [send, from] of sends) for (const op of newSendPlan(p, send, from).ops) await p.call(op.method, op.args);
  }
  const [booth, desk] = peers;
  const still = await announced(AMPS);
  try {
    await until("both amps", () => (booth.devicesFound ?? []).filter((d) => d.name.endsWith("amp")).length === 2, 30000);
    await until("a line can be made", () => booth.danteLines && !booth.danteLines.wait, 60000);
    const url = `http://${HERE}:${web}/?engine=${encodeURIComponent(engines[1].ws)}`;
    const panel = () => browser.evaluate(`document.getElementById('lines-body').innerText`);
    const open = async (phone, dark) => {
      if (browser.dark) await browser.dark(dark);
      await viewport(browser, phone, phone ? 390 : 1280, phone ? 844 : 1240);
      await browser.navigate("about:blank");
      await browser.navigate(url);
      await until("the page", () => browser.evaluate(`document.querySelectorAll('#matrix button.x').length > 0 && !document.getElementById('lines').hidden`), 30000);
      await browser.evaluate(`document.getElementById('lines').open = true`);
    };
    const col = (e, out) => outputColKey(normalUrl(e.ws), out);
    const press = async (row, c) => {
      await settled(browser);
      const at = await cellAt(browser, row, c);
      await settled(browser);
      await browser.click(at);
      await sleep(1500);
    };
    const shot = async (name) => {
      await browser.evaluate(`document.activeElement?.blur(); window.scrollTo(0, 0)`);
      if (browser.move) await browser.move({ x: 5, y: 5 });
      await sleep(1200);
      await screenshot(browser, join(SHOTS, `${name}.png`));
    };
    await open(false, false);
    await lockTo(browser, "direct");
    for (const [row, c] of [["FOH mix 1", col(engines[0], 1)], ["FOH mix 2", col(engines[0], 2)], ["Playback 1", col(engines[1], 1)], ["Playback 2", col(engines[1], 2)]]) await press(row, c);
    await until("the rows", async () => (await panel()).includes("not added"));
    await shot("built-1");
    await browser.evaluate(`document.querySelector('#lines-body .ln button').click()`);
    await until("to do", async () => (await panel()).includes("You, once only"));
    const uid = (await until("the line", () => booth.danteLines?.lines[0])).number;
    await until("its columns", () => browser.evaluate(`document.querySelector('#matrix th.blk.dante')?.textContent === 'To do'`));
    await shot("built-2");
    await viewport(browser, true, 390, 844);
    // The section alone, as tall as it is.
    const all = await browser.evaluate(`document.getElementById('lines').getBoundingClientRect().height`);
    await viewport(browser, true, 390, Math.ceil(all) + 80);
    await browser.evaluate(`document.getElementById('lines').scrollIntoView()`);
    await sleep(1500);
    const top = await browser.evaluate(`document.getElementById('lines').getBoundingClientRect().top`);
    await screenshot(browser, join(SHOTS, "built-phone.png"), { x: 0, y: top, width: 390, height: Math.ceil(all) });
    await viewport(browser, false, 1280, 1240);
    await until("the button", () => browser.evaluate(`Boolean([...document.querySelectorAll('#lines-body button')].find((b) => b.textContent === 'I have done this' && (b.click(), true)))`));
    const line = (n) => col(engines[0], 40000 + 8 * (uid - 1) + n - 1);
    await press("FOH mix 1", line(1));
    await press("FOH mix 2", line(2));
    await until("done", async () => (await panel()).includes("Booth sends it FOH mix 1, 2 from FOH desk"), 60000);
    await until("sent", () => booth.danteLines.lines[0].channels.every((c) => c.state === 2 && !c.text), 60000);
    await shot("built-3");
    if (browser.dark) await browser.dark(true);
    await shot("built-3-dark");
    if (browser.dark) await browser.dark(false);
    const mix = sendsOf(desk.snapshot()).find((x) => x.name === "FOH mix");
    await desk.call("ApplyEndpointCommand", [mix.id, "Stop"]);
    await until("the fault", async () => (await panel()).includes("FOH mix is off. Start it on FOH desk"), 90000);
    await until("in the head", () => browser.evaluate(`document.querySelector('#matrix th.blk.dante.gone')?.textContent === 'Silent'`));
    await sleep(5000);
    await shot("built-4");
  } finally {
    still();
  }
}

/**
 * The pictures of the matrix and its key, with several devices: a computer, a desk, two amps with ordinary
 * outputs, a Dante device, a send that nobody sees and an output that is silent; as wide as the design's, in
 * the dark, and on a phone: E2E_SCENE=clearpictures with SCREENSHOTS.
 */
export async function clearPictures(browser, t) {
  const { until, startEngine, checker, freePort, viewport, cellAt, settled, lockTo, screenshot, PAGE, SHOTS } = t;
  cable([HERE, THERE]);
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
    await until("a line can be made", () => booth.danteLines && !booth.danteLines.wait && (booth.devicesFound ?? []).some((d) => d.name === "Stage left amp"), 60000);
    const url = `http://${HERE}:${web}/?${engines.slice(1).map((e) => `engine=${encodeURIComponent(e.ws)}`).join("&")}`;
    const open = async (phone) => {
      await viewport(browser, phone, phone ? 390 : 1280, phone ? 1400 : 1500);
      await browser.navigate("about:blank");
      await browser.navigate(url);
      await until("the page", () => browser.evaluate(`document.querySelectorAll('#matrix th.device:not(.lost)').length >= 4 && !document.getElementById('lines').hidden && !document.querySelector('#matrix').textContent.includes('—')`), 30000);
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
    await browser.evaluate(`document.getElementById('lines').open = true`);
    const add = `[...document.querySelectorAll('#lines-body button')].find((b) => b.textContent === 'Add')`;
    await until("Add", () => browser.evaluate(`Boolean(${add})`), 30000);
    await browser.evaluate(`${add}.click()`);
    const line = await until("the line", () => booth.danteLines?.lines[0]);
    await until("done", () => browser.evaluate(`Boolean([...document.querySelectorAll('#lines-body button')].find((b) => b.textContent === 'I have done this' && (b.click(), true)))`), 30000);
    for (const [row, i, output] of [["Playback 1", 1, 1], ["Playback 2", 1, 2], ["FOH mix 1", 2, 1], ["FOH mix 2", 2, 2], ["Vocals 1", 0, 1], ["Vocals 1", 0, 2]]) await press(row, engines[i], output);
    for (const n of [1, 2]) await press(`FOH mix ${n}`, engines[0], 40000 + 8 * (line.number - 1) + n - 1);
    await until("sent", () => booth.danteLines.lines[0].channels.every((c) => c.state === 2 && !c.text), 60000);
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

export async function danteLines(browser, t) {
  const { ok, until, startEngine, checker, freePort, firstSend, viewport, cellAt, settled, lockTo, screenshot, PAGE, SHOTS, temp } = t;
  cable([HERE]);
  const web = await freePort(HERE);
  const A = await startEngine("DL", ["--page", PAGE, "--domain", "42"], web, { name: "Booth", at: HERE });
  const peer = await checker(A);
  await firstSend(peer, "Console mix");
  // (One of them is replaced below.)
  const there = AMPS.map((d) => [...d]);
  const still = await announced(there);
  try {
    await until("the engine finds both", () => (peer.devicesFound ?? []).filter((d) => d.name.endsWith("amp")).length === 2, 30000);
    await viewport(browser, false);
    await browser.navigate(`http://${HERE}:${A.web}/`);
    await until("the page", () => browser.evaluate(`document.querySelectorAll('#matrix button.x').length > 0`), 30000);
    const panel = () => browser.evaluate(`document.getElementById('lines-body').innerText`);
    const button = (words) => `[...document.querySelectorAll('#lines-body button')].find((b) => b.textContent === ${JSON.stringify(words)})`;
    const press = (words) => browser.evaluate(`${button(words)}.click()`);
    const rowOf = (name) => `[...document.querySelectorAll('#lines-body .ln')].find((r) => r.querySelector('.who').textContent === ${JSON.stringify(name)})`;
    /** The columns' tag over the first Dante device ("" for none). */
    const tag = () => browser.evaluate(`document.querySelector('#matrix th.blk.dante')?.textContent ?? 'no column'`);
    const [LEFT, RIGHT] = there.map((d) => d[0]);
    await browser.evaluate(`document.getElementById('lines').open = true`);
    await until("it waits for other systems' lines", async () => (await panel()).includes("Checking the network"));
    // Locked: nothing can be changed.
    await until("a line can be added", async () => !(await panel()).includes("Checking the network"), 60000);
    ok(await browser.evaluate(`${button("Add")}.disabled`), "lines: Locked, none can be added");
    await lockTo(browser, "direct");
    await until("the devices found are offered", () => browser.evaluate(`!${button("Add")}.disabled`));
    const free = await browser.evaluate(`[...document.querySelectorAll('#lines-body .ln')].map((r) => [r.querySelector('.who').textContent, r.querySelector('select').value].join())`);
    ok(free.join(" ") === `${LEFT},2 ${RIGHT},2`, `lines: each Dante device found is a row, with 2 channels picked (${free})`);
    const twice = await browser.evaluate(`document.getElementById('matrix').textContent.includes('Stage left amp')`);
    ok(!twice && (await panel()).includes("Set up each device once"), "lines: they are not listed in the matrix as well, and it is said that it is done once");
    if (SHOTS) await browser.evaluate("window.scrollTo(0, 0)");
    if (SHOTS) await screenshot(browser, join(SHOTS, "dante-lines-empty.png"));
    await browser.evaluate(`${rowOf(LEFT)}.querySelector('button').click()`);
    const line = await until("the line", () => peer.danteLines?.lines[0]);
    ok(line.name === "Anyway Out 1" && line.receiver.name === LEFT && line.channels.length === 2, `lines: Add makes ${line.name} at ${line.group}`);
    const steps = (await until("what to do", async () => (/You, once only[^]*To do/i.test(await panel()) && /stream named[^]*Done/i.test(await panel()) ? panel() : null))).replace(/\s+/g, " ");
    const want = ["Sends it a stream named Anyway Out 1", "Device View, AES67 Config AES67 Mode Enabled (restart if asked)", "Same tab RTP Multicast Address Prefix 239.69", "Routing Stage left amp, channels 1 and 2 subscribe to the same channels of Anyway Out 1", "Route cannot check it.", "Choose its sound in the matrix, not in Dante Controller"];
    ok(want.every((x) => steps.includes(x)), `lines: the row says who does what, and what in Dante Controller (${want.filter((x) => !steps.includes(x))})`);
    const tags = await browser.evaluate(`[...document.querySelectorAll('#lines-body .cap')].map((x) => x.textContent).join()`);
    ok(tags === "Done,To do," && (await until("the tag over its columns", async () => ((await tag()) === "To do" ? "To do" : null))) === "To do", `lines: Booth's part is done, the person's is to do, over its columns too (${tags})`);
    // Locked again: the person's word waits as well.
    await lockTo(browser, "locked");
    ok(await until("the button is off", () => browser.evaluate(`${button("I have done this")}.disabled`)), "lines: Locked, nobody can say that it is done");
    await lockTo(browser, "direct");
    await until("the button is on", () => browser.evaluate(`!${button("I have done this")}.disabled`));
    if (SHOTS) await browser.evaluate("window.scrollTo(0, 0)");
    if (SHOTS) await screenshot(browser, join(SHOTS, "dante-lines-steps.png"));
    await browser.evaluate(`${button("I have done this")}.focus()`);
    await press("I have done this");
    const at = () => browser.evaluate(`document.activeElement?.dataset.focus ?? document.activeElement?.tagName`);
    await until("the row closes", async () => !(await panel()).includes("You, once only"));
    const closed = await panel();
    ok(closed.includes("Booth sends it silence: nothing is chosen yet") && (await at()).startsWith("name "), "lines: done, it closes to what Booth sends, and the keyboard is on it");
    await until("the tag goes", async () => (await tag()) === "");
    ok(!/connected|plays|playing|works/i.test(closed), "lines: nothing says that the device plays or is connected");
    // The steps stay within reach, and the keyboard where it was when the panel is drawn again.
    await browser.evaluate(`${button("See the steps")}.focus()`);
    await press("See the steps");
    await until("the steps again", async () => (await panel()).includes("subscribe to the same channels of Anyway Out 1"));
    ok((await at()).startsWith("see ") && !(await panel()).includes("I have done this"), `lines: See the steps shows them again, and asks nothing (${await at()})`);
    await press("Hide the steps");
    await until("hidden", async () => !(await panel()).includes("subscribe to"));
    await browser.navigate("about:blank");
    await browser.navigate(`http://${HERE}:${A.web}/`);
    await until("the page again", () => browser.evaluate(`Boolean(document.querySelector('#matrix th.blk.dante'))`), 30000);
    await browser.evaluate(`document.getElementById('lines').open = true`);
    await until("the row", async () => (await panel()).includes("Booth sends it silence"));
    ok((await tag()) === "" && !(await panel()).includes("You, once only"), "lines: after a reload it is done still");
    await lockTo(browser, "direct");
    const cut = await browser.evaluate(`[...document.querySelectorAll('#matrix tr.h-loc th:not(.corner) .fold-name')].filter((x) => x.scrollWidth > x.clientWidth || x.scrollHeight > x.clientHeight).map((x) => x.textContent)`);
    ok(cut.length === 0, `lines: the group names over two columns are read whole (${JSON.stringify(cut)})`);
    const heads = await browser.evaluate(`[...document.querySelectorAll('#matrix thead th')].map((x) => x.textContent.trim())`);
    ok(heads.some((h) => h.replace(/\W/g, "") === "Dante") && heads.some((h) => h.includes("Stage left amp")), "lines: it is a Receive column under the receiver's name, in a section of its own");
    // The list is found from the matrix: a control beside it opens the panel and goes there.
    await browser.evaluate(`document.getElementById('lines').open = false`);
    const go = await browser.evaluate(`(() => { const b = document.getElementById('lines-go'); if (b.hidden) return null; b.click(); return [b.textContent, document.getElementById('lines').open, document.activeElement?.tagName]; })()`);
    ok(go && go[1] === true && go[2] === "SUMMARY", `lines: the matrix has a way to the list (${JSON.stringify(go)})`);
    // The heads of the lines' columns stick with the others, opaque: "line" was a class of the
    // status line too, which made their block a flex box that did not stick, and the grid
    // showed through it (12-28).
    const stuck = await browser.evaluate(`(async () => {
      const w = document.querySelector('.matrix-wrap');
      w.style.maxHeight = '430px';
      w.scrollTop = 90;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const rows = [...document.querySelectorAll('#matrix thead tr')].map((tr) => {
        const cells = [...tr.cells];
        return { tops: [...new Set(cells.map((c) => Math.round(c.getBoundingClientRect().top)))], shown: [...new Set(cells.map((c) => getComputedStyle(c).display))] };
      });
      const scrolled = w.scrollTop;
      w.scrollTop = 0;
      w.style.maxHeight = '';
      return { scrolled, rows };
    })()`);
    ok(
      stuck.scrolled > 0 && stuck.rows.every((r) => r.tops.length === 1 && r.shown.join() === "table-cell"),
      `lines: scrolled, every head cell of a row stands at one height, a table cell (${JSON.stringify(stuck)})`,
    );
    // A press routes; another takes it off.
    const col = `o\u0001${normalUrl(`ws://${HERE}:${A.web}/`)}\u000140000`;
    const on = async (row) => {
      await settled(browser);
      const at = await cellAt(browser, row, col);
      await settled(browser);
      await browser.click(at);
    };
    await on("Console mix 2");
    const source = await until("the engine has the route", () => {
      const s = peer.danteLines?.lines[0]?.channels[0]?.source;
      return s?.channel === 2 ? s : null;
    });
    ok(source.stream === "Console mix" && source.origin === HERE, "lines: a press routes Console mix 2 to channel 1");
    const kind = await until("the crosspoint is grey", () => browser.evaluate(`document.querySelector('#matrix button.x[aria-pressed="true"][data-col^="o"]')?.dataset.kind === 'unknown' ? document.querySelector('#matrix button.x[aria-pressed="true"]').title : null`), 60000).catch(async (e) => {
      throw new Error(`${e.message}: ${JSON.stringify(peer.danteLines?.lines)}`);
    });
    ok(kind.includes("not reported") && peer.danteLines.lines[0].state === 1, `lines: it is sent, and never said to play ("${kind}")`);
    await until("the panel says it", async () => (await panel()).includes("Booth sends it Console mix 2, —"));
    ok(true, "lines: the panel says what Booth sends to it");
    if (SHOTS) await browser.evaluate("window.scrollTo(0, 0)");
    if (SHOTS) await screenshot(browser, join(SHOTS, "dante-lines-matrix.png"));
    // Another browser, that nobody told anything: in use, it is not asked for.
    await browser.evaluate(`localStorage.removeItem('anyway-route-set-up')`);
    await browser.navigate("about:blank");
    await browser.navigate(`http://${HERE}:${A.web}/`);
    await until("the page there", () => browser.evaluate(`Boolean(document.querySelector('#matrix th.blk.dante'))`), 30000);
    await browser.evaluate(`document.getElementById('lines').open = true`);
    await until("the panel there", async () => (await panel()).includes("Booth sends it Console mix 2, —"));
    ok((await tag()) === "" && !(await panel()).includes("You, once only"), "lines: a browser that was told nothing does not ask for a device in use");
    await press("See the steps");
    await until("its steps", async () => (await panel()).includes("You, once only"));
    const unsaid = await browser.evaluate(`[...document.querySelectorAll('#lines-body .cap')].map((x) => x.textContent).join()`);
    ok(unsaid === "Done,,", `lines: and does not say that the person's part is done (${unsaid})`);
    await press("Hide the steps");
    await lockTo(browser, "direct");
    await on("Console mix 2");
    await until("the route is off", () => peer.danteLines?.lines[0]?.channels[0]?.source.channel === 0);
    ok(true, "lines: another press takes it off");
    // In Edit it waits for TAKE.
    await lockTo(browser, "locked");
    await lockTo(browser, "edit");
    await on("Console mix 1");
    const word = await until("TAKE 1", () => browser.evaluate(`(() => { const w = document.getElementById('lock').textContent; return /1/.test(w) ? w : null; })()`));
    ok(peer.danteLines.lines[0].channels[0].source.channel === 0, `lines: in Edit nothing changes yet (${word})`);
    await sleep(1000);
    await browser.evaluate(`document.getElementById('lock').click()`);
    await until("TAKE carries it out", () => peer.danteLines?.lines[0]?.channels[0]?.source.channel === 1);
    ok(true, "lines: TAKE routes it");
    // Another unit in its place, by the same name: accepted, it is to be set up, whatever is routed.
    await lockTo(browser, "direct");
    there[0][1] = "020000fffe000009";
    await until("the replacement is offered", () => browser.evaluate(`Boolean(${button("It is the replacement")}) && !${button("It is the replacement")}.disabled`), 90000);
    await press("It is the replacement");
    const again = () => until("to do again", async () => (await tag()) === "To do" && /You, once only[^]*To do/i.test(await panel()) && (await browser.evaluate(`Boolean(${button("I have done this")})`)), 30000);
    await again();
    ok(peer.danteLines.lines[0].channels[0].source.channel === 1, "lines: an accepted replacement is to be set up again, though it has a route");
    ok((await panel()).includes("Booth sends it Console mix 1, —"), "lines: and what it is sent is said beside it");
    await browser.navigate("about:blank");
    await browser.navigate(`http://${HERE}:${A.web}/`);
    await until("the page after it", () => browser.evaluate(`Boolean(document.querySelector('#matrix th.blk.dante'))`), 30000);
    await browser.evaluate(`document.getElementById('lines').open = true`);
    await again();
    ok(true, "lines: after a reload it is to be set up still");
    await lockTo(browser, "direct");
    await until("the button is on again", () => browser.evaluate(`!${button("I have done this")}.disabled`));
    await press("I have done this");
    await until("done again", async () => (await tag()) === "");
    // The source goes: red, and why.
    await peer.call("ApplyEndpointCommand", [1, "Stop"]);
    const why = "Booth sends it silence: Console mix does not arrive";
    await until("the line says why it is silent", async () => (await panel()).includes(why), 90000);
    const does = await panel();
    ok(does.includes("Console mix is off. Start it on Booth, or choose another sound in the matrix.") && does.includes("Nothing to do in Dante Controller."), "lines: a source that is gone is said in the panel, with what to start and where");
    await until("over its columns too", async () => (await tag()) === "Silent");
    ok(await browser.evaluate(`document.querySelector('#matrix th.blk.dante').classList.contains('gone')`), "lines: its columns say Silent, in red");
    // At the red crosspoint itself: why, under the pointer.
    const red = await until("the crosspoint is red", () => browser.evaluate(`(() => { const b = document.querySelector('#matrix button.x[aria-pressed="true"][data-col^="o"]'); return b && ['dropouts', 'nosound'].includes(b.dataset.kind) ? true : null; })()`), 30000);
    const redCell = await browser.evaluate(`(() => { const r = document.querySelector('#matrix button.x[aria-pressed="true"][data-col^="o"]').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await browser.move(redCell);
    const tip = await until("the tip", () => browser.evaluate(`document.querySelector('.callout.late')?.textContent ?? null`), 5000);
    ok(red && tip.includes("Console mix"), `lines: a pointer on the red crosspoint says why there ("${tip}")`);
    await browser.move({ x: 5, y: 5 });
    await until("the tip goes", () => browser.evaluate(`!document.querySelector('.callout.late')`), 5000);
    if (SHOTS) await browser.evaluate("window.scrollTo(0, 0)");
    if (SHOTS) await screenshot(browser, join(SHOTS, "dante-lines-fault.png"));
    // The delay is where the other settings of the computer that sends are.
    await lockTo(browser, "direct");
    await browser.evaluate(`window.confirm = () => true`);
    await browser.evaluate(`document.querySelector('#matrix tr.device a.dev, #matrix th.device a.dev:not([href="#lines"])').click()`);
    const ten = `[...document.querySelectorAll('#device .facts button')].find((b) => b.textContent === '10 ms')`;
    await until("the delay on Booth's page", () => browser.evaluate(`Boolean(${ten}) && !${ten}.disabled`));
    await browser.evaluate(`${ten}.click()`);
    await browser.evaluate(`document.getElementById('confirm-yes')?.click()`);
    await until("the delay", () => peer.danteLines?.delay === 10);
    await until("it is marked", () => browser.evaluate(`${ten}.getAttribute('aria-pressed') === 'true'`));
    ok(true, "lines: the delay of all of them is changed on Booth's page, after a question");
    if (SHOTS) await screenshot(browser, join(SHOTS, "dante-lines-delay.png"));
    await browser.evaluate(`location.hash = '#'`);
    await until("the panel again", () => browser.evaluate(`Boolean(${button("Remove")}) && !${button("Remove")}.disabled`));
    await press("Remove");
    await browser.evaluate(`document.getElementById('confirm-yes')?.click()`);
    await until("the line is gone", () => peer.danteLines?.lines.length === 0);
    await until("and its column", () => browser.evaluate(`![...document.querySelectorAll('#matrix thead th')].some((x) => x.textContent.includes('Stage left amp'))`));
    await until("it is offered again", async () => (await browser.evaluate(`document.querySelectorAll('#lines-body .ln select').length`)) === 2);
    ok(true, "lines: removed after a question, its column goes too, and it can be added again");
    await peer.call("ApplyEndpointCommand", [1, "Start"]);
    await until("the source again", () => (peer.streamsSeen ?? []).some((x) => x.name === "Console mix"), 60000);
    // What waits for TAKE is for the line it was planned on, not for the next one.
    await until("it can be", () => browser.evaluate(`!${button("Add")}.disabled`));
    await press("Add");
    const planned = await until("a line to plan on", () => peer.danteLines?.lines[0]);
    const colOf = (l) => `o\u0001${normalUrl(`ws://${HERE}:${A.web}/`)}\u0001${40000 + 8 * (l.number - 1)}`;
    await until("its column", () => browser.evaluate(`Boolean(document.querySelector('#matrix button.x[data-col=${JSON.stringify(colOf(planned))}]'))`));
    ok(planned.number === 2, `lines: the number of the removed line is not given again (${planned.name})`);
    await lockTo(browser, "locked");
    await lockTo(browser, "edit");
    await sleep(1000);
    await settled(browser);
    const cell = await cellAt(browser, "Console mix 2", colOf(planned));
    await settled(browser);
    await browser.click(cell);
    await until("a plan for the line", () => browser.evaluate(`/1/.test(document.getElementById('lock').textContent)`)).catch(async (e) => {
      throw new Error(`${e.message}: ${await browser.evaluate(`document.getElementById('lock').textContent + ' | ' + document.getElementById('status').textContent`)}`);
    });
    // Routed before anybody said that it is set up: to do still.
    await peer.changeLines("setDanteRoute", ["a", planned.uid], ["h", 2], ["s", "Console mix"], ["s", source.origin], ["Q", String((peer.streamsSeen ?? []).find((x) => x.name === "Console mix").sessionId)], ["h", 1]);
    await until("the route is said", async () => (await panel()).includes("Booth sends it —, Console mix 1"), 60000);
    ok((await tag()) === "To do" && (await browser.evaluate(`Boolean(${button("I have done this")})`)), "lines: a route is no word that the device is set up");
    await peer.changeLines("removeDanteLine", ["a", planned.uid]);
    const other = planned.receiver.name.includes("left") ? there[1] : there[0];
    await peer.changeLines("addDanteLine", ["a", other[1].padEnd(32, "0")], ["s", other[0]], ["s", ""], ["h", 2]);
    const next = await until("another line", () => peer.danteLines?.lines.find((l) => l.uid !== planned.uid));
    await sleep(1500);
    await browser.evaluate(`document.getElementById('lock').click()`);
    await sleep(3000);
    ok(next.channels.length === 2 && peer.danteLines.lines[0].channels.every((c) => c.source.channel === 0), "lines: an edit planned for a line that was removed goes to no other line");
    await browser.evaluate(`document.getElementById('cancel')?.click()`);
    await carriedHere(browser, t, { A, peer, web, line: next, press, panel });
  } finally {
    still();
  }
}

/** Two computers on two cables, and the page has both: a Dante device that only the other one finds is on it. */
export async function danteCables(browser, t) {
  const { ok, until, startEngine, checker, freePort, viewport, lockTo, PAGE } = t;
  const [near, far] = ["10.0.1.1", "10.0.2.1"];
  cable([near], 1);
  cable([far], 2);
  const web = await freePort(near);
  const set = [];
  for (const [i, [name, at]] of [["Booth", near], ["Hall", far]].entries()) {
    const card = ["--card", "null", "--domain", "42"];
    const e = await startEngine(`dc${i}`, i ? ["--allow-page", `http://${near}:${web}`, ...card] : ["--page", PAGE, ...card], i ? await freePort(at) : web, { sound: false, name, at });
    const p = await checker(e);
    await p.rename(name);
    set.push([e, p]);
  }
  const still = [await announced(AMPS, near), await announced([["Far amp", "020000fffe000004", "192.0.2.34"]], far)];
  try {
    const finds = (p, name) => (p.devicesFound ?? []).some((d) => d.name === name);
    await until("each finds its own", () => finds(set[0][1], "Stage left amp") && finds(set[1][1], "Far amp"), 60000);
    ok(!finds(set[0][1], "Far amp"), "cables: Booth does not find Far amp");
    await viewport(browser, false);
    await browser.navigate("about:blank");
    await browser.navigate(`http://${near}:${web}/?engine=${encodeURIComponent(set[1][0].ws)}`);
    await until("the page", () => browser.evaluate(`!document.getElementById('lines').hidden`), 30000);
    await browser.evaluate(`document.getElementById('lines').open = true`);
    await lockTo(browser, "direct");
    const row = () => browser.evaluate(`[...document.querySelectorAll('#lines-body .ln')].find((r) => r.querySelector('.who').textContent === 'Far amp')?.innerText.replace(/\\s+/g, ' ') ?? ''`);
    const said = await until("Far amp is a row", row, 30000);
    ok(said === "Far amp Hall finds it on the network, Booth does not", `cables: what only another computer finds is a row, with who finds it and nothing to press ("${said}")`);
    const twice = await browser.evaluate(`document.getElementById('matrix').textContent.includes('Far amp')`);
    ok(!twice, "cables: and it is not in the matrix as well");
    await viewport(browser, true);
    await until("a phone says it too", async () => (await row()).includes("Hall finds it"));
    ok(!(await browser.evaluate(`document.getElementById('lines-body').innerText`)).includes("not added"), "cables: on a phone too, where Add alone says that one is not added");
    await viewport(browser, false);
  } finally {
    still.forEach((stop) => stop());
  }
}

/** Two computers, one with a copy of the lines: the page of it is open when the one that carries them dies, and brings them back; the first returns, and is told to give them up, not to send its old copy. */
async function carriedHere(browser, t, { A, peer, web, line, press, panel }) {
  const { ok, until, startEngine, checker, freePort, firstSend, viewport, lockTo, screenshot, PAGE, SHOTS, temp } = t;
  const stop = async (e, how) => {
    e.child.stoppedByTest = true;
    e.child.kill(how);
    await until("the engine's end", () => e.child.exitCode !== null || e.child.signalCode !== null, 20000);
  };
  const said = (words) => until(words, async () => (await panel()).includes(words), 60000);
  const say = (words) => browser.evaluate(`[...document.querySelectorAll('#lines-body button')].some((b) => b.textContent === ${JSON.stringify(words)} && !b.disabled)`);
  const open = async (at, port) => {
    await viewport(browser, false);
    await browser.navigate("about:blank");
    await browser.navigate(`http://${at}:${port}/`);
    await until("the page", () => browser.evaluate(`Boolean(document.getElementById('lines')) && !document.getElementById('lines').hidden`), 30000);
    await browser.evaluate(`document.getElementById('lines').open = true`);
    await lockTo(browser, "direct");
  };
  /** Presses the button, reads the question, and goes on. */
  const carry = async (words) => {
    await browser.evaluate(`[...document.querySelectorAll('#lines-body button')].find((b) => b.textContent === ${JSON.stringify(words)}).focus()`);
    await press(words);
    const asked = await browser.evaluate(`document.getElementById('confirm-text')?.textContent ?? document.querySelector('dialog[open]')?.textContent ?? ''`);
    await browser.evaluate(`document.getElementById('confirm-yes')?.click()`);
    return asked;
  };
  const HERE_TOO = "Send from this computer";
  await stop(A, "SIGINT");
  await until("the panel says that the engine is gone", async () => /is not reachable: what it sends is not known/.test(await panel()), 60000);
  ok(!(await say("Remove")), "lines: of an engine that is gone no state is given, and nothing can be pressed");
  peer.stop?.();
  const back = await startEngine("DL", ["--page", PAGE, "--domain", "42"], web, { name: "Booth", at: HERE });
  await checker(back).then((x) => until("Booth sends again", () => x.danteLines?.lines[0]?.state === 1, 60000));
  // A copy of its lines on another computer, which has an ID of its own.
  execFileSync("ip", ["addr", "add", `${THERE}/24`, "dev", "eth0"]);
  mkdirSync(join(temp, "DLB"), { recursive: true });
  writeFileSync(join(temp, "DLB", "device-id"), `${"6b".repeat(16)}\n`);
  copyFileSync(join(temp, "DL", "dante.toml"), join(temp, "DLB", "dante.toml"));
  const B = await startEngine("DLB", ["--page", PAGE, "--domain", "42"], await freePort(THERE), { name: "Rack", at: THERE });
  const b = await checker(B);
  await firstSend(b, "Rack mix");
  await open(THERE, B.web);
  await said("The matrix sends to Dante through Booth: keep it on.");
  ok(!(await say(HERE_TOO)), "lines: while Booth sends them, Rack is not offered to");
  await sleep(6000);
  // It dies, with that page open.
  await stop(back, "SIGKILL");
  await until("the way back, on the page that was open", () => say(HERE_TOO), 90000);
  ok(true, "lines: a page that was open when the computer died offers the way back");
  if (SHOTS) await browser.evaluate("window.scrollTo(0, 0)");
  if (SHOTS) await screenshot(browser, join(SHOTS, "dante-lines-carry.png"));
  const named = await until("the alert that names it", () => (b.alerts ?? []).map((x) => x.text).find((x) => x?.includes(HERE_TOO)), 90000).catch(() => "");
  ok(named === "" || (await say(HERE_TOO)), `lines: the button that the alert names is there ("${named}")`);
  const asked = await carry(HERE_TOO);
  ok(asked.includes("what its copy has") && asked.includes(`Anyway Out ${line.number} (`), `lines: the question says what the copy has ("${asked}")`);
  await until("Rack sends the line", () => b.danteLines?.lines[0]?.state === 1, 60000);
  const now = b.danteLines.lines[0];
  ok(now.uid === line.uid && now.group === line.group, `lines: carried on this computer, at the same address (${now.group})`);
  await until("the panel after it", async () => !(await say(HERE_TOO)), 30000);
  const place = await browser.evaluate(`document.activeElement?.tagName`);
  ok(place !== "BODY", `lines: the keyboard has a place once the button is gone (${place})`);
  // Changed on Rack since: another source, and a line more.
  const mix = await until("Rack's own send", () => (b.streamsSeen ?? []).find((x) => x.name === "Rack mix"), 60000);
  await b.changeLines("setDanteRoute", ["a", now.uid], ["h", 1], ["s", mix.name], ["s", mix.origin], ["Q", String(mix.sessionId)], ["h", 1]);
  await b.changeLines("addDanteLine", ["a", "020000fffe000003".padEnd(32, "0")], ["s", "Truck amp"], ["s", ""], ["h", 1]);
  await until("the new line is sent", () => b.danteLines?.lines.length === 2 && b.danteLines.lines.every((l) => l.state === 1), 60000);
  // The first one is switched on again: it still has them, by its old copy.
  const again = await startEngine("DL", ["--page", PAGE, "--domain", "42"], web, { name: "Booth", at: HERE });
  const a = await checker(again);
  await until("Booth stands by", () => a.danteLines?.lines[0]?.state === 5, 60000);
  ok(b.danteLines.lines[0].state === 1, "lines: the one before, back again, does not send beside it");
  await said("Booth has these devices too, and stands by");
  // One column for each, the one of the computer that sends.
  const columns = () => browser.evaluate(`new Set([...document.querySelectorAll('#matrix button.x[data-col]')].map((x) => x.dataset.col).filter((x) => Number(x.split('\\u0001').pop()) >= 40000)).size`);
  const channels = b.danteLines.lines.reduce((n, l) => n + l.channels.length, 0);
  const cols = await until("one column for each channel", async () => ((n) => (n === channels ? n : null))(await columns()), 30000).catch(columns);
  ok(cols === channels, `lines: what both computers have is there once (${cols} columns of ${channels} channels)`);
  // (The page of Booth itself: view/lines/tests.rs. In one namespace its engine finds itself twice.)
  ok(!(await say("Send from Booth")), "lines: the computer that is back is not offered to send its old copy");
  await until("the button for the one that sends", () => say(HERE_TOO), 30000);
  const told = await carry(HERE_TOO);
  ok(told.includes("Rack goes on sending") && told.includes("channel 1: nothing, not Rack mix 1"), `lines: what Booth has otherwise is said ("${told}")`);
  await until("Booth has given them away", () => a.danteLines?.text.includes("Rack sends to the Dante devices"), 60000);
  await sleep(5000);
  const kept = b.danteLines.lines;
  ok(kept.length === 2 && kept.every((l) => l.state === 1) && kept[0].channels[0].source.stream === "Rack mix", "lines: Booth is told to give them up; Rack sends both lines on, with its routes");
  // Removed, a device goes from Booth's copy too: it was said to be one that is not sent.
  const removes = `[...document.querySelectorAll('#lines-body button')].filter((x) => x.textContent === 'Remove' && !x.disabled)`;
  for (const left of [1, 0]) {
    await until("Remove", () => browser.evaluate(`${removes}.length > 0`), 30000);
    await browser.evaluate(`${removes}[0].click()`);
    await browser.evaluate(`document.getElementById('confirm-yes')?.click()`);
    const none = (l) => !b.danteLines.lines.some((x) => x.uid === l.uid);
    await until("both have it no more", () => b.danteLines?.lines.length === left && !a.danteLines?.lines.some(none), 30000);
  }
  await sleep(3000);
  const after = await panel();
  ok(!after.includes("switch it on") && !(await browser.evaluate(`${removes}.length`)), `lines: removed on the page, a device is gone from the copy of the computer that stands by too ("${after}")`);
}
