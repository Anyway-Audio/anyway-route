// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The lock under real hands (e2e.mjs, the scene "hands"): a finger or a button that slides off or
// comes late, a key held down, the focus after each press, and that whatever is said is in sight.
// What a press did is read from the engines.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { deviceHash, newSendPlan, normalUrl, outputColKey, pickPlan, routePlan, sendNamePlan, sendsOf, subscriptionsOf } from "../page.mjs";
import { BEGIN, pageOf } from "./e2e-take.mjs";

export async function hands(browser, t) {
  const { ok, until, startEngine, checker, freePort, PAGE, SHOTS, screenshot, lockTo } = t;
  const js = JSON.stringify;
  const same = (a, b) => js(a) === js(b);
  const web = await freePort();
  const allow = ["--allow-page", `http://127.0.0.1:${web}`];
  const A = await startEngine("HandsConsole", ["--page", PAGE], web, { name: "Console" });
  const B = await startEngine("HandsStagebox", allow, null, { name: "Stagebox A" });
  const C = await startEngine("HandsAmp", allow, null, { name: "Front fill amp" });
  const all = [A, B, C];
  const peers = [];
  for (const e of all) peers.push(await checker(e));
  const [ca, cb, cc] = peers;
  const carry = async (peer, plan) => {
    if (plan.error) throw new Error(plan.error);
    for (const op of plan.ops) await peer.call(op.method, op.args);
  };
  for (const [peer, name] of [[ca, "Mix"], [cb, "Stage"], [cb, "Vox"]]) {
    await carry(peer, newSendPlan(peer, name, [1, 2]));
    await until(`the send ${name}`, () => sendsOf(peer.snapshot()).some((x) => x.name === name));
  }
  const key = (e) => normalUrl(e.ws);
  const col = (e, out) => outputColKey(key(e), out);
  const set = (peer, out) => subscriptionsOf(peer.snapshot()).flatMap((s) => s.map.filter(([, p]) => p.Index === out).map(([ch]) => `${s.name} ${ch}`)).join(" + ") || "off";
  const every = () => peers.flatMap((p) => [set(p, 1), set(p, 2)]);
  const NOTHING = every().map(() => "off");
  const other = async (peer, name, channel, output, on = true) => {
    await carry(peer, routePlan(peer.snapshot(), { name, channel, output }, on));
    await until("their change", () => (set(peer, output) === `${name} ${channel}`) === on);
  };
  const clear = async () => {
    for (const p of peers) for (const s of subscriptionsOf(p.snapshot())) await p.call("DeleteEndpoint", [s.id]);
    await until("no routes", () => same(every(), NOTHING));
  };
  const send = (peer, name) => sendsOf(peer.snapshot()).find((x) => x.name === name);
  const input = async (peer, name, k, i) => {
    if (send(peer, name).inputs[k - 1] !== i) await carry(peer, pickPlan(peer.snapshot(), send(peer, name).id, k, i));
    await until("its input", () => send(peer, name).inputs[k - 1] === i);
  };
  const page = pageOf(browser, t, `http://127.0.0.1:${web}/?${[B, C].map((e) => `engine=${encodeURIComponent(e.ws)}`).join("&")}`);
  const ev = (s) => browser.evaluate(s);
  const crossing = (row, c) => `[...document.querySelectorAll('#matrix button.x')].find((b) => b.dataset.col === ${js(c)} && b.title.startsWith(${js(`${row} →`)}))`;
  const focusOn = (row, c) => ev(`${crossing(row, c)}.focus({ preventScroll: true })`);
  const shut = () => ev(`for (const id of ['trace-close', 'sheet-close']) { const b = document.getElementById(id); if (b.offsetParent && b.textContent === 'Close') b.click(); }`);
  /** Edits planned from Locked, with nothing routed. */
  const plan = async (list) => {
    await ev(`if (location.hash.length > 1) location.hash = ''`);
    await lockTo(browser, "locked");
    await shut();
    await clear();
    await sleep(900);
    await lockTo(browser, "edit");
    for (const [r, c] of list) await until("the crosspoint", () => ev(`(() => { const b = ${crossing(r, c)}; if (!b) return false; b.click(); return true; })()`));
    if (list.length) await page.says(`Take ${list.length}`);
    await sleep(900);
  };
  /** A key held as a keyboard holds it: down, and again some 30 times a second after half a second. */
  const holdKey = async (k, ms = 1100) => {
    const end = Date.now() + ms;
    await browser.keyDown(k);
    await sleep(Math.min(ms, 500));
    while (Date.now() < end) {
      await browser.keyDown(k);
      await sleep(30);
    }
    await browser.keyUp(k);
  };
  const press = async (k) => {
    await browser.keyDown(k);
    await sleep(40);
    await browser.keyUp(k);
    await sleep(200);
  };
  const focus = () => ev(`(() => { const a = document.activeElement; return !a || a === document.body ? 'nowhere' : a.id || a.dataset.edit || a.getAttribute('aria-label') || a.className; })()`);
  const inSight = (sel) => ev(`(() => { const n = document.querySelector(${js(sel)}), r = n?.getBoundingClientRect(); if (!r?.width) return false; const at = (y) => { const h = document.elementFromPoint(r.left + r.width / 2, y); return h !== null && (n === h || n.contains(h) || h.contains(n) && h !== document.body && h !== document.documentElement); }; return at(r.top + 4) && at(r.bottom - 4); })()`);
  /** Whether a press on `sel` reaches it. */
  const reached = (sel) => ev(`(() => { const n = document.querySelector(${js(sel)}), r = n?.getBoundingClientRect(); if (!r?.width) return false; const h = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return n === h || n.contains(h); })()`);
  const three = [["Mix 1", col(A, 1)], ["Vox 1", col(B, 1)], ["Stage 2", col(C, 1)]];

  const pick = (k) => `#device select[data-edit="send-pick"][data-id="${send(cb, "Vox").id}"][data-k="${k}"]`;
  const vox = async () => {
    await ev(`location.hash = ${js(deviceHash("engine", key(B)))}`);
    await until("its page", () => ev(`Boolean(document.querySelector(${js(pick(2))}) && !document.querySelector(${js(pick(2))}).disabled)`));
  };
  const change = `#device button[data-edit="pick-change"]`;
  const choose = async (ch, i) => {
    await until("asked", () => ev(`(() => { if (document.querySelector(${js(change)})) return true; const s = document.querySelector(${js(pick(ch))}); s.focus(); s.value = '${i}'; s.dispatchEvent(new Event('change', { bubbles: true })); return false; })()`));
    await sleep(900);
  };
  /** A press of the mouse on the button, heard late: down at `from`, up `long` ms later. */
  const late = (from, long) => `(() => { const l = document.getElementById('lock'), r = l.getBoundingClientRect(); const one = (type, at) => { const e = new PointerEvent(type, { pointerId: ${MOUSE(browser)}, pointerType: 'mouse', isPrimary: true, button: 0, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, bubbles: true, cancelable: true }); Object.defineProperty(e, 'timeStamp', { value: at }); l.dispatchEvent(e); }; one('pointerdown', ${from}); return () => one('pointerup', ${from} + ${long}); })()`;
  /** `f` while the page's own engine is away, and TAKE grey for it; then it is back, and the edits with it. */
  const alone = async (f) => {
    A.child.stoppedByTest = true;
    A.child.kill("SIGINT");
    await until("TAKE grey", async () => (await page.lock()).line === "Not connected: TAKE waits", 60000);
    await sleep(500);
    await f();
    A.child = (await startEngine("HandsConsole", ["--page", PAGE], web, { name: "Console" })).child;
    await until("live again", async () => !(await page.lock()).off, 60000);
    await page.read(3);
    await until("read here", () => peers.every((p) => p.reachable && !p.snapshot().endpointsStale), 40000);
  };
  let [l, list, at, away] = [];
  /** One part of the scene: what ends it early is a fault of it alone (E2E_ONLY=<words>: these parts). */
  const part = async (name, f) => {
    if (process.env.E2E_ONLY && !process.env.E2E_ONLY.split(",").includes(name)) return;
    await f().catch(async (e) => e?.notHere ? (console.log(`   (${name}: the rest is not for this browser: ${e.message})`), await t.viewport(browser, false)) : ok(false, `${name}: ${e.message} (${js(await page.lock().catch(() => null))}; ${all.map((x) => x.child.exitCode ?? x.child.signalCode ?? "runs")})`));
  };
  await page.open(3);
  at = await page.box("#lock");
  away = { x: at.x - 400, y: at.y + 300 };

  // --- 1. a wide screen: the list stands open beside the matrix, and covers no other page
  await part("wide", async () => {
    await page.open(3);
    await plan(three.slice(0, 1));
    ok((await page.list())?.in === "trace", "wide: the list stands beside the matrix");
    const seen = [];
    for (const hash of ["#clocks", "#tree", "#alerts", deviceHash("engine", key(B))]) {
      await ev(`location.hash = ${js(hash)}`);
      await sleep(700);
      seen.push([hash.slice(0, 7), await page.list(), await reached("#lock"), await reached("#cancel"), await reached("#more")]);
    }
    ok(seen.every(([, list, ...there]) => list === null && there.every(Boolean)), `wide: with an edit waiting no other page is covered, and TAKE, CANCEL and LIST are there (${js(seen)})`);
    await ev(`location.hash = '#clocks'`);
    await sleep(500);
    if (await reached("#more")) await t.pressOn(browser, "#more");
    await sleep(300);
    const asked = await page.list();
    if (await reached("#sheet-close")) await t.pressOn(browser, "#sheet-close");
    await sleep(300);
    ok(asked?.in === "sheet" && (await page.list()) === null, `wide: LIST opens it there, and CLOSE closes it (${js(asked)})`);
    await sleep(700);
    await page.press();
    await until("taken", () => set(ca, 1) === "Mix 1").catch(() => {});
    ok(set(ca, 1) === "Mix 1", "wide: and TAKE takes, from Clocks");
    // Escape with the list open over a device's page: one press closes one thing.
    await plan(three.slice(0, 1));
    await ev(`location.hash = ${js(deviceHash("engine", key(B)))}`);
    await sleep(700);
    await ev(`document.getElementById('more').click()`);
    await sleep(200);
    await press("Escape");
    ok((await page.list()) === null && (await ev(`location.hash`)).startsWith("#device"), "wide: Escape closes the list, and the device's page stays");
  });

  // --- 2. a take that failed in part: read, it hides no later answer
  await part("failed", async () => {
    for (const how of ["pressed", "held", "clicked by a script"]) {
      await plan([["Mix 1", col(A, 1)], ["Stage 1", col(B, 1)]]);
      await other(ca, "Mix", 2, 1);
      await page.says("Take 1");
      await sleep(900);
      await page.press();
      await until("the result", async () => (await page.lock()).line.startsWith("1 of 2 taken") && (await page.list()));
      await sleep(900);
      if (how === "pressed") await page.press();
      if (how === "clicked by a script") await ev(`document.getElementById('lock').click()`);
      if (how !== "held") l = await page.lock();
      const inEdit = how === "held" || !l.bad;
      await page.press(800);
      await page.says("Direct");
      await page.cell("Vox 2", col(C, 2));
      await until("on", () => set(cc, 2) === "Vox 2");
      await until("said", async () => (await page.lock()).line === "Vox 2 → Front fill amp Out 2 · on").catch(() => {});
      l = await page.lock();
      ok(inEdit && !l.bad && l.line === "Vox 2 → Front fill amp Out 2 · on", `failed: ${how}, the result was seen, and Direct says what a press did (${js(l)})`);
    }
    // Reloaded before anybody has seen it: it is still said, with its time, and the list is open.
    await plan([["Mix 1", col(A, 1)], ["Stage 1", col(B, 1)]]);
    await other(ca, "Mix", 2, 1);
    await page.says("Take 1");
    await sleep(900);
    await page.press();
    await until("the result", async () => (await page.lock()).line.startsWith("1 of 2 taken"));
    const result = (await page.lock()).line;
    await page.open(3, { keep: true });
    await sleep(500);
    l = await page.lock();
    list = await page.list();
    ok(l.word === "Locked" && l.bad && l.line === result && /PLAN AGAIN/.test(list?.text ?? ""), `failed: a reload does not lose what nobody has seen (${js([result, l, list])})`);
    await shut();
    await page.open(3, { keep: true });
    l = await page.lock();
    ok(l.word === "Locked" && l.line === BEGIN, `failed: seen, a reload ends it (${js(l)})`);
  });

  // --- 3. slid off the button with it still down: nothing, however long it stays down
  await part("slid", async () => {
    await plan([]);
    await lockTo(browser, "locked");
    await sleep(900);
    at = await page.box("#lock");
    away = { x: at.x - 400, y: at.y + 300 };
    await browser.move(at);
    await browser.mouseDown(at);
    await sleep(150);
    await browser.dragTo(away);
    await sleep(900);
    const kept = await page.word();
    await browser.mouseUp(away);
    await sleep(200);
    ok(kept === "Locked" && (await page.word()) === "Locked", `slid off: with the button still down it stays Locked (${js([kept, await page.word()])})`);
    await browser.move(at);
    await browser.mouseDown(at);
    await sleep(100);
    await browser.dragTo({ x: at.x + 6, y: at.y + 5 });
    await sleep(800);
    await browser.mouseUp({ x: at.x + 6, y: at.y + 5 });
    ok((await page.word()) === "Direct", "slid off: a small tremble on it is none");
    // Held by a key, the mouse is no matter.
    await lockTo(browser, "locked");
    await sleep(900);
    await browser.move(away);
    await ev(`document.getElementById('lock').focus()`);
    await browser.keyDown("Enter");
    await browser.move({ x: away.x + 40, y: away.y });
    await sleep(800);
    await browser.keyUp("Enter");
    ok((await page.word()) === "Direct", "slid off: held by a key, a mouse that moves elsewhere is no matter");
  });

  // --- 4. a key held down is one press
  await part("keys", async () => {
    await clear();
    await lockTo(browser, "direct");
    await focusOn("Mix 1", col(A, 1));
    let changes = 0;
    let was = set(ca, 1);
    const heard = ca.onChange;
    ca.onChange = () => {
      const is = set(ca, 1);
      if (is !== was) changes += 1;
      was = is;
    };
    await holdKey("Enter", 1500);
    await sleep(2000);
    ca.onChange = heard;
    ok(changes === 1 && set(ca, 1) === "Mix 1", `held key: on a crosspoint in Direct it switches once (${changes} changes, ${set(ca, 1)})`);
    await press("Enter");
    await until("off", () => set(ca, 1) === "off").catch(() => {});
    ok(set(ca, 1) === "off", "held key: let go and pressed again, it switches back");
    await plan(three);
    await ev(`document.querySelector('#trace button.mk').focus()`);
    await holdKey("Enter");
    await sleep(200);
    l = await page.lock();
    ok(l.word === "Take 2", `held key: on a mark in the list it drops one edit (${js(l)})`);
    await focusOn("Vox 1", col(B, 1));
    await press("Enter");
    await browser.keyDown("Control");
    await holdKey("Enter");
    await browser.keyUp("Control");
    await sleep(700);
    ok(same(every().filter((x) => x !== "off").length, (await page.on()).length) && (await page.word()) === "Locked" && !/^Trace/.test((await page.list())?.text ?? ""), `held key: Ctrl+Enter takes once, and opens nothing after it (${js([every(), await page.lock(), await page.list()])})`);
    await plan(three.slice(0, 2));
    await ev(`document.getElementById('lock').focus(); window.__words = []; new MutationObserver(() => { const w = document.getElementById('lock').textContent; if (window.__words.at(-1) !== w) window.__words.push(w); }).observe(document.getElementById('lock'), { childList: true, characterData: true, subtree: true })`);
    await browser.keyDown("Control");
    await holdKey("Enter", 1900);
    await browser.keyUp("Control");
    await sleep(500);
    const words = await ev(`window.__words`);
    await until("both taken", () => set(ca, 1) === "Mix 1" && set(cb, 1) === "Vox 1").catch(() => {});
    ok(same(words, ["Locked"]) && same(every(), ["Mix 1", "off", "Vox 1", "off", "off", "off"]), `held key: Ctrl+Enter with the focus on the button takes, and it stays Locked (${js([words, every()])})`);
    // The Ctrl key comes down before Enter is let go: that is still let go.
    await lockTo(browser, "locked");
    await sleep(900);
    await ev(`document.getElementById('lock').focus()`);
    await browser.keyDown("Enter");
    await sleep(60);
    await browser.keyDown("Control");
    await browser.keyUp("Enter");
    await browser.keyUp("Control");
    await sleep(900);
    ok((await page.word()) === "Edit", `held key: Enter let go while Ctrl is down is let go (${js(await page.lock())})`);
    await plan(three.slice(0, 2));
    await focusOn("Mix 1", col(A, 1));
    let marked = 0;
    await alone(async () => {
      await browser.keyDown("Control");
      await holdKey("Enter");
      await browser.keyUp("Control");
      l = await page.lock();
      marked = (await page.marks()).length;
    });
    ok(l.word === "Take 2" && marked === 2, `held key: Ctrl+Enter on a grey TAKE leaves the plan as it is (${js(l)})`);
    // Escape held: the list closes, and the page under it stays.
    await ev(`location.hash = ${js(deviceHash("engine", key(B)))}`);
    await sleep(700);
    await ev(`document.getElementById('more').click()`);
    await sleep(200);
    await holdKey("Escape");
    ok((await page.list()) === null && (await ev(`location.hash`)).startsWith("#device"), "held key: Escape closes one thing");
    // A select of a device's page changes the sound at once in Direct.
    await ev(`location.hash = ''`);
    await lockTo(browser, "locked");
    await lockTo(browser, "direct");
    await vox();
    const quick = await ev(`(() => { const s = document.querySelector(${js(pick(1))}); s.focus(); const down = (repeat) => s.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', repeat, bubbles: true, cancelable: true })); return [down(false), down(true)]; })()`);
    ok(same(quick, [true, false]), `held key: a select that changes the sound takes one arrow a press (${js(quick)})`);
  });

  // --- 5. what counts is when it was pressed and let go, not when a busy page hears of it
  await part("busy", async () => {
    await ev(`location.hash = ''`);
    await lockTo(browser, "locked");
    await sleep(900);
    await browser.move(at);
    // Down, and the page busy for 0.9 s; the release has waited since 80 ms after it.
    await ev(`(async () => { const t0 = performance.now(); const up = ${late("t0", 80)}; while (performance.now() < t0 + 900); await new Promise((r) => setTimeout(r, 0)); await new Promise((r) => setTimeout(r, 0)); up(); })()`);
    await sleep(400);
    ok((await page.word()) === "Edit", `busy: a tap of 80 ms heard 0.9 s late is a tap (${js(await page.lock())})`);
    await lockTo(browser, "locked");
    await sleep(900);
    await ev(`(async () => { const t0 = performance.now(); const up = ${late("t0", 700)}; while (performance.now() < t0 + 900); up(); })()`);
    await sleep(400);
    ok((await page.word()) === "Direct", `busy: held for 0.7 s it is held (${js(await page.lock())})`);
    // Input events whose clock lags the page's (as after a sleep in some browsers): a press is a press.
    await lockTo(browser, "locked");
    await sleep(900);
    await ev(`(() => { const d = Object.getOwnPropertyDescriptor(Event.prototype, 'timeStamp'); window.__stamp = d; Object.defineProperty(Event.prototype, 'timeStamp', { configurable: true, get() { return d.get.call(this) - (this.isTrusted ? 1000 : 0); } }); })()`);
    await page.press(200);
    await sleep(300);
    const lagged = await page.word();
    await lockTo(browser, "locked");
    await sleep(900);
    await page.press(800);
    const heldLong = await page.word();
    await ev(`void Object.defineProperty(Event.prototype, 'timeStamp', window.__stamp)`);
    ok(lagged === "Edit" && heldLong === "Direct", `busy: with event times 1 s behind, 0.2 s is a press and 0.8 s a hold (${js([lagged, heldLong])})`);
    // The second press of a double one on TAKE, heard a second after the first: it unlocks nothing.
    await plan(three.slice(0, 1));
    await ev(`(async () => { const t0 = performance.now(); (${late("t0", 60)})(); while (performance.now() < t0 + 1000); const up = ${late("t0 + 150", 60)}; up(); })()`);
    await until("taken", () => set(ca, 1) === "Mix 1");
    await sleep(300);
    ok((await page.word()) === "Locked", `busy: a double press on TAKE heard late takes once and locks (${js(await page.lock())})`);
  });

  // --- a call that is out as the connection goes: nobody knows whether it was made
  await part("unsure", async () => {
    const WARNS = "No answer: maybe made. Look before you press again.";
    /** The next route asked of the amp: made or lost, and then `end` (a statement; `w`: the socket). */
    const lose = (made, end) => ev(`(() => {
      const real = WebSocket.prototype.send;
      WebSocket.prototype.send = function (d) {
        if (!this.url.includes(':${C.web}/') || !/anyway-route-stream|\\x00\\x05Stage\\x00/.test(new TextDecoder('latin1').decode(d))) return real.call(this, d);
        WebSocket.prototype.send = real;
        if (${made}) real.call(this, d);
        const w = this;
        ${end};
      };
      window.__lines = [];
      const look = () => { for (const id of ['status', 'trace-body']) { const t = document.getElementById(id).textContent; if (t && !window.__lines.includes(t)) window.__lines.push(t); } };
      new MutationObserver(look).observe(document.body, { childList: true, characterData: true, subtree: true });
    })()`);
    const lines = () => ev(`window.__lines`);
    await page.open(3);
    for (const [what, made, end] of [
      ["cut, and made", true, "w.close()"],
      ["cut, and lost", false, "w.close()"],
      // A phone's page comes back into view after a minute.
      ["back in view", false, "setTimeout(() => { const now = performance.now.bind(performance); performance.now = () => now() + 60000; document.dispatchEvent(new Event('visibilitychange')); }, 100)"],
    ]) {
      await plan([]);
      await lockTo(browser, "direct");
      await lose(made, end);
      await page.cell("Stage 1", col(C, 1));
      await until("said", async () => (await lines()).some((x) => x.includes("No answer") || x.includes("not done"))).catch(() => {});
      const said = (await lines()).filter((x) => x.includes("Out 1") && !x.endsWith("…"));
      ok(said.includes(`${WARNS} Stage 1 → Front fill amp Out 1`) && !said.some((x) => x.includes("not done")), `unsure: ${what}: in Direct it is said, before the route's name (${js(said)})`);
      await page.read(3);
      await until("drawn", async () => (await page.on()).length === (made ? 1 : 0)).catch(() => {});
      ok((set(cc, 1) === "Stage 1") === made && (await page.on()).length === (made ? 1 : 0), `unsure: ${what}: read anew, the grid shows what is so (${js([set(cc, 1), await page.on()])})`);
      await page.open(3);
    }
    await plan([["Stage 1", col(C, 1)]]);
    await lose(false, "w.close()");
    await page.press();
    await until("the result", async () => /Current: off/.test((await page.list())?.text ?? ""), 30000).catch(() => {});
    list = await page.list();
    ok(list?.text.includes(`${WARNS} Current: off`) && !list.text.includes(".."), `unsure: the list says it, and what plays (${js(list)})`);
    // On a phone the whole warning is in sight.
    const seen = () => ev(`(() => { const s = document.getElementById('status'), r = s.getBoundingClientRect(), x = document.createRange(), w = document.createTreeWalker(s, NodeFilter.SHOW_TEXT); let out = ''; for (let n; (n = w.nextNode()); ) for (let i = 0; i < n.length; i++) { x.setStart(n, i); x.setEnd(n, i + 1); if (x.getBoundingClientRect().right <= r.right + 0.5) out += n.data[i]; } return out; })()`);
    for (const width of [390, 360]) {
      await page.open(3, { phone: true, width });
      await plan([]);
      await lockTo(browser, "direct");
      await lose(false, "w.close()");
      await page.cell("Stage 1", col(C, 1));
      await until("said", async () => (await page.lock()).line.includes("No answer")).catch(() => {});
      const fits = await seen();
      ok(fits.startsWith(WARNS), `unsure: at ${width} px the warning is whole (${js(fits)})`);
      if (SHOTS) await screenshot(browser, join(SHOTS, `hands-phone-unsure-${width}.png`), { x: 0, y: 0, width, height: 300 });
      // A device that does not answer the question before it: nothing is sent, and that is in sight.
      await page.open(3, { phone: true, width });
      await lockTo(browser, "direct");
      C.child.kill("SIGSTOP");
      await page.cell("Stage 1", col(C, 1));
      await until("said", async () => (await page.lock()).line.includes("nothing was sent")).catch(() => {});
      const none = await seen();
      C.child.kill("SIGCONT");
      ok(none.startsWith("No answer: nothing was sent."), `unsure: at ${width} px it is whole that nothing was sent (${js(none)})`);
    }
    await page.open(3);
  });

  // --- 6. a device's page: the focus stays on the channel, and no press on Change is lost
  await part("device", async () => {
    await clear();
    await lockTo(browser, "locked");
    await lockTo(browser, "direct");
    await vox();
    await ev(`document.querySelector(${js(pick(2))}).focus()`);
    await ev(`window.__drawn = 0; new MutationObserver(() => (window.__drawn += 1)).observe(document.getElementById('device'), { childList: true })`);
    await until("drawn anew", async () => (await ev(`window.__drawn`)) > 2, 30000);
    const k = await ev(`document.activeElement.dataset.k`);
    ok(k === "2", `device: drawn anew, the focus is on the same channel (${js(k)})`);
    await lockTo(browser, "locked");
    await lockTo(browser, "edit");
    await vox();
    await choose(2, 1);
    await t.settled(browser);
    const on = await page.box(change);
    await browser.move(on);
    await ev(`window.__drawn = 0`);
    await browser.mouseDown(on);
    // Something else of this device changes while the button is down: the page would be drawn anew.
    await carry(cb, newSendPlan(cb, "Aux", [1]));
    await until("Aux", () => send(cb, "Aux"));
    await sleep(1500);
    await browser.mouseUp(on);
    await until("changed", () => send(cb, "Vox").inputs[1] === 1, 4000).catch(() => {});
    ok(send(cb, "Vox").inputs[1] === 1, `device: a press on Change is not lost when the device changes under it (${js(send(cb, "Vox").inputs)}, ${js(await page.lock())})`);
    await until("drawn after it", () => ev(`[...document.querySelectorAll('#device input')].some((x) => x.value === 'Aux')`));
    await cb.call("DeleteEndpoint", [send(cb, "Aux").id]);
    await input(cb, "Vox", 2, 2);
  });

  // --- whatever goes says why, and says what it is
  await part("says", async () => {
    await sleep(1000);
    await choose(1, 2);
    await input(cb, "Vox", 1, 2);
    await until("the question gone", () => ev(`!document.querySelector(${js(change)})`));
    l = await page.lock();
    ok(l.line === "Vox channel 1 · not done: it changed since", `says: the question about an input says why it goes (${js(l)})`);
    await input(cb, "Vox", 1, 1);
    await plan(three.slice(0, 2));
    await other(ca, "Mix", 1, 1);
    await page.says("Take 1");
    await until("said", async () => (await page.lock()).line === "Mix 1 → Console Out 1 · already done elsewhere", 5000).catch(() => {});
    l = await page.lock();
    ok(l.line === "Mix 1 → Console Out 1 · already done elsewhere", `says: an edit that somebody else has made is named (${js(l)})`);
    await other(cb, "Vox", 1, 1);
    await page.says("Edit");
    l = await page.lock();
    ok(l.line === "Vox 1 → Stagebox A Out 1 · already done elsewhere", `says: the last one too (${js(l)})`);
    // A screen reader's names.
    await plan(three);
    const named = () => ev(`[document.querySelector('#trace, #sheet'), ...document.querySelectorAll('#sheet')].map((n) => n.getAttribute('aria-label') ?? document.getElementById(n.getAttribute('aria-labelledby'))?.textContent)`);
    const names = await named();
    ok(names.every((n) => n === "3 planned"), `says: the list is called what its title says (${js(names)})`);
    const mark = await ev(`document.querySelector('#trace button.mk').getAttribute('aria-label')`);
    await ev(`document.querySelector('#trace button.mk').click()`);
    l = await page.lock();
    ok(mark === "Drop: Mix 1 → Console Out 1" && l.line === "Mix 1 → Console Out 1 · dropped", `says: one word for one thing (${js([mark, l.line])})`);
    // Scrolled, the reason of a grey TAKE is in the list.
    await alone(async () => (list = await page.list()));
    ok(/^2 planned CANCEL Not connected: TAKE waits/i.test(list?.text ?? ""), `says: the list says why TAKE is grey (${js(list)})`);
  });

  // --- the focus after a press
  await part("focus", async () => {
    const goes = [];
    await plan(three);
    await ev(`document.getElementById('trace-close').focus()`);
    await press("Enter");
    goes.push(["CANCEL", await focus()]);
    await plan([]);
    await ev(`document.getElementById('direct').focus()`);
    await press("Enter");
    goes.push(["DIRECT", await focus()]);
    await plan(three.slice(0, 1));
    await ev(`document.querySelector('#trace button.mk').focus()`);
    await press("Enter");
    goes.push(["the last edit dropped", await focus()]);
    ok(goes.every(([, f]) => f === "lock"), `focus: after each it is on the button (${js(goes)})`);
    await page.open(3, { width: 900 });
    await plan(three.slice(0, 1));
    await ev(`document.getElementById('more').focus()`);
    await press("Enter");
    const inList = await focus();
    await press("Enter");
    ok(inList === "sheet-close" && (await focus()) === "more", `focus: LIST, then CLOSE: back on LIST (${js([inList, await focus()])})`);
    await press("Enter");
    await other(ca, "Mix", 1, 1);
    await page.says("Edit");
    await sleep(300);
    ok((await page.list()) === null && (await focus()) === "lock", `focus: the list that goes by itself leaves it on the button (${js(await focus())})`);
  });

  // --- two devices with a send of the same name: the picked one plays, or none
  await part("names", async () => {
    await ev(`location.hash = ''`);
    await page.open(3);
    /** Where each send goes, by who sends it; "twin" and "Twin " are other names. */
    const to = {};
    for (const [who, peer, name] of [["Stagebox A", cb, "Twin"], ["Front fill amp", cc, "Twin"], ["small", cb, "twin"], ["space", cc, "Twin "]]) {
      await carry(peer, newSendPlan(peer, name, [1, 2]));
      await until(`the send ${js(name)}`, () => (to[who] = send(peer, name)?.destination));
    }
    await until("all heard", () => {
      ca.readMember("streamsSeen");
      return Object.values(to).every((d) => (ca.streamsSeen ?? []).some((s) => s.destination === d));
    }, 40000);
    const rowOf = (who) => until(`the row of ${who}`, () => ev(`[...document.querySelectorAll('#matrix button.x')].find((b) => b.dataset.row.includes(${js(to[who])}) && b.title.includes(' 1 →'))?.dataset.row`));
    const who = (d) => Object.keys(to).find((k) => to[k] === d) ?? d;
    /** Whose send each output of Console plays: as the engine has it, as the grid draws it, and what is joined. */
    const has = () => [1, 2].map((o) => subscriptionsOf(ca.snapshot()).filter((x) => x.map.some(([, p]) => p.Index === o)).map((x) => who(x.destination)).join("+") || "off");
    const grid = async () => {
      const on = await ev(`[...document.querySelectorAll('#matrix button.x[aria-pressed="true"]')].map((b) => [b.dataset.row, b.dataset.col])`);
      return [1, 2].map((o) => on.filter(([, c]) => c === col(A, o)).map(([r]) => Object.keys(to).find((k) => r.includes(to[k]))).join("+") || "off");
    };
    /** The groups joined on this computer (Linux): only Console receives here. */
    const joined = () => {
      const groups = existsSync("/proc/net/igmp") ? [...readFileSync("/proc/net/igmp", "utf8").matchAll(/^\t+([0-9A-F]{8})/gm)].map(([, h]) => h.match(/../g).reverse().map((x) => parseInt(x, 16)).join(".")) : [];
      return Object.keys(to).filter((k) => groups.includes(to[k].split(":")[0])).sort();
    };
    const plays = async (what, want) => {
      const there = [...new Set(want.filter((x) => x !== "off"))].sort();
      await until(what, async () => same(has(), want) && same(await grid(), want) && same(joined(), there), 15000).catch(() => {});
      ok(same(has(), want) && same(await grid(), want) && same(joined(), there), `names: ${what} (${js([has(), await grid(), joined(), (await page.lock()).line])})`);
    };
    await plan([]);
    const picks = [["Stagebox A", 1], ["Front fill amp", 1], ["Front fill amp", 2], ["Stagebox A", 1], ["Front fill amp", 1], ["Stagebox A", 2]];
    for (const direct of [false, true]) {
      const want = ["off", "off"];
      await lockTo(browser, "locked");
      await clear();
      await sleep(900);
      for (const [from, o] of picks) {
        await lockTo(browser, direct ? "direct" : "edit");
        await page.cell(await rowOf(from), col(A, o));
        if (!direct) {
          const line = (await page.lock()).line;
          await page.says("Take 1");
          const [planned] = await page.planned();
          ok(line === `${from} Twin 1 → Console Out ${o}` && planned?.what === `${from} · Twin · 1 In 1`, `names: the plan says whose it is (${js([line, planned])})`);
          await sleep(900);
          await page.press();
          await until("the result", async () => /taken/.test((await page.lock()).line)).catch(() => {});
          ok((await page.lock()).line.startsWith("1 taken"), `names: taken (${js(await page.lock())})`);
          await sleep(900);
        } else {
          await until("said", async () => / · on/.test((await page.lock()).line)).catch(() => {});
          ok((await page.lock()).line.startsWith(`${from} Twin 1 → Console Out ${o} · on`), `names: Direct says whose it is (${js((await page.lock()).line)})`);
        }
        want[o - 1] = from;
        await plays(`${direct ? "in Direct" : "in a take"} ${from}'s is picked for output ${o}`, want);
      }
    }
    // Names that only look alike are other names.
    await lockTo(browser, "locked");
    await clear();
    await lockTo(browser, "direct");
    for (const [k, o] of [["small", 1], ["space", 2]]) await page.cell(await rowOf(k), col(A, o)), await until("made", () => has()[o - 1] !== "off").catch(() => {});
    await plays("names that differ in case or a space are each their own", ["small", "space"]);
    // A plan that waits, over a reload.
    await plan([]);
    await page.cell(await rowOf("Front fill amp"), col(A, 1));
    await page.says("Take 1");
    await page.open(3, { keep: true });
    await until("ready", async () => !(await page.lock()).off, 40000);
    const [kept] = await page.planned();
    ok(kept?.what === "Front fill amp · Twin · 1 In 1", `names: a reload keeps whose it is (${js(kept)})`);
    await sleep(900);
    await page.press();
    await plays("and that is taken", ["Front fill amp", "off"]);
    // Planned while the name was alone; then another send gets it.
    await lockTo(browser, "locked");
    await clear();
    await carry(cb, sendNamePlan(cb, send(cb, "Twin").id, "Solo"));
    const solo = await until("Solo", () => send(cb, "Solo")?.destination);
    to["Stagebox A"] = solo;
    await until("heard", () => (ca.readMember("streamsSeen"), (ca.streamsSeen ?? []).some((s) => s.name === "Solo")), 40000);
    await sleep(900);
    await lockTo(browser, "edit");
    await page.cell(await rowOf("Stagebox A"), col(A, 1));
    const first = (await page.lock()).line;
    await page.says("Take 1");
    await carry(cc, sendNamePlan(cc, send(cc, "Twin").id, "Solo"));
    to["Front fill amp"] = await until("Solo too", () => send(cc, "Solo")?.destination);
    await until("the list names it", async () => (await page.planned())[0]?.what === "Stagebox A · Solo · 1 In 1", 40000).catch(() => {});
    const then = await page.planned();
    await until("ready", async () => !(await page.lock()).off, 40000).catch(() => {});
    await sleep(900);
    await page.press();
    ok(first === "Solo 1 → Console Out 1" && then[0]?.what === "Stagebox A · Solo · 1 In 1", `names: a second send of the name appears: the list says whose the planned one is (${js([first, then])})`);
    await plays("and that one is taken", ["Stagebox A", "off"]);
    await lockTo(browser, "locked");
    await clear();
    for (const [peer, names] of [[cb, ["Solo", "twin"]], [cc, ["Solo", "Twin "]]]) for (const n of names) await peer.call("DeleteEndpoint", [send(peer, n).id]);
  });

  // --- the phone
  await part("phone", async () => {
    await page.open(3, { phone: true });
    await plan([["Mix 1", col(A, 1)], ["Vox 1", col(B, 1)]]);
    await ev(`document.body.style.minHeight = '1400px'; document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 100)`);
    await sleep(300);
    const heads = () => ev(`(() => { const b = (q) => { const r = document.querySelector(q).getBoundingClientRect(); return [r.top, r.bottom].map(Math.round); }; return { y: Math.round(scrollY), head: b('header.top'), line: b('#line') }; })()`);
    const h = await heads();
    ok(h.y === 100 && (await inSight("#status")) && h.line[0] <= h.head[1] && h.line[1] >= h.head[1] + 36, `phone: the line stays in sight when the page is scrolled (${js(h)})`);
    // With the grid scrolled as well its short header stands under the line, over its columns.
    await ev(`(async () => { const g = document.querySelector('.phone-grid'); g.style.maxHeight = '300px'; g.scrollTop = 260; document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 130); await new Promise((r) => setTimeout(r, 300)); })()`);
    const short = await ev(`(() => { const s = document.querySelector('.strip'), r = s.firstElementChild.getBoundingClientRect(), l = document.getElementById('line').getBoundingClientRect(); return { on: getComputedStyle(s).visibility === 'visible', top: Math.round(r.top), line: Math.round(l.bottom) }; })()`);
    ok(short.on && short.top >= short.line - 1, `phone: and covers no short header (${js(short)})`);
    if (SHOTS) await screenshot(browser, join(SHOTS, "hands-phone-scrolled.png"), { x: 0, y: 0, width: 390, height: 844 });
    await ev(`document.body.style.minHeight = ''; document.querySelector('.phone-grid').style.maxHeight = ''; window.scrollTo(0, 0)`);
    await plan([]);
    await ev(`window.scrollTo(0, 0)`);
    await sleep(300);
    const gap = await ev(`(() => { const d = document.getElementById('direct').getBoundingClientRect(), x = d.left + d.width / 2; const at = (y) => document.elementFromPoint(x, y); const c = [...document.querySelectorAll('nav.tabs a')].find((a) => /clocks/i.test(a.textContent)); let foot = 0, top = 0; for (let y = c.getBoundingClientRect().top; y < d.bottom; y += 1) { if (c.contains(at(y))) foot = y; if (!top && at(y)?.id === 'direct') top = y; } return { gap: top - foot, high: Math.round(d.bottom + 11 - top) }; })()`);
    ok(gap.gap >= 8 && gap.high >= 24, `phone: DIRECT keeps its distance from CLOCKS (${js(gap)})`);
    {
      await lockTo(browser, "locked");
      await sleep(900);
      const p = await page.box("#lock");
      await browser.touchDown(p);
      await sleep(100);
      for (let i = 1; i <= 8; i++) await browser.touchMove({ x: p.x, y: p.y + i * 40 });
      await sleep(900);
      const held = await page.word();
      await browser.touchUp();
      await sleep(200);
      ok(held === "Locked" && (await page.word()) === "Locked", `phone: a finger slid off the button does nothing (${js([held, await page.word()])})`);
    }
    // Planned again on another device: said in the line, where no list stands open.
    await plan([["Stage 1", col(C, 1)], ["Mix 1", col(A, 1)]]);
    await other(cc, "Vox", 2, 1);
    await page.says("Take 1");
    await sleep(900);
    await ev(`document.getElementById('lock').click()`);
    await until("the result", async () => (await page.lock()).line.startsWith("1 of 2 taken"));
    C.child.stoppedByTest = true;
    C.child.kill("SIGINT");
    await until("the engine stopped", () => C.child.exitCode !== null || C.child.signalCode !== null, 20000);
    C.child = (await startEngine("HandsSpare", allow, C.web, { name: "Front fill amp" })).child;
    await until("read here", () => cc.reachable && !cc.snapshot().endpointsStale, 40000);
    await page.read(3);
    await sleep(1000);
    await ev(`document.querySelector('#sheet p.tools button').click()`);
    l = await page.lock();
    ok(l.word === "Take 1" && l.line === "Stage 1 → Front fill amp Out 1 · another device than before", `says: planned again, that it is another device (${js(l)})`);
  });

  // --- held sideways, and very narrow
  await part("sideways", async () => {
    /** The rows whose first crosspoint a press reaches, and how many rows have one. */
    const rows = `(() => { const l = [...document.querySelectorAll('#matrix tbody tr')].map((tr) => tr.querySelector('button.x')).filter(Boolean); return [l.length, l.flatMap((b, i) => { const r = b.getBoundingClientRect(); return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === b ? [i] : []; })]; })()`;
    for (const [w, high, phone] of [[844, 390, true], [956, 440, true], [844, 390, false]]) {
      await page.open(3, { phone, width: w, height: high });
      let [best, all] = [0, 0];
      const met = new Set();
      const far = await ev(`document.querySelector('.matrix-wrap').scrollHeight`);
      for (let y = 0; y < far; y += 24) {
        const [n, at] = await ev(`(() => { document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 60); document.querySelector('.matrix-wrap').scrollTop = ${y}; return ${rows}; })()`);
        all = n;
        best = Math.max(best, at.length);
        for (const i of at) met.add(i);
      }
      ok(best >= 2 && met.size === all, `sideways: at ${w}x${high}${phone ? ", a phone," : ""} every crosspoint can be reached (${met.size} of ${all} rows, ${best} at once)`);
      if (SHOTS) {
        await ev(`(() => { window.scrollTo(0, 60); document.querySelector('.matrix-wrap').scrollTop = 240; })()`);
        await sleep(400);
        await screenshot(browser, join(SHOTS, `hands-${w}x${high}${phone ? "-phone" : ""}.png`), { x: 0, y: 0, width: w, height: high });
      }
    }
    for (const w of [320, 360, 375, 390]) {
      await page.open(3, { phone: true, width: w, height: 700 });
      await lockTo(browser, "edit");
      const n = await ev(`(() => { const b = (q) => document.querySelector(q).getBoundingClientRect(); const [l, s, g] = [b('#lock'), b('#link-sign'), b('h1 .logo')]; return { over: document.documentElement.scrollWidth - innerWidth, logo: Math.round(g.width), sign: [Math.round(g.right), Math.round(s.left), Math.round(s.right)], lock: [Math.round(l.left), Math.round(l.right)] }; })()`);
      ok(n.over <= 0 && n.sign[0] <= n.sign[1] && n.sign[2] <= n.lock[0] && n.lock[1] <= w && (w < 390 || n.logo === 202), `narrow: at ${w} px LIVE and the button stand side by side (${js(n)})`);
      if (SHOTS) await screenshot(browser, join(SHOTS, `hands-${w}.png`), { x: 0, y: 0, width: w, height: 300 });
    }
  });

  await t.viewport(browser, false);
  ok(browser.errors.length === 0, `hands: no script errors${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  for (const p of peers) p.close();
  for (const e of all) {
    e.child.stoppedByTest = true;
    e.child.kill("SIGINT");
  }
  await until("the engines stopped", () => all.every((e) => e.child.exitCode !== null || e.child.signalCode !== null), 20000);
}

/** The mouse's pointer: Firefox's is 0, Chrome's 1, a driver of its own (DRIVER) says it. */
const MOUSE = (browser) => browser.mousePointer ?? (browser.page ? 1 : 0);
