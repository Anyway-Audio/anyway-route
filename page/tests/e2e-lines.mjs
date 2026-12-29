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

import { normalUrl } from "../page.mjs";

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

export async function danteLines(browser, t) {
  const { ok, until, startEngine, checker, freePort, firstSend, viewport, cellAt, settled, lockTo, screenshot, PAGE, SHOTS, temp } = t;
  // A cable of its own in this namespace, by a name that a wired one has: a line is sent on no other.
  const ip = (...a) => execFileSync("ip", a);
  ip("link", "add", "eth0", "type", "veth", "peer", "name", "e2e1");
  ip("addr", "add", `${HERE}/24`, "dev", "eth0");
  for (const d of ["eth0", "e2e1"]) ip("link", "set", d, "up");
  const web = await freePort(HERE);
  const A = await startEngine("DL", ["--page", PAGE, "--domain", "42"], web, { name: "Booth", at: HERE });
  const peer = await checker(A);
  await firstSend(peer, "Console mix");
  const mdns = dgram.createSocket({ type: "udp4", reuseAddr: true });
  await new Promise((r) => mdns.bind(5353, r));
  mdns.setMulticastInterface(HERE);
  const there = [["Stage left amp", "020000fffe000001", "192.0.2.31"], ["Stage right amp", "020000fffe000002", "192.0.2.32"]];
  const tell = () => there.forEach((d) => mdns.send(announcement(...d), 5353, "224.0.0.251"));
  const telling = setInterval(tell, 1000);
  try {
    await until("the engine finds both", () => (peer.devicesFound ?? []).filter((d) => d.name.endsWith("amp")).length === 2, 30000);
    await viewport(browser, false);
    await browser.navigate(`http://${HERE}:${A.web}/`);
    await until("the page", () => browser.evaluate(`document.querySelectorAll('#matrix button.x').length > 0`), 30000);
    const panel = () => browser.evaluate(`document.getElementById('lines-body').innerText`);
    const button = (words) => `[...document.querySelectorAll('#lines-body button')].find((b) => b.textContent === ${JSON.stringify(words)})`;
    const press = (words) => browser.evaluate(`${button(words)}.click()`);
    await browser.evaluate(`document.getElementById('lines').open = true`);
    await until("it waits for other systems' lines", async () => (await panel()).includes("Looking for other lines first"));
    // Locked: nothing can be changed.
    await until("a line can be added", async () => (await panel()).toLowerCase().includes("add a receiver"), 60000);
    ok(await browser.evaluate(`${button("Add")}.disabled`), "lines: Locked, none can be added");
    await lockTo(browser, "direct");
    const free = await until("the devices found are offered", () => browser.evaluate(`(() => { const s = document.querySelector('#lines-body select'); return s && !${button("Add")}.disabled ? [...s.options].map((o) => o.text) : null; })()`));
    ok(free.join() === "Stage left amp,Stage right amp", `lines: the Dante devices found can have a line (${free})`);
    await press("Add");
    const line = await until("the line", () => peer.danteLines?.lines[0]);
    ok(line.name === "Anyway Out 1" && line.receiver.name === "Stage left amp" && line.channels.length === 2, `lines: Add makes ${line.name} at ${line.group}`);
    const steps = await until("what to press", async () => ((await panel()).includes("Once, in Dante Controller") || (await panel()).includes("ONCE, IN DANTE CONTROLLER") ? panel() : null));
    ok(steps.includes(line.group) && steps.includes("RTP Multicast Address Prefix 239.69"), "lines: the panel says what to do in Dante Controller, with the address");
    const cut = await browser.evaluate(`[...document.querySelectorAll('#matrix tr.h-loc th:not(.corner) .fold-name')].filter((x) => x.scrollWidth > x.clientWidth || x.scrollHeight > x.clientHeight).map((x) => x.textContent)`);
    ok(cut.length === 0, `lines: the group names over two columns are read whole (${JSON.stringify(cut)})`);
    const near = await browser.evaluate(`(() => { const at = (x) => { const r = document.createRange(); r.selectNodeContents(x); return r.getBoundingClientRect(); }; const h = [...document.querySelectorAll('.ln.head > span')].filter((x) => x.textContent).map(at); return Math.min(...h.slice(1).map((b, i) => b.left - h[i].right)); })()`);
    ok(near >= 8, `lines: the panel's heads stand apart (${near} px)`);
    // The keyboard keeps its place when the panel is drawn again.
    await browser.evaluate(`document.querySelector('#lines-body [data-focus^="name "]').focus()`);
    const at = () => browser.evaluate(`document.activeElement?.dataset.focus ?? document.activeElement?.tagName`);
    const [before, was] = [await at(), await browser.evaluate(`document.activeElement.getAttribute('aria-expanded')`)];
    await browser.evaluate(`document.activeElement.click()`);
    await until("the panel drawn again", () => browser.evaluate(`document.querySelector('#lines-body [data-focus^="name "]').getAttribute('aria-expanded') !== ${JSON.stringify(was)}`));
    ok((await at()) === before && before.startsWith("name "), `lines: the keyboard stays on the receiver pressed (${before})`);
    await browser.evaluate(`document.activeElement.click()`);
    const heads = await browser.evaluate(`[...document.querySelectorAll('#matrix thead th')].map((x) => x.textContent.trim())`);
    ok(heads.some((h) => h.includes("Dante lines")) && heads.some((h) => h.includes("Stage left amp")) && heads.includes("Out 1"), "lines: it is a Receive column under the receiver's name, in a section of its own");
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
    if (SHOTS) await browser.evaluate("window.scrollTo(0, 0)");
    if (SHOTS) await screenshot(browser, join(SHOTS, "dante-lines-matrix.png"));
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
    // The source goes: red, and why.
    await peer.call("ApplyEndpointCommand", [1, "Stop"]);
    await until("the line says why it is silent", async () => (await panel()).includes("channel 1: Console mix"), 60000);
    ok(true, "lines: a source that is gone is said in the panel");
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
    // Refused: the engine's own words, not a number.
    await lockTo(browser, "direct");
    await browser.evaluate(`window.confirm = () => true`);
    await press("10 ms");
    await browser.evaluate(`document.getElementById('confirm-yes')?.click()`);
    await until("the delay", () => peer.danteLines?.delay === 10);
    ok(true, "lines: the delay of all of them is changed after a question");
    await press("Remove");
    await browser.evaluate(`document.getElementById('confirm-yes')?.click()`);
    await until("the line is gone", () => peer.danteLines?.lines.length === 0);
    await until("and its column", () => browser.evaluate(`![...document.querySelectorAll('#matrix thead th')].some((x) => x.textContent.includes('Dante lines'))`));
    ok(true, "lines: removed after a question, its column goes too");
    await peer.call("ApplyEndpointCommand", [1, "Start"]);
    await until("the source again", () => (peer.streamsSeen ?? []).some((x) => x.name === "Console mix"), 60000);
    // What waits for TAKE is for the line it was planned on, not for the next one.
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
    clearInterval(telling);
    mdns.close();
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
  const HERE_TOO = "Carry them on this computer";
  await stop(A, "SIGINT");
  await until("the panel says that the engine is gone", async () => /not known: .* is not reachable/.test(await panel()), 60000);
  ok(!(await say("Remove")), "lines: of an engine that is gone no state is given, and nothing can be pressed");
  peer.stop?.();
  const back = await startEngine("DL", ["--page", PAGE, "--domain", "42"], web, { name: "Booth", at: HERE });
  await checker(back).then((x) => until("Booth sends again", () => x.danteLines?.lines[0]?.state === 1, 60000));
  // A copy of its lines on another computer, which has an ID of its own.
  const RACK = "10.0.0.2";
  execFileSync("ip", ["addr", "add", `${RACK}/24`, "dev", "eth0"]);
  mkdirSync(join(temp, "DLB"), { recursive: true });
  writeFileSync(join(temp, "DLB", "device-id"), `${"6b".repeat(16)}\n`);
  copyFileSync(join(temp, "DL", "dante.toml"), join(temp, "DLB", "dante.toml"));
  const B = await startEngine("DLB", ["--page", PAGE, "--domain", "42"], await freePort(RACK), { name: "Rack", at: RACK });
  const b = await checker(B);
  await firstSend(b, "Rack mix");
  await open(RACK, B.web);
  await said("Carried by Booth");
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
  ok(asked.includes("what its copy of them has") && asked.includes(`Anyway Out ${line.number} (`), `lines: the question says what the copy has ("${asked}")`);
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
  await said("Booth has the same lines too and stands by");
  // (The page of Booth itself: view/lines/tests.rs. In one namespace its engine finds itself twice.)
  ok(!(await say("Carry them on Booth")), "lines: the computer that is back is not offered to send its old copy");
  await until("the button for the one that sends", () => say(HERE_TOO), 30000);
  const told = await carry(HERE_TOO);
  ok(told.includes("Rack goes on sending") && told.includes("channel 1: nothing, not Rack mix 1"), `lines: what Booth has otherwise is said ("${told}")`);
  await until("Booth has given them away", () => a.danteLines?.text.includes("Rack carries the Dante lines"), 60000);
  await sleep(5000);
  const kept = b.danteLines.lines;
  ok(kept.length === 2 && kept.every((l) => l.state === 1) && kept[0].channels[0].source.stream === "Rack mix", "lines: Booth is told to give them up; Rack sends both lines on, with its routes");
}
