// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The lock in the browser (e2e.mjs, the scene "take"): Locked, Edit, TAKE and Direct, with real
// engines, a second browser with the page of another engine, and a controller with no page. Every
// step is checked by what the engines are set to, read over connections of its own.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { deviceHash, enablePlan, newSendPlan, normalUrl, outputColKey, pickPlan, portCountPlan, portsOf, routePlan, sendNamePlan, sendsOf, subscriptionsOf } from "../page.mjs";

/** A small generator, the same at every run (E2E_SEED gives another). */
function dice(seed) {
  let x = seed >>> 0 || 1;
  return (n) => {
    x ^= x << 13;
    x >>>= 0;
    x ^= x >>> 17;
    x ^= x << 5;
    x >>>= 0;
    return x % n;
  };
}

/** The page of one engine, in one browser, and what is read from it. */
export function pageOf(browser, t, url) {
  const { cellAt, until, settled } = t;
  const js = (s) => JSON.stringify(s);
  const box = (sel) => browser.evaluate(`(() => { const r = document.querySelector(${js(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, left: r.left, top: r.top, width: r.width }; })()`);
  const p = {
    browser,
    box,
    /** The page opened and every engine of it read; `n`: how many. */
    async open(n, { phone = false, keep = false, width = 1280, height = 1000 } = {}) {
      await t.viewport(browser, phone, width, height);
      if (!keep) await browser.evaluate(`localStorage.clear(); sessionStorage.clear()`).catch(() => {});
      await browser.navigate(url);
      await p.read(n);
    },
    read: (n) =>
      until(`${n} engines read`, async () => {
        const said = await browser.evaluate(`[...document.querySelectorAll('#matrix th.device')].map((t) => t.title)`);
        return said.length === n && said.every((x) => x && !x.includes("being read") && !x.includes("not reachable"));
      }, 40000),
    /** The button's word, whether it is grey, the line, and what stands beside it. */
    lock: () =>
      browser.evaluate(`(() => { const l = document.getElementById('lock'), s = document.getElementById('status'), c = document.getElementById('cancel'), m = [...document.querySelectorAll('#more, #direct')].find((b) => !b.hidden);
        return { word: l.textContent, off: l.getAttribute('aria-disabled') === 'true', kind: l.className, line: s.textContent, bad: s.classList.contains('bad'), cancel: !c.hidden, more: m ? m.textContent : '' }; })()`),
    word: async () => (await p.lock()).word,
    says: (word, ms) => until(`the button says ${word}`, async () => ((await p.word()) === word ? true : Promise.reject(new Error(js([await p.lock(), p.last])))), ms),
    /** A press with the mouse on the button, as a person's. */
    async press(ms = 0) {
      const at = await box("#lock");
      await browser.move(at);
      await browser.mouseDown(at);
      if (ms) await sleep(ms);
      await browser.mouseUp(at);
    },
    /** A press on the crosspoint of `row` (a stream's "name channel") and `col`. */
    async cell(row, col) {
      await settled(browser);
      const at = await cellAt(browser, row, col);
      await settled(browser);
      await browser.click(at);
      p.last = await browser.evaluate(`document.getElementById('status').textContent`);
    },
    /** The marks in the grid, "row > column kind", sorted; and the crosspoints that are on. */
    marks: () => browser.evaluate(`[...document.querySelectorAll('#matrix button.x')].filter((b) => /^(coming|going|refused)$/.test(b.dataset.kind ?? '')).map((b) => b.title.split(':')[0] + ' ' + b.dataset.kind).sort()`),
    on: () => browser.evaluate(`[...document.querySelectorAll('#matrix button.x[aria-pressed="true"]')].map((b) => b.title.split(':')[0]).sort()`),
    list: () => browser.evaluate(`(() => { const s = ['trace', 'sheet'].map((id) => document.getElementById(id)).find((n) => !n.hidden); return s ? { in: s.id, text: s.innerText.replace(/\\s+/g, ' ') } : null; })()`),
    /** What the list says will be done, line by line: {device, out, what, also}; none of those in red. */
    planned: () => browser.evaluate(`(() => { const out = []; let device = ''; for (const n of document.querySelectorAll('#trace-body h3, #trace-body ol.steps > li')) { if (n.tagName === 'H3') { device = n.textContent; continue; } if (n.querySelector('.problem') || !n.querySelector('button.mk')) continue; const lines = [...n.querySelectorAll('.s')].map((x) => x.textContent); out.push({ device, out: n.querySelector('.k').textContent, what: n.children[1].textContent, also: (lines.find((x) => x.startsWith('also starts: ')) ?? '').slice(13).split(', ').filter(Boolean) }); } return out; })()`),
  };
  return p;
}

/** What the line says while the page is Locked and has nothing else to say. */
export const BEGIN = "Press LOCKED to edit";

/** The scene. `t`: e2e.mjs's own tools. */
export async function takes(browser, t) {
  const { ok, until, startEngine, checker, freePort, PAGE, screenshot, SHOTS } = t;
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const [aWeb, bWeb] = [await freePort(), await freePort()];
  const allow = [aWeb, bWeb].flatMap((w) => ["--allow-page", `http://127.0.0.1:${w}`]);
  const A = await startEngine("Console", ["--page", PAGE, ...allow], aWeb, { name: "Console" });
  const B = await startEngine("Stagebox", ["--page", PAGE, ...allow], bWeb, { name: "Stagebox A" });
  const C = await startEngine("Amp", [...allow], null, { name: "Front fill amp" });
  const all = [A, B, C];
  const peers = [];
  for (const e of all) peers.push(await checker(e));
  const [ca, cb, cc] = peers;
  const make = async (peer, name) => {
    for (const op of newSendPlan(peer, name, [1, 2]).ops) await peer.call(op.method, op.args);
    await until(`the send ${name}`, () => sendsOf(peer.snapshot()).some((x) => x.name === name));
  };
  await make(ca, "Mix");
  await make(cb, "Stage");
  await make(cb, "Vox");
  const key = (e) => normalUrl(e.ws);
  const col = (e, out) => outputColKey(key(e), out);
  /** What an engine's output is set to: "Mix 1", or "off". */
  const set = (peer, out) => {
    const l = subscriptionsOf(peer.snapshot()).flatMap((s) => s.map.filter(([, p]) => p.Index === out).map(([ch]) => `${s.name} ${ch}`));
    return l.join(" + ") || "off";
  };
  const every = () => peers.flatMap((p) => [set(p, 1), set(p, 2)]);
  /** Somebody else's change: a controller with no page. */
  const other = async (peer, name, channel, output, on = true) => {
    const plan = routePlan(peer.snapshot(), { name, channel, output }, on);
    if (plan.error) throw new Error(plan.error);
    for (const op of plan.ops) await peer.call(op.method, op.args);
    await until("their change", () => (set(peer, output) === `${name} ${channel}`) === on);
  };
  const clear = async () => {
    for (const p of peers) for (const s of subscriptionsOf(p.snapshot())) await p.call("DeleteEndpoint", [s.id]);
    await until("no routes", () => every().every((x) => x === "off"));
  };
  const others = (mine) => all.filter((e) => e !== mine).map((e) => `engine=${encodeURIComponent(e.ws)}`).join("&");
  const url = `http://127.0.0.1:${aWeb}/?${others(A)}`;
  const page = pageOf(browser, t, url);
  const said = async (peer, w, what) => ok(await until(what, () => same(every(), w)).catch(() => false), `take: ${what} (${JSON.stringify(every())})`);
  const NOTHING = ["off", "off", "off", "off", "off", "off"];

  // --- Locked, Edit, TAKE
  await other(ca, "Stage", 1, 1);
  await page.open(3);
  let l = await page.lock();
  ok(l.word === "Locked" && !l.cancel && l.more === "" && l.line === BEGIN && !l.bad, `take: the page opens Locked (${JSON.stringify(l)})`);
  await page.cell("Vox 1", col(A, 2));
  await sleep(400);
  ok(same(every(), ["Stage 1", ...NOTHING.slice(1)]) && (await page.list())?.text.startsWith("Trace"), "take: Locked, a press looks and changes nothing");
  await browser.evaluate(`document.getElementById('trace-close').click()`);
  const width = (await page.box("#lock")).width;
  await page.press();
  await page.says("Edit");
  l = await page.lock();
  ok(l.line === "Edits wait for TAKE" && l.more === "Direct" && !l.cancel, `take: a press unlocks to Edit (${JSON.stringify(l)})`);
  await page.cell("Vox 1", col(A, 1));
  await page.cell("Mix 2", col(B, 2));
  await page.cell("Vox 2", col(C, 1));
  await sleep(500);
  l = await page.lock();
  ok(l.word === "Take 3" && l.line === "Vox 2 → Front fill amp Out 1" && same(every(), ["Stage 1", ...NOTHING.slice(1)]), `take: three edits wait, and nothing has changed at any engine (${JSON.stringify([l, every()])})`);
  const planned = ["Mix 2 → Stagebox A Out 2 coming", "Stage 1 → Console Out 1 going", "Vox 1 → Console Out 1 coming", "Vox 2 → Front fill amp Out 1 coming"];
  ok(same(await page.marks(), planned), `take: the grid shows them, what goes off with what comes on (${JSON.stringify(await page.marks())})`);
  const listed = await page.list();
  ok(listed?.in === "trace" && listed.text.startsWith("3 planned CANCEL Nothing changes until TAKE. CONSOLE OUT 1 Vox · 1 In 1 Previous: Stage · 1 In 1"), `take: the list stands beside the grid (${JSON.stringify(listed)})`);
  const spoken = await browser.evaluate(`[...document.querySelectorAll('#matrix button.x')].filter((b) => b.title !== b.getAttribute('aria-label')).map((b) => b.getAttribute('aria-label'))`);
  ok(spoken.length === 4 && spoken.some((x) => /^Vox 1 → Console Out 1: off, planned on$/.test(x)) && spoken.some((x) => /^Stage 1 → Console Out 1: on, .*, planned off$/.test(x)), `take: a crosspoint's name says what is planned (${JSON.stringify(spoken)})`);
  ok((await page.box("#lock")).width === width, "take: the button is as wide whatever it says");
  // One dropped by a press on it, one by its mark in the list; and planned again.
  await page.cell("Vox 2", col(C, 1));
  await page.says("Take 2");
  ok((await page.lock()).line.endsWith("· dropped"), "take: an edit pressed again is dropped");
  await browser.evaluate(`document.querySelector('#trace button.mk[aria-label^="Drop: Mix 2 → Stagebox A"]').click()`);
  await page.says("Take 1");
  await page.cell("Mix 2", col(B, 2));
  await page.cell("Vox 2", col(C, 1));
  await page.says("Take 3");
  // Held while edits wait: refused, in words, and it is no take.
  await page.press(800);
  l = await page.lock();
  ok(l.word === "Take 3" && l.line === "3 wait: TAKE or CANCEL first" && set(cc, 1) === "off", `take: held while edits wait it is refused (${JSON.stringify(l)})`);
  // Carried out, by a double press: one take, and locked.
  const at = await page.box("#lock");
  await browser.click(at);
  await browser.click(at);
  await said(ca, ["Vox 1", "off", "off", "Mix 2", "Vox 2", "off"], "TAKE carries all three out");
  await until("the result", async () => /^3 taken \d\d:\d\d$/.test((await page.lock()).line));
  l = await page.lock();
  ok(l.word === "Locked" && !l.cancel && (await page.marks()).length === 0, `take: and the page is locked, a double press too (${JSON.stringify(l)})`);
  await until("the page shows them", async () => same(await page.on(), ["Mix 2 → Stagebox A Out 2", "Vox 1 → Console Out 1", "Vox 2 → Front fill amp Out 1"]));
  ok(true, "take: what is shown is what is set");
  // CANCEL.
  await sleep(900);
  await page.press();
  await page.cell("Vox 1", col(A, 1));
  await page.cell("Mix 1", col(A, 2));
  await page.says("Take 2");
  await t.pressOn(browser, "#trace-close");
  await page.says("Locked");
  ok((await page.lock()).line === "2 cancelled" && (await page.marks()).length === 0 && set(ca, 1) === "Vox 1", "take: CANCEL drops all and locks");

  // --- somebody else changes what is planned
  await page.press();
  await page.cell("Stage 2", col(A, 1));
  await page.cell("Stage 2", col(B, 1));
  await page.says("Take 2");
  const down = await page.box("#lock");
  await browser.move(down);
  await browser.mouseDown(down);
  await other(ca, "Mix", 2, 1);
  await until("the count changed", async () => (await page.marks()).some((m) => m.endsWith("refused")));
  await browser.mouseUp(down);
  await sleep(500);
  l = await page.lock();
  ok(set(cb, 1) === "off" && l.word === "Take 1" && l.bad && l.line === "Console Out 1 changed since", `take: the count changed under the press: no take, and it says what changed (${JSON.stringify(l)})`);
  await sleep(900);
  await page.press();
  await said(cb, ["Mix 2", "off", "Stage 2", "Mix 2", "Vox 2", "off"], "their change stands, the rest is taken");
  l = await until("the result", async () => ((l) => l.bad && l)(await page.lock()));
  const not = await page.list();
  ok(/^1 of 2 taken/.test(l.line) && /NOT TAKEN OUT 1 Console ← Stage · 2 In 2 Console Out 1 changed since Current: Mix · 2 In 2 TAKEN 1 OUT 1 Stagebox A ← Stage · 2 In 2 Previous: none PLAN AGAIN/.test(not?.text), `take: the list opens and says which was not taken, why, and what plays now (${JSON.stringify([l.line, not])})`);
  await t.pressOn(browser, "#trace p.tools button");
  await page.says("Take 1");
  await sleep(900);
  await page.press();
  await said(ca, ["Stage 2", "off", "Stage 2", "Mix 2", "Vox 2", "off"], "planned again, it is taken");

  // --- a send renamed: its edit is not carried out by the old name
  await sleep(900);
  await page.press();
  await page.cell("Vox 1", col(B, 1));
  const vox = sendsOf(cb.snapshot()).find((x) => x.name === "Vox");
  for (const op of sendNamePlan(cb, vox.id, "Choir").ops) await cb.call(op.method, op.args);
  await until("the edit out", async () => (await page.lock()).word === "Take 0", 40000);
  l = await page.lock();
  ok(l.off && l.bad && set(cb, 1) === "Stage 2", `take: a send that went is said, and not taken (${JSON.stringify(l)})`);
  await t.lockTo(browser, "locked");
  for (const op of sendNamePlan(cb, vox.id, "Vox").ops) await cb.call(op.method, op.args);
  await sleep(1000);
  await until("Vox back", () => browser.evaluate(`[...document.querySelectorAll('#matrix tr.group .fold-name')].some((x) => x.textContent === 'Vox')`), 40000);

  // --- a reload, and the page's own engine lost, with edits waiting
  await clear();
  await page.press();
  await page.cell("Vox 1", col(A, 1));
  await page.cell("Mix 1", col(C, 2));
  await page.says("Take 2");
  await page.open(3, { keep: true });
  await page.says("Take 2");
  ok(same(await page.marks(), ["Mix 1 → Front fill amp Out 2 coming", "Vox 1 → Console Out 1 coming"]) && same(every(), NOTHING), "take: a reload keeps the edits");
  A.child.stoppedByTest = true;
  A.child.kill("SIGINT");
  await until("TAKE grey", async () => (await page.lock()).off, 40000);
  l = await page.lock();
  await page.press();
  await sleep(500);
  ok(l.word === "Take 2" && same(every().slice(2), NOTHING.slice(2)), `take: with the page's engine lost the edits stay and TAKE waits (${JSON.stringify(l)})`);
  A.child = (await startEngine("Console", ["--page", PAGE, ...allow], aWeb, { name: "Console" })).child;
  await until("TAKE again", async () => ((l) => !l.off && l.word === "Take 2")(await page.lock()), 60000);
  await sleep(900);
  await page.press();
  await said(ca, ["Vox 1", "off", "off", "off", "off", "Mix 1"], "back, both are taken");

  // --- a device of the plan that goes away, and one that does not answer the take
  await sleep(900);
  await page.press();
  await page.cell("Stage 1", col(B, 1));
  await page.cell("Stage 2", col(C, 1));
  await page.says("Take 2");
  C.child.kill("SIGSTOP");
  await sleep(300);
  await page.press();
  await until("Stagebox A's part", () => set(cb, 1) === "Stage 1");
  ok((await page.word()) === "Locked", "take: locked while an engine has not answered");
  l = await until("the result", async () => ((l) => l.bad && l)(await page.lock()), 60000);
  const gone = await page.list();
  ok(/^1 of 2 taken/.test(l.line) && /NOT TAKEN OUT 1 Front fill amp ← Stage · 2 In 2/.test(gone?.text) && !/Current: /.test(gone.text), `take: one engine did not answer: it is named, and nothing is said of what it plays (${JSON.stringify([l.line, gone])})`);
  if (SHOTS) await screenshot(browser, join(SHOTS, "take-part-failed.png"));
  C.child.kill("SIGCONT");
  await page.read(3);
  // What it does with the calls it finds on waking is its own: the page says what is so, once it
  // has read the device again.
  const woke = Date.now();
  const saysNow = async () => ((x) => (set(cc, 1) === "Stage 2" ? !x : /Current: off/.test(x?.text ?? "")))(await page.list());
  await until("the page says it", saysNow, 20000).catch(() => {});
  console.log(`     said ${Date.now() - woke} ms after it was read`);
  await sleep(300);
  const then = await page.list();
  ok(set(cc, 1) === "Stage 2" ? !then : /Current: off/.test(then?.text ?? ""), `take: when it answers again the page says what it plays (${JSON.stringify([set(cc, 1), then])})`);
  await browser.evaluate(`{ const b = document.getElementById('trace-close'); if (b.offsetParent) b.click(); }`);
  await t.lockTo(browser, "locked");
  await clear();
  await page.press();
  await page.cell("Stage 1", col(B, 1));
  await page.cell("Stage 2", col(C, 1));
  C.child.stoppedByTest = true;
  C.child.kill("SIGINT");
  await until("out of the count", async () => (await page.word()) === "Take 1", 60000);
  l = await page.lock();
  ok(l.bad && l.line === "Front fill amp is not reachable", `take: a device that stays away leaves the count and is named (${JSON.stringify(l)})`);
  C.child = (await startEngine("Amp", allow, C.web, { name: "Front fill amp" })).child;
  await until("back in the count", async () => ((l) => l.word === "Take 2" && !l.off)(await page.lock()), 60000);
  await sleep(900);
  await page.press();
  await said(cb, ["off", "off", "Stage 1", "off", "Stage 2", "off"], "back in time, it is taken with the others");

  // --- another device at the address of one that is planned, by the same name: another ID
  await clear();
  await sleep(900);
  await page.press();
  await page.cell("Stage 1", col(B, 1));
  await page.cell("Stage 2", col(C, 1));
  await page.says("Take 2");
  const swap = async (label, name = "Front fill amp") => {
    C.child.stoppedByTest = true;
    C.child.kill("SIGINT");
    await until("the engine stopped", () => C.child.exitCode !== null || C.child.signalCode !== null, 20000);
    C.child = (await startEngine(label, allow, C.web, { name })).child;
    const aid = cc.deviceInfo?.aid;
    await until("read here", () => cc.reachable && !cc.snapshot().endpointsStale && (label === "Amp") === (cc.deviceInfo.aid === ampId), 40000).catch((e) => {
      throw new Error(`${e.message} (${aid}, ${cc.deviceInfo?.aid}, ${ampId})`);
    });
  };
  const ampId = cc.deviceInfo.aid;
  await swap("Spare");
  await until("the page has read it", async () => ((l) => !l.off && l.line === "Front fill amp is another device now")(await page.lock()), 60000).catch(() => {});
  l = await page.lock();
  ok(l.word === "Take 1" && l.line === "Front fill amp is another device now", `take: another device at the address is a red cross (${JSON.stringify(l)})`);
  await sleep(900);
  await page.press();
  await said(cc, ["off", "off", "Stage 1", "off", "off", "off"], "and nothing is set on it");
  await sleep(500);
  await swap("Amp");
  await page.read(3);
  await browser.evaluate(`{ const b = document.getElementById('trace-close'); if (b.offsetParent) b.click(); }`);
  await t.lockTo(browser, "locked");

  // --- the planned channel gets another input
  const carry = async (peer, plan) => {
    if (plan.error) throw new Error(plan.error);
    for (const op of plan.ops) await peer.call(op.method, op.args);
  };
  const inputs = (peer, name) => sendsOf(peer.snapshot()).find((x) => x.name === name).inputs;
  const input = async (peer, name, k, i) => {
    await carry(peer, pickPlan(peer.snapshot(), sendsOf(peer.snapshot()).find((x) => x.name === name).id, k, i));
    await until("its input", () => inputs(peer, name)[k - 1] === i);
  };
  await clear();
  await sleep(900);
  await page.press();
  await page.cell("Vox 1", col(A, 1));
  await page.cell("Vox 2", col(C, 1));
  await page.says("Take 2");
  await input(cb, "Vox", 1, 2);
  await page.says("Take 1");
  l = await page.lock();
  ok(l.bad && l.line === "In 1 changed since" || l.line === "Vox 1 changed since", `take: a channel with another input is a red cross (${JSON.stringify(l)})`);
  await sleep(900);
  await page.press();
  await said(ca, ["off", "off", "off", "off", "Vox 2", "off"], "and is not taken");
  await browser.evaluate(`{ const b = document.getElementById('trace-close'); if (b.offsetParent) b.click(); }`);
  await input(cb, "Vox", 1, 1);

  // --- a stopped subscription is started whole: said before, in the list and in Direct
  const turn = async (peer, name, on) => {
    const s = subscriptionsOf(peer.snapshot()).find((x) => x.name === name);
    await carry(peer, enablePlan(peer.snapshot(), s.id, on));
    await until(on ? "started" : "stopped", () => subscriptionsOf(peer.snapshot()).find((x) => x.id === s.id)?.on === on);
  };
  const isOn = (peer, name) => subscriptionsOf(peer.snapshot()).find((x) => x.name === name)?.on;
  for (const direct of [false, true]) {
    await t.lockTo(browser, "locked");
    await clear();
    await other(ca, "Stage", 1, 1);
    await other(ca, "Stage", 2, 2);
    await turn(ca, "Stage", false);
    await until("the page has read it", () => browser.evaluate(`[...document.querySelectorAll('#matrix button.x[aria-pressed="true"]')].length === 2 && [...document.querySelectorAll('#matrix button.x[aria-pressed="true"]')].every((b) => b.dataset.kind !== 'playing')`));
    await sleep(900);
    await t.lockTo(browser, direct ? "direct" : "edit");
    await page.cell("Stage 2", col(A, 1));
    if (!direct) {
      await page.says("Take 1");
      const li = await page.planned();
      ok(same(li, [{ device: "Console", out: "Out 1", what: "Stage · 2 In 2", also: ["Out 2"] }]) && !isOn(ca, "Stage"), `take: the list says what a stopped subscription brings, before the take (${JSON.stringify(li)})`);
      if (SHOTS) await screenshot(browser, join(SHOTS, "take-also-starts.png"));
      await page.press();
    }
    await said(ca, ["Stage 2", "Stage 2", "off", "off", "off", "off"], "it is taken");
    await until("both play", () => isOn(ca, "Stage"));
    if (direct) await until("said", async () => (await page.lock()).line.endsWith("also starts Out 2")).catch(() => {});
    l = await page.lock();
    ok(!direct || l.line.endsWith("also starts Out 2"), `take: ${direct ? "in Direct the line says it" : "and starts it"} (${JSON.stringify(l.line)})`);
  }
  await t.lockTo(browser, "locked");
  await clear();

  // --- two devices renamed crosswise: the list says each by the name it has now
  await sleep(900);
  await page.press();
  await page.cell("Mix 1", col(A, 1));
  await page.cell("Stage 2", col(B, 1));
  await page.says("Take 2");
  const rename = async (one, two) => {
    const [n1, n2] = [one.identity.name, two.identity.name];
    await one.rename(n2);
    await two.rename(n1);
  };
  await rename(ca, cb);
  const crossed = [
    { device: "Console", out: "Out 1", what: "Stage · 2 In 2", also: [] },
    { device: "Stagebox A", out: "Out 1", what: "Mix · 1 In 1", also: [] },
  ];
  await until("the names of now", async () => same(await page.planned(), crossed)).catch(() => {});
  ok(same(await page.planned(), crossed), `take: renamed crosswise, the list has the names of now (${JSON.stringify(await page.planned())})`);
  await rename(ca, cb);
  await t.lockTo(browser, "locked");

  // --- a send's input picked on the device page: in Edit it is asked first, in Direct it is at once
  const device = async (e) => {
    await browser.evaluate(`location.hash = ${JSON.stringify(deviceHash("engine", key(e)))}`);
    await until("its page", () => browser.evaluate(`Boolean(document.querySelector('#device select[data-edit="send-pick"]'))`));
  };
  /** Picks input `i` for channel `k` of the send `id`, as a person's choice raises it. */
  const choose = async (id, k, i) => {
    await until("the select", () => browser.evaluate(`(() => { const s = document.querySelector('#device select[data-edit="send-pick"][data-id="${id}"][data-k="${k}"]'); if (!s || s.disabled) return false; s.focus(); s.value = '${i}'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`));
    await sleep(300);
  };
  const asks = (id) => browser.evaluate(`(() => { const q = document.getElementById('pick-dup'), s = document.querySelector('#device select[data-edit="send-pick"][data-id="${id}"][data-k="1"]'); return { words: q ? q.innerText.replace(/\\s+/g, ' ').trim() : '', value: s?.value, focus: document.activeElement?.dataset.edit ?? '' }; })()`);
  const answer = (word) => t.pressOn(browser, `#device button[data-edit="pick-${word}"]`);
  const idOf = (peer, name) => sendsOf(peer.snapshot()).find((x) => x.name === name).id;
  const mix = idOf(ca, "Mix");
  await t.lockTo(browser, "edit");
  await device(A);
  await choose(mix, 1, 2);
  await sleep(500);
  let q = await asks(mix);
  ok(/^Changes the sound now change cancel$/i.test(q.words) && q.value === "2" && q.focus === "pick-cancel" && inputs(ca, "Mix")[0] === 1, `pick: in Edit it is asked first, and nothing has changed (${JSON.stringify(q)})`);
  if (SHOTS) await screenshot(browser, join(SHOTS, "pick-asked.png"));
  await sleep(900);
  await answer("cancel");
  q = await asks(mix);
  ok(q.words === "" && q.value === "1" && q.focus === "send-pick" && inputs(ca, "Mix")[0] === 1, `pick: Cancel leaves it as it was (${JSON.stringify(q)})`);
  await choose(mix, 1, 2);
  await browser.evaluate(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
  q = await asks(mix);
  ok(q.words === "" && inputs(ca, "Mix")[0] === 1 && (await browser.evaluate(`!document.getElementById('device').hidden`)), "pick: so does Escape, and the page stays open");
  await choose(mix, 1, 2);
  await sleep(900);
  await answer("change");
  await until("changed", () => inputs(ca, "Mix")[0] === 2);
  await until("drawn", async () => ((x) => x.words === "" && x.value === "2")(await asks(mix)));
  ok(true, "pick: Change makes it");
  // Somebody else changes it while it is asked; the lock closes.
  await choose(mix, 1, 1);
  ok((await asks(mix)).words !== "", "pick: asked again");
  await input(ca, "Mix", 1, 1);
  await until("the question gone", async () => (await asks(mix)).words === "");
  await choose(mix, 1, 2);
  await browser.evaluate(`document.getElementById('lock').click()`);
  await page.says("Locked");
  await until("the question gone", async () => ((x) => x.words === "" && x.value === "1")(await asks(mix)));
  ok(inputs(ca, "Mix")[0] === 1, "pick: changed since, or locked, the question goes and nothing is changed");
  await t.lockTo(browser, "direct");
  await choose(mix, 1, 2);
  await until("changed", () => inputs(ca, "Mix")[0] === 2);
  ok((await asks(mix)).words === "", "pick: in Direct it is at once");
  // Off and received by nobody, no word is needed; off and received, it is.
  await t.lockTo(browser, "locked");
  await sleep(900);
  await t.lockTo(browser, "edit");
  const power = async (on) => {
    await carry(ca, enablePlan(ca.snapshot(), mix, on));
    await until(on ? "sending" : "off", () => (ca.sendStates.find((x) => x.id === mix)?.fine !== 0) === on);
    await until("drawn", () => browser.evaluate(`document.querySelector('#device input[data-edit="send-on"][data-id="${mix}"]')?.checked === ${on}`));
  };
  await power(false);
  await choose(mix, 1, 1);
  await until("changed", () => inputs(ca, "Mix")[0] === 1);
  ok((await asks(mix)).words === "", "pick: a send that is off, received by nobody, is changed without a word");
  await other(cc, "Mix", 1, 1);
  await sleep(1500);
  await choose(mix, 1, 2);
  await sleep(500);
  ok((await asks(mix)).words !== "" && inputs(ca, "Mix")[0] === 1, "pick: off, but somebody receives it: asked");
  await sleep(900);
  await answer("cancel");
  await power(true);
  await clear();
  // Another device at the address while it is asked, with a send of the same name and number.
  await make(cc, "Fill");
  await swap("Spare");
  if (!sendsOf(cc.snapshot()).some((x) => x.name === "Fill")) await make(cc, "Fill");
  const fill = idOf(cc, "Fill");
  await swap("Amp");
  await page.read(3).catch(() => {});
  await t.lockTo(browser, "edit");
  await device(C);
  await until("its own device", () => idOf(cc, "Fill") !== undefined);
  await choose(idOf(cc, "Fill"), 1, 2);
  ok((await asks(idOf(cc, "Fill"))).words !== "", "pick: asked on the amp");
  await swap("Spare");
  await until("the question gone", async () => (await asks(fill)).words === "", 40000);
  ok(inputs(cc, "Fill")[0] === 1, "pick: another device at the address: the question goes");
  for (const [label, on] of [["Spare", true], ["Amp", false]]) {
    if (!on) await swap(label);
    await cc.call("DeleteEndpoint", [idOf(cc, "Fill")]);
  }
  await browser.evaluate(`location.hash = ''`);
  await t.lockTo(browser, "locked");

  // --- narrow: no list beside the grid; the red words stand beside the button, wherever one scrolls
  await page.open(3, { width: 900 });
  await page.press();
  await page.cell("Mix 1", col(A, 1));
  await page.cell("Mix 2", col(C, 2));
  await page.says("Take 2");
  const beside = () => browser.evaluate(`(() => { const n = document.getElementById('lock-bad'), r = n.getBoundingClientRect(), l = document.getElementById('lock').getBoundingClientRect(), h = document.querySelector('header.top').getBoundingClientRect(); return { words: n.textContent, shown: r.width > 20 && r.right <= l.left && l.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight, high: h.height, cut: n.scrollWidth > n.clientWidth }; })()`);
  const quiet = await beside();
  await other(ca, "Stage", 1, 1);
  await page.says("Take 1");
  await browser.evaluate(`document.body.style.minHeight = '3000px'; document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 400)`);
  await sleep(300);
  const red = await beside();
  if (SHOTS) await screenshot(browser, join(SHOTS, "take-narrow-red.png"), { x: 0, y: 0, width: 900, height: 700 });
  ok(quiet.words === "" && red.words === "Console Out 1 changed since" && red.shown && !red.cut && red.high === quiet.high, `take: at 900 px the red words stand beside the button, in sight, and move nothing (${JSON.stringify([quiet, red])})`);
  for (const [width, there] of [[700, true], [1199, true], [1200, false]]) {
    await t.viewport(browser, false, width);
    const b = await beside();
    if (SHOTS) await screenshot(browser, join(SHOTS, `take-narrow-${width}.png`), { x: 0, y: 0, width, height: 300 });
    ok(b.shown === there && b.high === quiet.high, `take: and at ${width} px ${there ? "too" : "the list stands open instead"} (${JSON.stringify(b)})`);
  }
  await t.viewport(browser, false, 900);
  await browser.evaluate(`document.body.style.minHeight = ''; window.scrollTo(0, 0)`);
  // List opened and closed: what goes wrong after it is said all the same, and a grey TAKE says why.
  await t.lockTo(browser, "locked");
  await clear();
  await sleep(900);
  await page.press();
  await page.cell("Mix 1", col(A, 1));
  await page.cell("Mix 2", col(B, 1));
  await page.cell("Stage 1", col(C, 1));
  await page.says("Take 3");
  await sleep(900);
  await browser.evaluate(`document.getElementById('more').click()`);
  ok((await page.list())?.in === "sheet", "why: the list is a sheet at 900 px");
  await browser.evaluate(`document.getElementById('sheet-close').click()`);
  await other(ca, "Stage", 1, 1);
  await page.says("Take 2");
  l = await page.lock();
  ok(l.bad && l.line === "Console Out 1 changed since", `why: a fault after the list was opened is said (${JSON.stringify(l)})`);
  await browser.evaluate(`document.getElementById('more').click()`);
  await browser.evaluate(`document.getElementById('sheet-close').click()`);
  await sleep(1200);
  l = await page.lock();
  ok(!l.bad && !l.off, `why: seen, it is not said again (${JSON.stringify(l)})`);
  C.child.stoppedByTest = true;
  C.child.kill("SIGINT");
  await until("TAKE grey", async () => ((x) => x.off && x.line.startsWith("Front"))(await page.lock()), 40000).catch(() => {});
  l = await page.lock();
  ok(l.word === "Take 2" && l.off && l.bad && l.line === "Front fill amp is not reachable", `why: a grey TAKE says why (${JSON.stringify(l)})`);
  await browser.evaluate(`document.getElementById('more').click()`);
  const waits = (await page.list())?.text;
  ok(/OUT 1 Stage · 1 In 1 Front fill amp is not reachable/.test(waits), `why: and the list does at its line (${waits})`);
  if (SHOTS) await screenshot(browser, join(SHOTS, "why-waits.png"), { x: 0, y: 0, width: 900, height: 700 });
  await browser.evaluate(`document.getElementById('sheet-close').click()`);
  await sleep(300);
  l = await page.lock();
  ok(l.off && l.bad, `why: while it is grey the reason stays, seen or not (${JSON.stringify(l)})`);
  await until("out of the count", async () => ((x) => x.word === "Take 1" && !x.off)(await page.lock()), 20000);
  ok(true, "why: after 10 s it holds the others no longer");
  C.child = (await startEngine("Amp", allow, C.web, { name: "Front fill amp" })).child;
  await page.read(3);
  await until("read here", () => cc.reachable && !cc.snapshot().endpointsStale, 40000);
  // One take waits for a device that does not answer: the next says so, and what failed is kept.
  await t.lockTo(browser, "locked");
  await clear();
  await sleep(900);
  await page.press();
  await page.cell("Stage 1", col(C, 1));
  await page.cell("Stage 1", col(B, 1));
  await page.says("Take 2");
  await sleep(900);
  C.child.kill("SIGSTOP");
  await page.press();
  await until("Stagebox A's part", () => set(cb, 1) === "Stage 1");
  // Reloaded in the middle of it: the counts are those of the whole take.
  await browser.navigate(url);
  await until("the result", async () => /taken/.test((await page.lock()).line), 40000);
  await until("the count", async () => (await page.lock()).line.startsWith("1 of 2 taken")).catch(() => {});
  l = await page.lock();
  ok(l.bad && l.line.startsWith("1 of 2 taken"), `why: after a reload in the middle of a take the counts are true (${JSON.stringify(l)})`);
  C.child.kill("SIGCONT");
  await page.open(3, {});
  await until("read here", () => cc.reachable && !cc.snapshot().endpointsStale, 40000);
  await t.lockTo(browser, "locked");
  await clear();
  await sleep(900);
  await page.press();
  await page.cell("Stage 1", col(C, 1));
  await page.says("Take 1");
  await sleep(900);
  // It answers whether it is there, and then not to the call: lost on its way.
  await browser.evaluate(`(() => {
    const real = WebSocket.prototype.send;
    let its = null;
    WebSocket.prototype.send = function (d) { if (this === its) return; if (!its && this.url.includes(':${C.web}/')) its = this; real.call(this, d); };
  })()`);
  await page.press();
  await sleep(1000);
  await page.press();
  await page.cell("Mix 1", col(A, 1));
  await sleep(1000);
  l = await page.lock();
  ok(l.off && l.line === "The last TAKE waits for Front fill amp", `why: while the take before waits, TAKE is grey and says for whom (${JSON.stringify(l)})`);
  await until("TAKE ready", async () => ((x) => !x.off && x.word === "Take 1")(await page.lock()), 60000);
  await page.press();
  await until("theirs", () => set(ca, 1) === "Mix 1");
  await until("the result", async () => /taken/.test((await page.lock()).line));
  l = await page.lock();
  const both = await page.list();
  ok(l.bad && l.line.startsWith("1 taken, 1 not before") && /NOT TAKEN OUT 1 Front fill amp ← Stage · 1 In 1 .* TAKEN 1 OUT 1 Console ← Mix/.test(both?.text), `why: then it is taken, and the failure before it is not lost (${JSON.stringify([l, both])})`);
  C.child.kill("SIGCONT");
  await page.read(3);
  await until("read here", () => cc.reachable && !cc.snapshot().endpointsStale, 40000);
  await page.open(3, { width: 900 });
  // A name that comes and goes all the time.
  await clear();
  await sleep(900);
  await page.press();
  await page.cell("Mix 1", col(A, 1));
  await page.says("Take 1");
  let flicker = true;
  const flickers = (async () => {
    for (let i = 0; flicker; i++) await ca.rename(i % 2 ? "Console" : "Desk"), await sleep(300);
    await ca.rename("Console");
  })();
  await sleep(3000);
  let presses = 0;
  while (set(ca, 1) !== "Mix 1" && presses < 8) {
    await page.press();
    presses += 1;
    await sleep(400);
  }
  flicker = false;
  await flickers;
  ok(set(ca, 1) === "Mix 1" && presses <= 3, `why: a name that flickers does not hold TAKE (${presses} presses)`);
  // List under the focus, and somebody else makes the last edit: Enter is no Direct.
  await t.lockTo(browser, "locked");
  await clear();
  await sleep(900);
  await page.press();
  await page.cell("Mix 1", col(A, 1));
  await page.says("Take 1");
  await browser.evaluate(`document.getElementById('more').focus()`);
  await other(ca, "Mix", 1, 1);
  await page.says("Edit");
  await sleep(1000);
  await t.key(browser, "Enter", "Enter", 13);
  await sleep(300);
  l = await page.lock();
  ok(l.word === "Edit" && l.more === "Direct", `take: List that went under the focus does not become Direct (${JSON.stringify(l)})`);
  await page.open(3);

  // --- Direct
  // The page stopped for 6 s (as in a sleep), and a press before anything else is heard.
  for (const mode of ["direct", "edit"]) {
    await t.lockTo(browser, "locked");
    await clear();
    await t.lockTo(browser, mode);
    await browser.evaluate(`{ const b = [...document.querySelectorAll('#matrix button.x')].find((b) => b.dataset.col === ${JSON.stringify(col(A, 1))} && b.title.startsWith('Mix 1 →')); for (const end = Date.now() + 6000; Date.now() < end; ); b.click(); }`);
    await sleep(600);
    l = await page.lock();
    ok(l.word === "Locked" && same(every(), NOTHING), `take: after a stop of 6 s ${mode === "direct" ? "Direct" : "Edit with nothing planned"} is Locked before the first press counts (${JSON.stringify(l)})`);
    await browser.evaluate(`{ const b = document.getElementById('trace-close'); if (b.offsetParent) b.click(); }`);
  }
  await clear();
  await other(cb, "Stage", 1, 1);
  await other(cc, "Stage", 2, 1);
  await sleep(900);
  await page.press(400);
  ok((await page.word()) === "Edit", "take: let go before 0.6 s it is a press");
  await page.press();
  const b0 = await page.box("#lock");
  await browser.mouseDown(b0);
  await sleep(350);
  const holding = await browser.evaluate(`({ fill: document.querySelector('#lock .fill')?.textContent, line: document.getElementById('status').textContent })`);
  await browser.move({ x: b0.x - 200, y: b0.y + 200 });
  await browser.mouseUp({ x: b0.x - 200, y: b0.y + 200 });
  // (After the stops above the links are looked at anew for a while, and how to begin is not said until then.)
  await until("how to begin", async () => (await page.lock()).line !== "", 20000).catch(() => {});
  l = await page.lock();
  ok(holding.fill === "Direct" && holding.line === "Keep holding: each press switches at once" && l.word === "Locked" && l.line === BEGIN, `take: slid off the button, nothing happens (${JSON.stringify([holding, l])})`);
  await page.press(800);
  l = await page.lock();
  const blink = await browser.evaluate(`getComputedStyle(document.getElementById('lock')).animationName`);
  ok(l.word === "Direct" && l.kind === "lock direct" && blink === "blink" && l.line === "Each press switches at once", `take: held, it is Direct, and blinks (${JSON.stringify([l, blink])})`);
  await page.cell("Vox 2", col(A, 2));
  await said(ca, ["off", "Vox 2", "Stage 1", "off", "Stage 2", "off"], "in Direct a press switches at once");
  await page.press();
  ok((await page.word()) === "Locked", "take: a press ends Direct");
  await page.press();
  // The line is at the top of the page, which the steps on a crosspoint scroll.
  await browser.evaluate(`document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 0)`);
  await t.pressOn(browser, "#direct");
  l = await page.lock();
  ok(l.word === "Direct" && l.line === "Each press switches at once", `take: the word beside the line does the same (${JSON.stringify(l)})`);
  await page.open(3, { keep: true });
  ok((await page.word()) === "Locked", "take: a reload ends Direct");

  // Direct after 270 s without a press, by a page's clock that runs four times as fast (under the
  // 5 s from one beat to the next that count as a sleep). 75 s long: with E2E_SLOW=1.
  if (process.env.E2E_SLOW) {
    const undo = await browser.before(`{ const now = performance.now.bind(performance); performance.now = () => now() * 4; }`);
    await page.open(3, { keep: true });
    await t.lockTo(browser, "direct");
    await page.cell("Vox 1", col(A, 2));
    await until("done", async () => / · on/.test((await page.lock()).line));
    await until("the warning", async () => (await page.lock()).line === "Locks in 30 s", 90000);
    ok((await page.word()) === "Direct", "take: in Direct it says that it locks soon, over what was done last");
    await page.says("Locked", 20000);
    ok(true, "take: and it locks");
    await undo();
    await other(ca, "Vox", 2, 2);
    await page.open(3, { keep: true });
  }

  // --- the keyboard
  await browser.evaluate(`document.getElementById('lock').focus()`);
  await t.key(browser, "Enter", "Enter", 13);
  await page.says("Edit");
  const focus = (row, c) => browser.evaluate(`[...document.querySelectorAll('#matrix button.x')].find((b) => b.dataset.col === ${JSON.stringify(c)} && b.title.startsWith(${JSON.stringify(row)} + ' →')).focus({ preventScroll: true })`);
  await focus("Mix 1", col(C, 1));
  await t.key(browser, "Enter", "Enter", 13);
  await focus("Mix 2", col(C, 2));
  await t.key(browser, "Enter", "Enter", 13);
  await page.says("Take 2");
  ok(await browser.evaluate(`document.activeElement.classList.contains('x')`), "take: the focus stays on the crosspoint");
  await browser.evaluate(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }))`);
  await said(cc, ["off", "Vox 2", "Stage 1", "off", "Mix 1", "Mix 2"], "with the keys alone: Enter on the button and the crosspoints, Ctrl+Enter takes");
  await sleep(900);
  await browser.evaluate(`{ const l = document.getElementById('lock'); l.focus(); l.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true })); }`);
  await sleep(800);
  await browser.evaluate(`document.getElementById('lock').dispatchEvent(new KeyboardEvent('keyup', { key: ' ', bubbles: true, cancelable: true }))`);
  ok((await page.word()) === "Direct", "take: Space held on the button is Direct");
  await t.lockTo(browser, "locked");

  // --- two people with two pages
    const second = await t.startSecond();
  const page2 = pageOf(second, t, `http://127.0.0.1:${bWeb}/?${others(B)}`);
  await page2.open(3);
  await clear();
  for (const p of [page, page2]) {
    await t.lockTo(p.browser, "edit");
  }
  await page.cell("Mix 1", col(C, 1));
  await page.cell("Mix 2", col(C, 2));
  await page2.cell("Stage 1", col(C, 1));
  await page2.cell("Stage 1", col(A, 1));
  await page.says("Take 2");
  await page2.says("Take 2");
  ok(!(await page.marks()).some((m) => m.startsWith("Stage")), "take: neither sees the other's edits");
  await sleep(300);
  await page.press();
  await said(cc, ["off", "off", "off", "off", "Mix 1", "Mix 2"], "the first TAKE wins");
  await page2.says("Take 1");
  l = await page2.lock();
  ok(l.line === "Front fill amp Out 1 changed since" && (await page2.marks()).includes("Stage 1 → Front fill amp Out 1 refused"), `take: the other person gets the red cross (${JSON.stringify(l)})`);
  await page2.cell("Stage 1", col(C, 1));
  await page2.says("Take 2");
  await sleep(900);
  await page2.press();
  await said(cc, ["Stage 1", "off", "off", "off", "Stage 1", "Mix 2"], "planned anew, it is taken");

  // --- another's change in the instant of the take: the page's call is held on its way, made of
  // what the engine said before. On the same output the later holds; on another both do (only what
  // differs of a map is sent). What is shown must be what is set.
  const names = ["Console", "Stagebox A", "Front fill amp"];
  const shown = async (p, called = names) => {
    const on = await p.on();
    return called.flatMap((n) => [1, 2].map((o) => on.filter((x) => x.endsWith(`→ ${n} Out ${o}`)).map((x) => x.split(" → ")[0]).join(" + ") || "off"));
  };
  for (const [what, theirs, alone] of [
    ["the same output", ["Vox", 2, 1], true],
    ["another output, of the same subscription", ["Mix", 2, 2], false],
  ]) {
    await t.lockTo(browser, "locked");
    await clear();
    // An engine with a subscription to Mix, so that the take changes its map as a whole.
    if (!alone) await other(cc, "Mix", 1, 2);
    await until("the page has read it", async () => same(await shown(page), every()));
    await sleep(900);
    await page.press();
    await page.cell(alone ? "Mix 1" : "Mix 2", col(C, 1));
    await page.says("Take 1");
    await browser.evaluate(`(() => {
      const real = WebSocket.prototype.send, held = [];
      // The first is the question whether it answers.
      let asked = false;
      WebSocket.prototype.send = function (d) { if (this.url.includes(':${C.web}/') && (asked || !(asked = true))) held.push([this, new Uint8Array(d).slice()]); else real.call(this, d); };
      window.__go = () => { WebSocket.prototype.send = real; for (const [w, d] of held) real.call(w, d); return held.length; };
    })()`);
    await sleep(900);
    await page.press();
    await sleep(100);
    await other(cc, ...theirs);
    const between = every();
    const held = await browser.evaluate(`window.__go()`);
    await until("the take over", async () => /taken \d\d:\d\d$/.test((await page.lock()).line), 30000);
    await sleep(1500);
    const [is, seen, res, list] = [every(), await shown(page), await page.lock(), await page.list()];
    ok(held > 0 && same(is, seen) && same(is.slice(4), alone ? ["Vox 2", "off"] : ["Mix 2", "Mix 2"]) && res.bad === !is.includes(alone ? "Mix 1" : "Mix 2"), `take: a change of ${what} in the instant of the take: what is shown is what is set (between ${JSON.stringify(between.slice(4))}, set ${JSON.stringify(is.slice(4))}, shown ${JSON.stringify(seen.slice(4))}, said ${JSON.stringify(res.line)}, ${JSON.stringify(list)})`);
    await browser.evaluate(`{ const b = document.getElementById('trace-close'); if (b.offsetParent) b.click(); }`);
  }

  // --- how far apart the engines' parts are, as their changes are heard here
  const apart = [];
  const was = peers.map((p) => p.onChange);
  for (let i = 0; i < 10; i++) {
    await t.lockTo(browser, "locked");
    await sleep(900);
    await page.press();
    for (const e of all) for (const o of [1, 2]) await page.cell(`${(i + o) % 2 ? "Stage" : "Vox"} ${1 + ((i >> 1) % 2)}`, col(e, o)); // Two streams an engine: two calls or more.
    await page.says("Take 6", 20000);
    const from = every();
    const at = from.map(() => null);
    const hear = () => every().forEach((x, k) => x !== from[k] && (at[k] ??= performance.now()));
    peers.forEach((p) => (p.onChange = hear));
    await page.press();
    await until("all six", () => at.every((x) => x !== null));
    apart.push([Math.max(...at) - Math.min(...at), ...[0, 2, 4].map((k) => Math.abs(at[k] - at[k + 1]))]);
    await until("over", async () => /^6 taken/.test((await page.lock()).line));
  }
  peers.forEach((p, i) => (p.onChange = was[i]));
  const all6 = apart.map((x) => x[0]).sort((a, b) => a - b);
  const one = apart.flatMap((x) => x.slice(1)).sort((a, b) => a - b);
  const say = (l) => `median ${l[l.length >> 1].toFixed(1)}, most ${l.at(-1).toFixed(1)} ms`;
  ok(true, `take: six outputs of three engines, 10 takes: the first and the last change ${say(all6)} apart; the two of one engine ${say(one)}`);
  await t.lockTo(browser, "locked");

  // --- at random: two pages, edits, takes, and a third with neither, that routes, changes
  // inputs, stops and starts subscriptions, renames, and puts another device in one's place. What
  // each take did is held against what its list said when it was pressed.
  const seed = Number(process.env.E2E_SEED) || 20261225;
  const rounds = Number(process.env.E2E_ROUNDS) || 25;
  const roll = dice(seed);
  const rows = ["Mix 1", "Mix 2", "Stage 1", "Stage 2", "Vox 1", "Vox 2"];
  const count = { takes: 0, taken: 0, refused: 0, brought: 0, others: 0, left: 0, wrong: 0 };
  const by = { Mix: ca, Stage: cb, Vox: cb };
  /** What an output plays, as the list says it: the send's channel and the input that it carries now. */
  const sound = (peer, out) =>
    subscriptionsOf(peer.snapshot())
      .flatMap((s) => s.map.filter(([, p]) => p.Index === out).map(([ch]) => `${s.name} · ${ch} In ${inputs(by[s.name], s.name)[ch - 1]}${s.on ? "" : " (stopped)"}`))
      .join(" + ") || "off";
  const sounds = () => peers.flatMap((p) => [sound(p, 1), sound(p, 2)]);
  let spare = false;
  const change = async () => {
    const peer = peers[roll(3)];
    const [name, ch] = rows[roll(6)].split(" ");
    const kind = roll(12);
    if (kind < 3) {
      const out = 1 + roll(2);
      if (set(peer, out) !== `${name} ${ch}`) await other(peer, name, Number(ch), out);
    } else if (kind < 6) await input(by[name], name, Number(ch), 1 + roll(2));
    else if (kind < 9) {
      const s = subscriptionsOf(peer.snapshot());
      const one = s[roll(Math.max(1, s.length))];
      if (one) await turn(peer, one.name, !one.on);
    } else if (kind < 11) await rename(peer, peers[roll(3)]);
    else {
      spare = !spare;
      const name = cc.identity.name;
      await swap(spare ? "Spare" : "Amp", name);
      if (cc.identity.name !== name) await cc.rename(name);
      count.others += 1;
    }
  };
  for (let round = 0; round < rounds; round++) {
    for (const p of [page, page2]) {
      await p.read(3);
      if ((await p.word()) === "Locked") {
        await until("the button at rest", async () => (await p.press(), (await p.word()) === "Edit"));
      }
      for (let i = 1 + roll(3); i > 0; i--) await p.cell(rows[roll(6)], col(all[roll(3)], 1 + roll(2)));
    }
    for (let i = roll(3); i > 0; i--) await change();
    const p = roll(2) ? page : page2;
    // Names are what the check below knows the list's devices by: here and on the page the same.
    const title = (e) => `document.querySelector('#matrix th.device[data-engine=${JSON.stringify(key(e))}]')?.title`;
    await until("the page has the names", async () => {
      const has = await p.browser.evaluate(`JSON.stringify([${all.map(title).join(", ")}])`);
      return JSON.parse(has).every((x, i) => x?.includes(peers[i].identity.name));
    });
    // At times at once, so that the change and the take cross on the way.
    if (roll(3)) await sleep(1200);
    const before = sounds();
    const who = peers.map((x) => x.identity.name);
    // The list and the press in one, so that what is read is what was pressed on.
    const l = await p.lock();
    if (!/^Take [1-9]/.test(l.word) || l.off) continue;
    const list = await p.planned();
    await p.press();
    if ((await p.word()) !== "Locked") continue;
    count.takes += 1;
    await until("the take over", async () => /taken \d\d:\d\d$/.test((await p.lock()).line), 30000);
    await until("shown is set", async () => same(await shown(p, who), every()), 10000).catch(() => {});
    const [now, seen, res] = [sounds(), await shown(p, who), await p.lock()];
    const want = [...before];
    const brings = [];
    for (const x of list) {
      const i = who.indexOf(x.device) * 2 + Number(x.out.slice(4)) - 1;
      want[i] = x.what;
      for (const o of x.also) brings.push(who.indexOf(x.device) * 2 + Number(o.slice(4)) - 1);
    }
    for (const i of brings) want[i] = want[i].replace(" (stopped)", "");
    count.brought += brings.length;
    count.taken += list.length;
    const n = Number(l.word.slice(5));
    // Another's change in the last instant, not on the page yet at the press: that output is left
    // as it is, and named in the list of what failed. No other line may be missing.
    const failed = await p.browser.evaluate(`document.getElementById('trace').innerText`);
    const left = [];
    for (const x of list) {
      const i = who.indexOf(x.device) * 2 + Number(x.out.slice(4)) - 1;
      if (res.bad && now[i] === before[i] && want[i] !== before[i] && failed.includes(`${x.device} ${x.out} changed since`)) left.push(i);
    }
    for (const i of left) want[i] = before[i];
    const part = /^(\d+) of (\d+) taken/.exec(res.line);
    const told = !left.length || (Number(part?.[1]) === n - left.length && Number(part[2]) === n);
    // A red cross in the list, or a part refused in the last instant, is said.
    const whole = /^(\d+) taken/.exec(res.line);
    const right = told && n === list.length && same(now, want) && same(seen, every()) && (res.bad || Number(whole?.[1]) === n);
    if (res.bad) count.refused += 1;
    count.left += left.length;
    if (!right) {
      count.wrong += 1;
      console.log(`     why: ${failed.replace(/\s+/g, " ").slice(0, 900)}`);
      ok(false, `take: seed ${seed}, round ${round}: listed ${JSON.stringify(list)}, before ${JSON.stringify(before)}, wanted ${JSON.stringify(want)}, plays ${JSON.stringify(now)}, shown ${JSON.stringify(seen)}, said ${JSON.stringify([l, res])}`);
    }
    await p.browser.evaluate(`{ const b = document.getElementById('trace-close'); if (b.offsetParent) b.click(); }`);
    await sleep(900);
  }
  ok(count.takes > rounds / 4 && count.wrong === 0, `take: at random, each take did what its list said when it was pressed (seed ${seed}: ${JSON.stringify(count)})`);
  if (spare) await swap("Amp");
  for (const [p, name] of [[ca, "Console"], [cb, "Stagebox A"], [cc, "Front fill amp"]]) if (p.identity.name !== name) await p.rename(name);
  for (const [name, p] of Object.entries(by)) for (const k of [1, 2]) await input(p, name, k, k);
  ok(second.errors.length === 0, `take: no script errors on the second page${second.errors.length ? `: ${second.errors.join("; ")}` : ""}`);
  second.close();
  await t.lockTo(browser, "locked");

  // --- the phone
  await phone(browser, t, { page, clear, col, all, every, set, peers, said, other });
  ok(browser.errors.length === 0, `take: no script errors${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  for (const p of peers) p.close();
  // Their streams go with them: what runs next has the same names.
  for (const e of all) {
    e.child.stoppedByTest = true;
    e.child.kill("SIGINT");
  }
  await until("the engines stopped", () => all.every((e) => e.child.exitCode !== null || e.child.signalCode !== null), 20000);
}

/** One thumb: the button held and tapped, the line of one row, the short header. */
async function phone(browser, t, { page, clear, col, all, every, said }) {
  const { ok, until } = t;
  const [A, B, C] = all;
  await clear();
  await page.open(3, { phone: true });
  // The steps on a crosspoint scroll the page to it; the line is at its top.
  const tapOn = async (sel) => {
    await browser.evaluate(`document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 0)`);
    await t.settled(browser);
    await browser.tap(await page.box(sel));
  };
  const cell = async (row, c) => {
    const p = await t.cellAt(browser, row, c);
    await t.settled(browser);
    await browser.tap(p);
  };
  await tapOn("#lock");
  await page.says("Edit");
  const line = await browser.evaluate(`document.getElementById('line').getBoundingClientRect().height`);
  const stands = () => browser.evaluate(`document.querySelector('main').getBoundingClientRect().top - document.getElementById('tabs').getBoundingClientRect().top`);
  const main = await stands();
  await cell("Mix 1", col(A, 1));
  await cell("Stage 2", col(C, 2));
  await page.says("Take 2");
  const l = await page.lock();
  ok(line === 40 && (await stands()) === main && l.cancel && l.more === "List", `take: phone: the line is one row, with CANCEL and LIST, and moves nothing (${JSON.stringify([line, l])})`);
  await sleep(850);
  await tapOn("#more");
  // The list is of the module's second part, which may still be on its way.
  const listed = await until("the list", async () => {
    const l = await page.list();
    return l && !l.text.endsWith("Loading") ? l : null;
  });
  ok(listed.in === "sheet" && listed.text.startsWith("2 planned CLOSE"), `take: phone: LIST opens it as a sheet (${JSON.stringify(listed)})`);
  await tapOn("#sheet button.mk");
  await page.says("Take 1");
  await browser.evaluate(`document.getElementById('sheet-close').click()`);
  await cell("Mix 1", col(A, 1));
  await page.says("Take 2");
  await sleep(850);
  await tapOn("#lock");
  await said(null, ["Mix 1", "off", "off", "off", "off", "Stage 2"], "phone: TAKE by a tap");
  await page.says("Locked");
  await sleep(900);
  const at = await page.box("#lock");
  await browser.touchDown(at);
  await sleep(800);
  await browser.touchUp();
  ok((await page.word()) === "Direct", "take: phone: held with a finger it is Direct");
  await tapOn("#lock");
  // The short header: over the last of the tall one, as wide as the columns, and nothing moves for it.
  const read = (top) =>
    browser.evaluate(`(async () => {
      const g = document.querySelector('.phone-grid'), s = g.querySelector('.strip'), h = g.querySelector('thead');
      document.dispatchEvent(new WheelEvent('wheel')); g.scrollTop = ${top}; await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 30)));
      const b = g.querySelector('button.x').getBoundingClientRect(), box = g.getBoundingClientRect();
      const cols = [...s.querySelectorAll('[data-col]')].map((x) => [x.dataset.col, x.getBoundingClientRect()]);
      const off = Math.max(...cols.map(([c, r]) => { const t = [...g.querySelectorAll('th.ch')].find((t) => t.dataset.col === c).getBoundingClientRect(); return Math.max(Math.abs(t.left - r.left), Math.abs(t.right - r.right)); }));
      return { top: g.scrollTop, far: g.scrollHeight - g.clientHeight, on: getComputedStyle(s).visibility === 'visible', height: s.firstElementChild.getBoundingClientRect().height, left: h.getBoundingClientRect().bottom - box.top, y: b.top - box.top + g.scrollTop, off, names: [...s.querySelectorAll('.nm')].map((n) => n.textContent) };
    })()`);
  await browser.evaluate(`document.querySelector('.phone-grid').style.maxHeight = '300px'`);
  const first = await read(0);
  const seen = [];
  for (let y = 0; y <= Math.min(first.far, 260); y += 13) seen.push(await read(y));
  const good = seen.every((x) => x.on === x.left <= first.height && Math.abs(x.y - first.y) < 1 && x.off <= 0.5);
  ok(good && seen.some((x) => x.on) && !first.on && first.height > 0, `take: phone: the short header stands once its own height of the tall one are left, over its columns, and no crosspoint moves (${JSON.stringify([first, seen.find((x) => x.on)])})`);
  await read(first.far);
  const before = every();
  await browser.evaluate(`[...document.querySelectorAll('.strip [data-col]')].find((x) => x.dataset.col === ${JSON.stringify(col(B, 2))}).click()`);
  const touched = await browser.evaluate(`({ line: document.getElementById('status').textContent, at: [...document.querySelectorAll('.strip span.at')].map((x) => x.dataset.col) })`);
  ok(touched.line.startsWith("Stagebox A · Out 2") && JSON.stringify(touched.at) === JSON.stringify([col(B, 2)]) && JSON.stringify(before) === JSON.stringify(every()), `take: phone: a column touched there is said whole, and nothing changes (${JSON.stringify(touched)})`);
}

/** Pictures of the lock's words, desktop and phone, light and dark (SCREENSHOTS): scene "takepictures". */
export async function takePictures(browser, t) {
  const { until, startEngine, checker, freePort, PAGE, SHOTS, screenshot } = t;
  if (!SHOTS) throw new Error("takepictures: name a folder in SCREENSHOTS");
  const web = await freePort();
  const allow = ["--allow-page", `http://127.0.0.1:${web}`, "--card", "null"];
  const none = { sound: false };
  const kit = ["Kick", "Snare", "Hat", "Bass DI", "Guitar", "Keys L", "Keys R", "Vox"];
  const four = ["Vox 2", "Vox 3", "Talkback", "Spare"];
  const set = [
    ["Console", "Booth", ["Main L", "Main R", "Wedge 1", "Wedge 2"], "Console mix"],
    ["Stagebox A", "Stage", kit, "Stage 1-8"],
    ["Stagebox B", "Stage", four, "Stage 9-12"],
    ["Morgan's MacBook Pro", "", ["Play L", "Play R"], ""],
  ];
  const engines = [];
  const peers = [];
  for (const [i, [name, place, inputs, sent]] of set.entries()) {
    const e = await startEngine(`shot${i}`, i ? allow : ["--page", PAGE, "--card", "null"], i ? null : web, none);
    const p = await checker(e);
    engines.push(e);
    peers.push(p);
    for (const [output, names] of [[true, ["Out 1", "Out 2"]], [false, inputs]]) {
      for (const op of portCountPlan(p, output, names.length).ops) await p.call(op.method, op.args);
      const of = () => portsOf(p.snapshot())[output ? "outputs" : "inputs"];
      await until("its channels", () => of().length === names.length);
      if (!output) for (const [k, n] of names.entries()) await p.setPortName(false, k + 1, n);
    }
    await p.rename(name);
    if (place) await p.setRole(place);
    if (sent) for (const op of newSendPlan(p, sent, inputs.map((_, k) => k + 1)).ops) await p.call(op.method, op.args);
  }
  const col = (e, out) => outputColKey(normalUrl(e.ws), out);
  const [CON, A, B, MAC] = engines;
  const sources = engines.slice(1).map((e) => `engine=${encodeURIComponent(e.ws)}`).join("&");
  const page = pageOf(browser, t, `http://127.0.0.1:${web}/?${sources}`);
  // The page's own clock says the time of the pictures' story, always the same.
  await browser.before(`Date.prototype.toLocaleTimeString = () => "14:32";`);
  const routes = [["Stage 1-8", 1, 0, 1], ["Stage 1-8", 8, 0, 2], ["Console mix", 3, 1, 1], ["Console mix", 4, 2, 1], ["Console mix", 1, 3, 1], ["Console mix", 2, 3, 2]];
  const base = async () => {
    for (const p of peers) for (const s of subscriptionsOf(p.snapshot())) await p.call("DeleteEndpoint", [s.id]);
    for (const [name, channel, d, output] of routes) {
      // An engine that was stopped a moment ago is read again piece by piece: until all of it is, no change is planned.
      const plan = await until(`a plan for ${name} ${channel}`, () => {
        const made = routePlan(peers[d].snapshot(), { name, channel, output }, true);
        if (made.error) throw new Error(made.error);
        return made;
      });
      for (const op of plan.ops) await peers[d].call(op.method, op.args);
      await until("the route", () => subscriptionsOf(peers[d].snapshot()).some((s) => s.name === name && s.map.some(([c, p]) => c === channel && p.Index === output)));
    }
  };
  mkdirSync(SHOTS, { recursive: true });
  for (const [kind, phone, dark] of [["desktop-dark", false, true], ["desktop-light", false, false], ["phone", true, true]]) {
    await base();
    if (browser.dark) await browser.dark(dark);
    await page.open(4, { phone });
    await until("the routes play", async () => (await page.on()).length === 6 && browser.evaluate(`[...document.querySelectorAll('#matrix button.x[aria-pressed="true"]')].every((b) => b.dataset.kind === 'playing')`), 40000);
    const shot = async (n) => {
      if (phone) await browser.evaluate(`{ document.activeElement?.blur(); const g = document.querySelector('.phone-grid'); g.style.maxHeight = 'calc(100vh - ' + g.getBoundingClientRect().top + 'px)'; }`);
      await browser.evaluate(`document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 0); if (${!phone}) document.querySelector('.matrix-wrap').scrollTo(0, 0);`);
      await sleep(300);
      await screenshot(browser, join(SHOTS, `${kind}-${n}.png`), phone ? { x: 0, y: 0, width: 390, height: 844 } : { x: 0, y: 0, width: 1280, height: 1000 });
      await sleep(1000);
    };
    const scroll = (y) => phone && browser.evaluate(`(async () => { const g = document.querySelector('.phone-grid'); document.dispatchEvent(new WheelEvent('wheel')); g.scrollTop = ${y} || g.querySelector('thead').offsetHeight - 48; await new Promise((r) => setTimeout(r, 900)); })()`);
    const press = async () => browser[phone ? "tap" : "click"](await page.box("#lock"));
    const cell = async (row, c) => {
      await t.settled(browser);
      const at = await t.cellAt(browser, row, c);
      await t.settled(browser);
      await browser[phone ? "tap" : "click"](at);
      if (!phone) await browser.move({ x: 5, y: 5 });
    };
    await shot("1-locked");
    await press();
    await page.says("Edit");
    if (phone) {
      await scroll(0);
      await shot("2-edit-scrolled");
    }
    await cell("Stage 9-12 1", col(CON, 1));
    await cell("Stage 1-8 7", col(CON, 2));
    await scroll(0);
    await shot("2-edit-with-a-plan");
    await cell("Stage 1-8 4", col(B, 1));
    await cell("Console mix 2", col(MAC, 2));
    await page.says("Take 4");
    await scroll(0);
    await shot("3-take");
    if (phone) {
      await sleep(900);
      await browser.tap(await page.box("#more"));
      await until("the list", () => page.list());
      await shot("3-take-list");
      await browser.evaluate(`document.getElementById('sheet-close').click()`);
    }
    // One engine does not answer: its part is not taken.
    B.child.kill("SIGSTOP");
    await sleep(1000);
    await press();
    await until("the result", async () => (await page.lock()).bad, 60000);
    await scroll(0);
    await shot("5-one-part-not-taken");
    B.child.kill("SIGCONT");
    await browser.evaluate(`{ const b = [...document.querySelectorAll('#trace-close, #sheet-close')].find((x) => x.offsetParent); if (b) b.click(); }`);
    await sleep(1500);
    await page.read(4);
    const at = await page.box("#lock");
    await browser[phone ? "touchDown" : "mouseDown"](at);
    await sleep(200);
    // Caught on the way: 0.6 s is short for a picture.
    await browser.evaluate(`{ const f = document.querySelector('#lock .fill'); f.style.animationPlayState = 'paused'; f.style.animationDelay = '-280ms'; }`);
    await screenshot(browser, join(SHOTS, `${kind}-4-direct-held.png`), phone ? { x: 0, y: 0, width: 390, height: 844 } : { x: 0, y: 0, width: 1280, height: 1000 });
    await sleep(700);
    await browser[phone ? "touchUp" : "mouseUp"](at);
    await cell("Stage 1-8 3", col(A, 2));
    await until("done", async () => /done|on/.test((await page.lock()).line));
    await scroll(0);
    for (const [n, half] of [["lit", 0], ["dark", 600]]) {
      await browser.evaluate(`{ const l = document.getElementById('lock'); l.style.animation = 'none'; l.offsetWidth; l.style.animation = ''; l.style.animationPlayState = 'paused'; l.style.animationDelay = '-${half}ms'; }`);
      await shot(`4-direct-${n}`);
    }
    await t.lockTo(browser, "locked");
  }
}

/**
 * Undo of a take on two engines: what it changed is put back, its first route too; and what
 * somebody changed since stays, and is counted.
 */
export async function undoes(browser, t) {
  const { ok, until, startEngine, checker, freePort, PAGE } = t;
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const web = await freePort();
  const A = await startEngine("UA", ["--page", PAGE, "--allow-page", `http://127.0.0.1:${web}`], web, { name: "Console" });
  const B = await startEngine("UB", ["--allow-page", `http://127.0.0.1:${web}`], null, { name: "Stagebox A" });
  const [ca, cb] = [await checker(A), await checker(B)];
  // Not "Stage": the engines of a scene before this one may still send that, and two of a name are refused.
  for (const name of ["Stand", "Vox"]) {
    for (const op of newSendPlan(cb, name, [1, 2]).ops) await cb.call(op.method, op.args);
    await until(`the send ${name}`, () => sendsOf(cb.snapshot()).some((x) => x.name === name));
  }
  const set = (peer, out) => subscriptionsOf(peer.snapshot()).flatMap((s) => s.map.filter(([, p]) => p.Index === out).map(([ch]) => `${s.name} ${ch}`)).join(" + ") || "off";
  const every = () => [ca, cb].flatMap((p) => [set(p, 1), set(p, 2)]);
  const other = async (peer, name, channel, output) => {
    await until(`${name} known`, () => !routePlan(peer.snapshot(), { name, channel, output }, true).error);
    for (const op of routePlan(peer.snapshot(), { name, channel, output }, true).ops) await peer.call(op.method, op.args);
    await until("their change", () => set(peer, output) === `${name} ${channel}`);
  };
  const said = async (w, what) => ok(await until(what, () => same(every(), w)).catch(() => false), `undo: ${what} (${JSON.stringify(every())})`);
  const col = (e, out) => outputColKey(normalUrl(e.ws), out);
  const page = pageOf(browser, t, `http://127.0.0.1:${web}/?engine=${encodeURIComponent(B.ws)}`);
  const button = () => browser.evaluate(`!document.getElementById('undo').hidden`);
  await other(ca, "Stand", 1, 1);
  await page.open(2);
  const take = async () => {
    await sleep(900);
    await page.press();
    await page.says("Edit");
    ok(!(await button()), "undo: not offered while in Edit");
    await page.cell("Vox 1", col(A, 1));
    await page.cell("Stand 2", col(A, 2));
    await page.cell("Vox 2", col(B, 1));
    await page.says("Take 3");
    await page.press();
    await said(["Vox 1", "Stand 2", "Vox 2", "off"], "three changes on two engines are taken");
    await until("Undo offered", button);
  };
  await take();
  await t.pressOn(browser, "#undo");
  await said(["Stand 1", "off", "off", "off"], "and all put back by one press");
  await until("the word", async () => (await page.lock()).line === "Undone").catch(() => {});
  ok((await page.lock()).line === "Undone" && !(await button()), `undo: said, and offered no more (${JSON.stringify(await page.lock())})`);
  await take();
  await other(ca, "Stand", 1, 2);
  await sleep(900);
  ok(await button(), "undo: still offered when somebody changed one of them");
  await t.pressOn(browser, "#undo");
  await said(["Stand 1", "Stand 1", "off", "off"], "what somebody changed since stays");
  await until("the word", async () => /^Undone · 1 changed since$/.test((await page.lock()).line)).catch(() => {});
  ok((await page.lock()).line === "Undone · 1 changed since", `undo: and is counted (${JSON.stringify(await page.lock())})`);
}

/**
 * Saved sets on two engines: saved on both, compared with what plays, recalled into Edit and taken,
 * replaced, deleted, and both undone; Locked, nothing of it can be changed.
 */
export async function savedSets(browser, t) {
  const { ok, until, startEngine, checker, freePort, PAGE, screenshot, SHOTS, settled } = t;
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const web = await freePort();
  const A = await startEngine("SA", ["--page", PAGE, "--allow-page", `http://127.0.0.1:${web}`], web, { name: "Console" });
  const bWeb = await freePort();
  const allowB = ["--page", PAGE, "--allow-page", `http://127.0.0.1:${web}`];
  const B = await startEngine("SB", allowB, bWeb, { name: "Stagebox A" });
  const [ca, cb] = [await checker(A), await checker(B)];
  for (const op of newSendPlan(cb, "Stage", [1, 2]).ops) await cb.call(op.method, op.args);
  await until("the send", () => sendsOf(cb.snapshot()).length === 1);
  const set = (peer, out) => subscriptionsOf(peer.snapshot()).flatMap((s) => s.map.filter(([, p]) => p.Index === out).map(([ch]) => `${s.name} ${ch}`)).join(" + ") || "off";
  const every = () => [ca, cb].flatMap((p) => [set(p, 1), set(p, 2)]);
  const other = async (peer, channel, output, on = true) => {
    const route = { name: "Stage", channel, output };
    await until("Stage known", () => !routePlan(peer.snapshot(), route, on).error);
    for (const op of routePlan(peer.snapshot(), route, on).ops) await peer.call(op.method, op.args);
    await until("their change", () => (set(peer, output) === `Stage ${channel}`) === on);
  };
  /** The names each engine keeps, deleted ones left out. */
  const kept = async (peer) => {
    const b = await peer.askRoutes(3);
    return new TextDecoder().decode(b);
  };
  const page = pageOf(browser, t, `http://127.0.0.1:${web}/?engine=${encodeURIComponent(B.ws)}`);
  const panel = () => browser.evaluate(`(() => { const n = document.getElementById('trace'); return n.hidden ? '' : n.innerText.replace(/\\s+/g, ' '); })()`);
  const shows = async (re, what) => ok(await until(what, async () => re.test(await panel())).catch(() => false), `sets: ${what} (${JSON.stringify(await panel())})`);
  /** A press on the panel's button of these words. */
  const press = async (words) => {
    await settled(browser);
    ok(
      await until(`the button ${words}`, () =>
        browser.evaluate(`(() => { const b = [...document.querySelectorAll('#trace button')].find((b) => b.textContent === ${JSON.stringify(words)} && !b.disabled); if (b) b.click(); return Boolean(b); })()`),
      ).catch(() => false),
      `sets: ${words} is pressed (${JSON.stringify(await panel())})`,
    );
  };
  const type = (value) =>
    browser.evaluate(`(() => { const i = document.querySelector('#trace input'); i.value = ${JSON.stringify(value)}; i.dispatchEvent(new Event('input')); i.dispatchEvent(new Event('change')); })()`);
  await other(ca, 1, 1);
  await other(cb, 2, 2);
  await page.open(2);
  await t.pressOn(browser, "#sets-go");
  await shows(/^Sets CLOSE Kept on Console, Stagebox A No sets saved\./, "both engines keep sets, and there is none");
  ok(await browser.evaluate(`[...document.querySelectorAll('#trace button')].find((b) => b.textContent === 'Save set').disabled`), "sets: Locked, none is saved");
  await page.press();
  await page.says("Edit");
  await press("Save set");
  await shows(/^Save set ALL SETS NAME WHAT .*CONTENTS ON 2 OFF 2/, "what is saved is counted");
  await type("Show open");
  if (SHOTS) await screenshot(browser, `${SHOTS}/sets-save.png`);
  await press("Save");
  await shows(/NOW Show open 4 receives as now/, "it is listed, as what plays now");
  for (const [n, p] of [["Console", ca], ["Stagebox A", cb]]) ok((await kept(p)).includes("Show open"), `sets: ${n} keeps it`);
  if (SHOTS) await screenshot(browser, `${SHOTS}/sets-list.png`);
  // Something else plays; the set says what differs, and a recall waits for TAKE.
  await other(ca, 1, 1, false);
  await other(ca, 2, 2);
  await shows(/Show open 4 receives 2 differ/, "two differ");
  await press("Show open");
  await shows(/DIFFERS 2 OUT 1 Console ← Stage · 1 In 1 now off OUT 2 Console ← off now Stage · 2 In 2/, "and are named");
  if (SHOTS) await screenshot(browser, `${SHOTS}/sets-one.png`);
  await press("Recall");
  await page.says("Take 2");
  ok(same(every(), ["off", "Stage 2", "off", "Stage 2"]), `sets: nothing changes before TAKE (${JSON.stringify(every())})`);
  await sleep(900);
  await page.press();
  ok(await until("the set plays", () => same(every(), ["Stage 1", "off", "off", "Stage 2"])).catch(() => false), `sets: TAKE plays the set (${JSON.stringify(every())})`);
  // Replaced by what plays now, and undone; deleted, and undone.
  await other(ca, 1, 1, false);
  await sleep(900);
  await page.press();
  await page.says("Edit");
  await t.pressOn(browser, "#sets-go");
  await shows(/Show open 4 receives 1 differs/, "one differs");
  await press("Save set");
  await type("Show open");
  await press("Save");
  await shows(/Replace Show open\?/, "a name in use asks first");
  await press("Replace");
  await shows(/NOW Show open 4 receives as now/, "replaced, there is one of it");
  await press("Undo: Show open");
  await shows(/ Show open 4 receives 1 differs/, "and undone");
  await press("Show open");
  await press("Protect");
  await shows(/UNPROTECT/, "protected");
  await type("Doors");
  await shows(/^Doors ALL SETS/, "renamed");
  await press("Delete");
  await shows(/Delete Doors\?.*protected/, "a protected one says so");
  await press("Delete");
  await shows(/No sets saved\./, "deleted");
  await press("Undo: Doors");
  await shows(/Doors 4 receives · protected 1 differs/, "and back");
  // As a file, and back from it.
  await browser.evaluate(`(() => {
    URL.createObjectURL = (b) => ((window.__file = b), 'blob:none');
    HTMLInputElement.prototype.click = function () { const t = new DataTransfer(); t.items.add(new File([window.__file], 'x.sets')); this.files = t.files; this.dispatchEvent(new Event('change')); };
    HTMLAnchorElement.prototype.click = () => {};
  })()`);
  await press("Download");
  await press("Doors");
  await press("Delete");
  await press("Delete");
  await shows(/No sets saved\./, "deleted again");
  await press("Load");
  await shows(/^Load sets ALL SETS NEW 1 REPLACED 0/, "the file has one that is not here");
  await press("Load");
  await shows(/Doors 4 receives · protected 1 differs/, "and it is back from the file");
  await browser.evaluate(`window.__file = new Blob(['no sets'])`);
  await press("Load");
  await shows(/x\.sets: not a file of sets/, "another file is refused");
  // An engine that is off as a set is saved is given it when it is back.
  B.child.stoppedByTest = true;
  B.child.kill("SIGINT");
  await shows(/Kept on Console(?!,)/, "one engine is away");
  await press("Save set");
  await type("Interval");
  await press("Save");
  await shows(/Interval 2 receives/, "saved on the other");
  B.child = (await startEngine("SB", allowB, bWeb, { name: "Stagebox A" })).child;
  await shows(/Kept on Console, Stagebox A/, "it is back");
  ok(await until("its copy", async () => cb.reachable && (await kept(cb).catch(() => "")).includes("Interval"), 30000).catch(() => false), "sets: and has the set too");
  // On a phone it is a sheet, reached from the line.
  await browser.viewport(true, 390, 844);
  await until("the sheet", () => browser.evaluate(`!document.getElementById('sheet').hidden && /^Sets/.test(document.getElementById('sheet').innerText)`)).catch(() => {});
  ok(await browser.evaluate(`!document.getElementById('sheet').hidden`), "sets: on a phone it is the sheet");
  ok(await browser.evaluate(`!/Download|Load|Protect/i.test([...document.querySelectorAll('#sheet button')].map((b) => b.textContent).join())`), "sets: with no files and no protecting there");
  if (SHOTS) await screenshot(browser, `${SHOTS}/sets-phone.png`);
  await browser.evaluate(`document.getElementById('sheet-close').click()`);
  await sleep(300);
  ok(await browser.evaluate(`document.getElementById('sheet').hidden && document.getElementById('sets-line').getClientRects().length > 0`), "sets: closed, the button is in reach");
  if (SHOTS) await screenshot(browser, `${SHOTS}/sets-phone-closed.png`);
  await browser.viewport(false, 1280, 1024);
}
