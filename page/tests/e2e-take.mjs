// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The lock in the browser (e2e.mjs, the scene "take"): Locked, Edit, TAKE and Direct, with real
// engines, a second browser with the page of another engine, and a controller with no page. Every
// step is checked by what the engines are set to, read over connections of its own.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { newSendPlan, normalUrl, outputColKey, portCountPlan, portsOf, routePlan, sendNamePlan, sendsOf, subscriptionsOf } from "../page.mjs";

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
function pageOf(browser, t, url) {
  const { cellAt, until, settled } = t;
  const js = (s) => JSON.stringify(s);
  const box = (sel) => browser.evaluate(`(() => { const r = document.querySelector(${js(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, left: r.left, top: r.top, width: r.width }; })()`);
  const p = {
    browser,
    box,
    /** The page opened and every engine of it read; `n`: how many. */
    async open(n, { phone = false, keep = false } = {}) {
      await t.viewport(browser, phone);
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
      browser.evaluate(`(() => { const l = document.getElementById('lock'), s = document.getElementById('status'), c = document.getElementById('cancel'), m = document.getElementById('more');
        return { word: l.textContent, off: l.getAttribute('aria-disabled') === 'true', kind: l.className, line: s.textContent, bad: s.classList.contains('bad'), cancel: !c.hidden, more: m.hidden ? '' : m.textContent }; })()`),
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
  };
  return p;
}

/**
 * The scene. `t`: e2e.mjs's own tools. `parts`: 1 one person's page, 2 two people's and the takes at
 * random, 3 the phone.
 */
export async function takes(browser, t, parts = [1, 2, 3]) {
  const { ok, until, startEngine, checker, freePort, PAGE, screenshot, SHOTS, touch } = t;
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  // A folder for each half's engines: a patch file outlives its engine.
  const half = parts.join("");
  const [aWeb, bWeb] = [await freePort(), await freePort()];
  const allow = [aWeb, bWeb].flatMap((w) => ["--allow-page", `http://127.0.0.1:${w}`]);
  const A = await startEngine(`Console${half}`, ["--page", PAGE, ...allow], aWeb, { name: "Console" });
  const B = await startEngine(`Stagebox${half}`, ["--page", PAGE, ...allow], bWeb, { name: "Stagebox A" });
  const C = await startEngine(`Amp${half}`, [...allow], null, { name: "Front fill amp" });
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
  const page = pageOf(browser, t, `http://127.0.0.1:${aWeb}/?${others(A)}`);
  const said = async (peer, w, what) => ok(await until(what, () => same(every(), w)).catch(() => false), `take: ${what} (${JSON.stringify(every())})`);
  const NOTHING = ["off", "off", "off", "off", "off", "off"];

  let l;
  if (parts.includes(1)) {
    // --- Locked, Edit, TAKE
    await other(ca, "Stage", 1, 1);
    await page.open(3);
    l = await page.lock();
    ok(l.word === "Locked" && !l.cancel && l.more === "" && l.line === "", `take: the page opens Locked (${JSON.stringify(l)})`);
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
    ok(listed?.in === "trace" && listed.text.startsWith("3 planned CANCEL Nothing changes until TAKE. CONSOLE OUT 1 Vox · 1 In 1 was Stage · 1 In 1"), `take: the list stands beside the grid (${JSON.stringify(listed)})`);
    const spoken = await browser.evaluate(`[...document.querySelectorAll('#matrix button.x')].filter((b) => b.title !== b.getAttribute('aria-label')).map((b) => b.getAttribute('aria-label'))`);
    ok(spoken.length === 4 && spoken.some((x) => /^Vox 1 → Console Out 1: off, planned on$/.test(x)) && spoken.some((x) => /^Stage 1 → Console Out 1: on, .*, planned off$/.test(x)), `take: a crosspoint's name says what is planned (${JSON.stringify(spoken)})`);
    ok((await page.box("#lock")).width === width, "take: the button is as wide whatever it says");
    // One dropped by a press on it, one by its mark in the list; and planned again.
    await page.cell("Vox 2", col(C, 1));
    await page.says("Take 2");
    ok((await page.lock()).line.endsWith("· let go"), "take: an edit pressed again is dropped");
    await browser.evaluate(`document.querySelector('#trace button.mk[aria-label^="Cancel: Mix 2 → Stagebox A"]').click()`);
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
    ok(set(cb, 1) === "off" && l.word === "Take 1" && l.bad && l.line === "Console Out 1 changed elsewhere", `take: the count changed under the press: no take, and it says what changed (${JSON.stringify(l)})`);
    await sleep(900);
    await page.press();
    await said(cb, ["Mix 2", "off", "Stage 2", "Mix 2", "Vox 2", "off"], "their change stands, the rest is taken");
    l = await until("the result", async () => ((l) => l.bad && l)(await page.lock()));
    const not = await page.list();
    ok(/^1 of 2 taken/.test(l.line) && /NOT TAKEN OUT 1 Console ← Stage · 2 In 2 Console Out 1 changed elsewhere\. Plays Mix · 2 In 2 TAKEN 1 OUT 1 Stagebox A ← Stage · 2 In 2 was off PLAN 1 AGAIN/.test(not?.text), `take: the list opens and says which was not taken, why, and what plays now (${JSON.stringify([l.line, not])})`);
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
    A.child = (await startEngine(`Console${half}`, ["--page", PAGE, ...allow], aWeb, { name: "Console" })).child;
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
    ok(/^1 of 2 taken/.test(l.line) && /NOT TAKEN OUT 1 Front fill amp ← Stage · 2 In 2/.test(gone?.text) && !/Plays|Off/.test(gone.text), `take: one engine did not answer: it is named, and nothing is said of what it plays (${JSON.stringify([l.line, gone])})`);
    if (SHOTS) await screenshot(browser, join(SHOTS, "take-part-failed.png"));
    C.child.kill("SIGCONT");
    await page.read(3);
    await sleep(1500);
    // What it does with the calls it finds on waking is its own: the page says what is so.
    const then = await page.list();
    ok(set(cc, 1) === "Stage 2" ? !then : /Off as before/.test(then?.text ?? ""), `take: when it answers again the page says what it plays (${JSON.stringify([set(cc, 1), then])})`);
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
    C.child = (await startEngine(`Amp${half}`, allow, C.web, { name: "Front fill amp" })).child;
    await until("back in the count", async () => ((l) => l.word === "Take 2" && !l.off)(await page.lock()), 60000);
    await sleep(900);
    await page.press();
    await said(cb, ["off", "off", "Stage 1", "off", "Stage 2", "off"], "back in time, it is taken with the others");

    // --- Direct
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
    l = await page.lock();
    ok(holding.fill === "Direct" && holding.line === "Keep holding: each press switches at once" && l.word === "Locked" && l.line === "", `take: slid off the button, nothing happens (${JSON.stringify([holding, l])})`);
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
    await t.pressOn(browser, "#more");
    l = await page.lock();
    ok(l.word === "Direct" && l.line === "Direct. Next time, hold the lock", `take: the word beside the line does the same (${JSON.stringify(l)})`);
    await page.open(3, { keep: true });
    ok((await page.word()) === "Locked", "take: a reload ends Direct");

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

  }
  if (parts.includes(2)) {
    // --- two people with two pages
    if (!parts.includes(1)) await page.open(3);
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
    ok(l.line === "Front fill amp Out 1 changed elsewhere" && (await page2.marks()).includes("Stage 1 → Front fill amp Out 1 refused"), `take: the other person gets the red cross (${JSON.stringify(l)})`);
    await page2.cell("Stage 1", col(C, 1));
    await page2.says("Take 2");
    await sleep(900);
    await page2.press();
    await said(cc, ["Stage 1", "off", "off", "off", "Stage 1", "Mix 2"], "planned anew, it is taken");

    // --- another's change in the instant of the take: the page's call is held on its way, made of
    // what the engine said before. The engine refuses it, or it overwrites theirs (a map is set
    // whole): either way what is shown must be what is set.
    const names = ["Console", "Stagebox A", "Front fill amp"];
    const shown = async (p) => {
      const on = await p.on();
      return names.flatMap((n) => [1, 2].map((o) => on.filter((x) => x.endsWith(`→ ${n} Out ${o}`)).map((x) => x.split(" → ")[0]).join(" + ") || "off"));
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
        WebSocket.prototype.send = function (d) { if (this.url.includes(':${C.web}/')) held.push([this, new Uint8Array(d).slice()]); else real.call(this, d); };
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
      ok(held > 0 && same(is, seen) && res.bad === !is.includes(alone ? "Mix 1" : "Mix 2"), `take: a change of ${what} in the instant of the take: what is shown is what is set (between ${JSON.stringify(between.slice(4))}, set ${JSON.stringify(is.slice(4))}, shown ${JSON.stringify(seen.slice(4))}, said ${JSON.stringify(res.line)}, ${JSON.stringify(list)})`);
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

    // --- at random: two pages, edits, takes, and a third with neither
    const seed = Number(process.env.E2E_SEED) || 20261225;
    const rounds = Number(process.env.E2E_ROUNDS) || t.rounds;
    const roll = dice(seed);
    const rows = ["Mix 1", "Mix 2", "Stage 1", "Stage 2", "Vox 1", "Vox 2"];
    const count = { takes: 0, taken: 0, refused: 0, wrong: 0 };
    for (let round = 0; round < rounds; round++) {
      for (const p of [page, page2]) {
        if ((await p.word()) === "Locked") {
          await until("the button at rest", async () => (await p.press(), (await p.word()) === "Edit"));
        }
        for (let i = 1 + roll(3); i > 0; i--) await p.cell(rows[roll(6)], col(all[roll(3)], 1 + roll(2)));
      }
      if (roll(2)) {
        const [name, ch] = rows[roll(6)].split(" ");
        const [peer, out] = [peers[roll(3)], 1 + roll(2)];
        if (set(peer, out) !== `${name} ${ch}`) await other(peer, name, Number(ch), out);
      }
      const p = roll(2) ? page : page2;
      // At times at once, so that the change and the take cross on the way.
      if (roll(3)) await sleep(1200);
      const before = every();
      const l = await p.lock();
      const marks = await p.marks();
      if (!/^Take [1-9]/.test(l.word) || l.off) continue;
      await p.press();
      if ((await p.word()) !== "Locked") continue;
      count.takes += 1;
      await until("the take over", async () => /taken \d\d:\d\d$/.test((await p.lock()).line), 30000);
      await until("shown is set", async () => same(await shown(p), every()), 10000).catch(() => {});
      const [now, seen, res] = [every(), await shown(p), await p.lock()];
      const want = [...before];
      let refused = 0;
      for (const m of marks) {
        const [, row, name, out, kind] = /^(.*) → (.*) Out (\d) (coming|going|refused)$/.exec(m);
        const i = names.indexOf(name) * 2 + Number(out) - 1;
        if (kind === "refused") refused += 1;
        else if (kind === "coming") want[i] = row;
        else if (!marks.some((x) => x.endsWith(`→ ${name} Out ${out} coming`))) want[i] = "off";
      }
      const right = same(now, want) && same(seen, now) && res.bad === refused > 0;
      count.taken += now.filter((x, i) => x !== before[i]).length;
      count.refused += refused;
      if (!right) {
        count.wrong += 1;
        ok(false, `take: seed ${seed}, round ${round}: planned ${JSON.stringify(marks)}, before ${JSON.stringify(before)}, wanted ${JSON.stringify(want)}, set ${JSON.stringify(now)}, shown ${JSON.stringify(seen)}, said ${JSON.stringify(res)}`);
      }
      await p.browser.evaluate(`{ const b = document.getElementById('trace-close'); if (b.offsetParent) b.click(); }`);
      await sleep(900);
    }
    ok(count.takes > rounds / 3 && count.wrong === 0, `take: at random, after each take what was planned, what is shown and what is set agree (seed ${seed}: ${JSON.stringify(count)})`);
    ok(second.errors.length === 0, `take: no script errors on the second page${second.errors.length ? `: ${second.errors.join("; ")}` : ""}`);
    second.close();
    await t.lockTo(browser, "locked");

  }
  // --- the phone
  if (touch) await phone(browser, t, { page, clear, col, all, every, set, peers, said, other });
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
  const listed = await until("the list", () => page.list());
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
  const good = seen.every((x) => x.on === x.left <= 48 && Math.abs(x.y - first.y) < 1 && x.off <= 0.5);
  ok(good && seen.some((x) => x.on) && !first.on && first.height === 48, `take: phone: the short header stands once 48 px of the tall one are left, over its columns, and no crosspoint moves (${JSON.stringify([first, seen.find((x) => x.on)])})`);
  await read(first.far);
  const before = every();
  await browser.evaluate(`[...document.querySelectorAll('.strip [data-col]')].find((x) => x.dataset.col === ${JSON.stringify(col(B, 2))}).click()`);
  const touched = await browser.evaluate(`({ line: document.getElementById('status').textContent, at: [...document.querySelectorAll('.strip span.at')].map((x) => x.dataset.col) })`);
  ok(touched.line.startsWith("Stagebox A · Out 2 · Jack") && JSON.stringify(touched.at) === JSON.stringify([col(B, 2)]) && JSON.stringify(before) === JSON.stringify(every()), `take: phone: a column touched there is said whole, and nothing changes (${JSON.stringify(touched)})`);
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
      const snap = async () => (await until("read", () => !peers[d].endpointsStale && peers[d].snapshot()));
      for (const op of routePlan(await snap(), { name, channel, output }, true).ops) await peers[d].call(op.method, op.args);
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
