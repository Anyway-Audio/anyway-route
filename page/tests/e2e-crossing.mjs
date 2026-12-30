// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Several people who change one stream's outputs at once (e2e.mjs, the scene "crossing"): real
// engines, people who are the page's own Network over a connection of their own (some on a slow
// way), then two browsers. Every change that somebody was told is made has to be there, read over
// another connection, and all see the same.
//
// OLD_PAGE=<a built page of an older version>: one person of the mixed rounds has that one, and
// with E2E_ALL_OLD=1 everybody (with PAGE the same and ANYWAY_ROUTE of that version: how it was).
import net from "node:net";
import { join, resolve } from "node:path";
import { readFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { pathToFileURL } from "node:url";

import { Network, newSendPlan, normalUrl, outputColKey, portCountPlan, sendsOf, subscriptionsOf } from "../page.mjs";
import { pageOf } from "./e2e-take.mjs";

const ROUNDS = Number(process.env.E2E_ROUNDS) || 4;

/** A way to port `to` on which each thing takes `ms` each way; `port()` is where it begins. */
async function slowWay(to, ms) {
  const open = new Set();
  const server = net.createServer((a) => {
    const b = net.connect(to, "127.0.0.1");
    for (const [x, y] of [[a, b], [b, a]]) {
      open.add(x);
      x.setNoDelay(true);
      x.on("data", (d) => setTimeout(() => y.writable && y.write(d), ms));
      x.on("error", () => {});
      x.on("close", () => (open.delete(x), setTimeout(() => y.destroy(), ms)));
    }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { port: server.address().port, close: () => (server.close(), open.forEach((s) => s.destroy())) };
}

/** The scene. `t`: e2e.mjs's own tools. */
export async function crossings(browser, t) {
  const { ok, until, startEngine, checker, freePort, PAGE, glue } = t;
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const web = await freePort();
  const card = ["--card", "null"];
  const begin = (again) => startEngine("Cross", ["--page", PAGE, ...card], web, { sound: false, name: "Hall amp", again });
  let engine = await begin(false);
  let eye = await checker(engine);
  const run = async (plan) => {
    if (plan.error) throw new Error(plan.error);
    for (const op of plan.ops) await eye.call(op.method, op.args);
  };
  for (;;) {
    const n = eye.ports.filter((p) => p.ID.Direction === 2).length;
    if (n >= 24) break;
    await run(portCountPlan(eye.snapshot(), true, 24));
    await until("the outputs", () => eye.ports.filter((p) => p.ID.Direction === 2).length > n);
  }
  for (const name of ["Mix", "Vox"]) {
    if (sendsOf(eye.snapshot()).some((s) => s.name === name)) continue;
    await run(newSendPlan(eye, name, [1, 2]));
    await until(name, () => sendsOf(eye.snapshot()).some((s) => s.name === name));
  }

  /** What each output plays by `peer`: {3: "Mix 1"}. */
  const plays = (peer) => {
    const out = {};
    for (const s of subscriptionsOf(peer.snapshot())) for (const [ch, p] of s.map) out[p.Index] = `${s.name} ${ch}`;
    return Object.fromEntries(Object.entries(out).sort(([a], [b]) => a - b));
  };
  /** The engine set to play `want`, one subscription a stream, whatever it had. */
  const set = async (want, people) => {
    const has = () => same(plays(eye), want) && subscriptionsOf(eye.snapshot()).length === new Set(Object.values(want).map((x) => x.split(" ")[0])).size;
    if (!has()) {
      for (const s of subscriptionsOf(eye.snapshot())) await eye.call("DeleteEndpoint", [s.id]);
      await until("nothing", () => same(plays(eye), {}));
      const by = {};
      for (const [o, what] of Object.entries(want)) (by[what.split(" ")[0]] ??= []).push([Number(what.split(" ")[1]), { Direction: 2, Index: Number(o) }]);
      const { newSubscription } = await import("../page.mjs");
      let n = 100;
      for (const [name, map] of Object.entries(by)) await eye.call("AddEndpoint", [newSubscription(name, map, n++), "Running"]);
      await until("the start", has);
    }
    const ids = (p) => subscriptionsOf(p.snapshot()).map((s) => s.id);
    await until("all have read it", () => people.every((p) => !p.peer.pending && same(ids(p.peer), ids(eye)) && same(plays(p.peer), want)));
  };
  let old = null;
  if (process.env.OLD_PAGE) {
    const dir = resolve(process.env.OLD_PAGE);
    const { Network, useCore } = await import(pathToFileURL(join(dir, "page.mjs")).href);
    const its = await import(pathToFileURL(join(dir, "anyway_control_web.js")).href);
    const part = await its.default({ module_or_path: readFileSync(join(dir, "anyway_control_web_bg.wasm")) });
    const rest = new WebAssembly.Module(readFileSync(join(dir, "anyway_control_web_rest.wasm")));
    new WebAssembly.Instance(rest, { [WebAssembly.Module.imports(rest)[0].module]: part });
    useCore(its);
    old = { Network, glue: its };
  }
  /** A person: a page's Network of its own, `ms` away. `from`: another page's modules. */
  const person = async (ms = 0, from = process.env.E2E_ALL_OLD ? old : null) => {
    const way = ms ? await slowWay(web, ms) : null;
    const homeUrl = `ws://127.0.0.1:${way?.port ?? web}/`;
    const network = new (from?.Network ?? Network)({ homeUrl, glue: from?.glue ?? glue, WebSocketImpl: WebSocket, now: () => performance.now(), onChange: () => {} });
    network.start?.();
    const p = {
      network,
      get peer() {
        return network.peers.get(normalUrl(homeUrl));
      },
      /** Presses after `wait` ms: "" when told it is made, else what is said. */
      press: async (wait, name, channel, output, on = true) => {
        await sleep(wait);
        return network.route(normalUrl(homeUrl), { name, channel, output }, on).then(() => "", (e) => e.message || "refused");
      },
      close: () => (network.close?.(), network.peers.forEach((x) => x.close()), way?.close()),
    };
    await until("a person's page", () => p.peer?.reachable && Array.isArray(p.peer.endpoints) && p.peer.states !== null);
    return p;
  };
  /**
   * `rounds` rounds from `start`: `presses(i)` gives each person's [wait, name, channel, output,
   * on]. Counts what somebody was told is made and is not there (`also`: more to look at).
   */
  const rounds = async (what, people, start, presses, { n = ROUNDS, also = null } = {}) => {
    let [lost, refused, apart] = [0, 0, 0];
    const words = new Set();
    for (let i = 0; i < n; i++) {
      await set(start, people);
      const list = presses(i);
      const told = await Promise.all(list.map((x, k) => people[k].press(...x)));
      const agree = () => people.every((p) => same(plays(p.peer), plays(eye)));
      await sleep(60);
      await until("they agree", agree, 5000).catch(() => (apart += 1));
      const is = plays(eye);
      const bad = also
        ? also(is, told, list)
        : list.some(([, name, ch, o, on = true], k) => told[k] === "" && (is[o] === `${name} ${ch}`) !== on) ||
          // And nobody's change took another output with it.
          Object.entries(start).some(([o, was]) => !list.some((x) => String(x[3]) === o) && is[o] !== was);
      if (bad) lost += 1;
      for (const w of told) if (w) words.add(w), (refused += 1);
    }
    ok(lost === 0 && refused === 0 && apart === 0, `crossing: ${what}: ${lost} of ${n} lost, ${refused} refused, ${apart} seen differently${words.size ? ` (${[...words].join("; ")})` : ""}`);
  };

  const START = { 1: "Mix 1", 2: "Mix 2" };
  const near = [await person(), await person(), await person()];
  const far = [await person(80), await person(80), await person(150)];
  const span = (i, from, to) => from + ((to - from) * (i % 10)) / 9;
  const on = (o, wait = 0) => [wait, "Mix", 1, o];

  await rounds("two people in one instant", near.slice(0, 2), START, () => [on(3), on(4)]);
  await rounds("20 to 60 ms apart", near.slice(0, 2), START, (i) => [on(3), on(4, span(i, 20, 60))]);
  await rounds("on a slow way", far.slice(0, 2), START, (i) => [on(3), on(4, span(i, 0, 250))]);
  await rounds("one near, one far", [near[0], far[2]], START, (i) => [on(3, span(i, 0, 400)), on(4)]);
  await rounds("three people, one takes away", near, START, (i) => [on(3), on(4, span(i, 0, 20)), [span(i, 0, 40), "Mix", 1, 1, false]]);
  await rounds("the stream's first two routes", near.slice(0, 2), {}, () => [on(3), on(4)]);
  await rounds("the last route off, another on", near.slice(0, 2), { 1: "Mix 1" }, (i) => [[span(i, 0, 40), "Mix", 1, 1, false], on(4, span(9 - i, 0, 40))]);
  await rounds("the same, on a slow way", far.slice(0, 2), { 1: "Mix 1" }, (i) => [[span(i, 0, 200), "Mix", 1, 1, false], on(4, span(9 - i, 0, 200))]);
  await rounds("two streams for two outputs of a third", near.slice(0, 2), START, () => [[0, "Vox", 1, 1], [0, "Vox", 2, 2]], { also: (is) => !same(is, { 1: "Vox 1", 2: "Vox 2" }) });
  const later = (is, told, [a, b]) => (is[3] !== "Mix 1" && is[3] !== "Mix 2") || (b[0] - a[0] > 40 && is[3] !== "Mix 2");
  await rounds("the very same output: the later holds", near.slice(0, 2), START, (i) => [on(3), [span(i, 0, 120), "Mix", 2, 3]], { also: later });

  // An engine killed in the middle and started again: who is told it is made has it.
  let [wrong, sure] = [0, 0];
  for (let i = 0; i < ROUNDS; i++) {
    await set(START, near);
    const asked = [near[0].press(0, "Mix", 1, 3), near[1].press(5, "Mix", 1, 4)];
    await sleep(span(i, 0, 45));
    engine.child.stoppedByTest = true;
    engine.child.kill("SIGKILL");
    const told = await Promise.all(asked);
    eye.close();
    engine = await begin(true);
    eye = await checker(engine);
    const is = plays(eye);
    sure += told.filter((x) => x === "").length;
    if ((told[0] === "" && is[3] !== "Mix 1") || (told[1] === "" && is[4] !== "Mix 1") || is[1] !== "Mix 1") wrong += 1;
    await until("all are back", () => near.every((p) => p.peer.reachable && same(plays(p.peer), is)), 40000);
    // The next press of each goes through.
    const next = await Promise.all([near[0].press(0, "Mix", 1, 5), near[1].press(0, "Mix", 1, 6)]);
    if (!same(next, ["", ""]) || plays(eye)[5] !== "Mix 1" || plays(eye)[6] !== "Mix 1") wrong += 1;
  }
  ok(wrong === 0, `crossing: the engine killed in between: ${wrong} of ${ROUNDS} wrong (${sure} of ${2 * ROUNDS} told it was made)`);
  far.forEach((p) => p.close());

  // At random, three people near: each output is one person's, so what it ends as is known.
  let dice = Number(process.env.E2E_SEED) || 20261228;
  const roll = (n) => ((dice = (dice * 1103515245 + 12345) % 2147483648), (dice >> 8) % n);
  let [missed, pressed, said] = [0, 0, new Set()];
  await set(START, near);
  for (let i = 0; i < 5 * ROUNDS; i++) {
    await Promise.all(near.map(async (p, k) => {
      const o = 1 + k + 3 * roll(4);
      const [name, ch] = [["Mix", "Vox"][roll(2)], 1 + roll(2)];
      const was = plays(p.peer)[o];
      const off = was && roll(2);
      const [n, c] = off ? [was.split(" ")[0], Number(was.split(" ")[1])] : [name, ch];
      if (!off && was === `${n} ${c}`) return;
      pressed += 1;
      const told = await p.press(roll(60), n, c, o, !off);
      if (told) said.add(told);
      await sleep(80);
      if ((plays(eye)[o] === `${n} ${c}`) !== !off) missed += 1;
    }));
  }
  ok(missed === 0 && said.size === 0, `crossing: three people at random: ${missed} of ${pressed} lost (${[...said].join("; ")})`);

  if (old) {
    const one = await person(0, old);
    await rounds("an old page alone", [one], START, () => [on(3)]);
    // It gives its map whole, so it undoes what it has not read yet, as before; the new page never does.
    await rounds("an old page, and a new one 100 ms later", [one, near[0]], START, () => [on(3), on(4, 100)]);
    await rounds("a new page, and an old one that has read it", [near[0], one], START, () => [on(3), on(4, 500)]);
    one.close();
  }

  // Two browsers. First each a press at once, then a TAKE of 20 beside one person's single press.
  const second = await t.startSecond();
  const pages = [];
  for (const b of [browser, second]) {
    const p = pageOf(b, t, `http://127.0.0.1:${web}/`);
    await p.open(1, { width: 2200 });
    pages.push(p);
  }
  const col = (o) => outputColKey(normalUrl(engine.ws), o);
  const seen = async (p) => Object.fromEntries((await p.on()).map((x) => x.match(/^(.*) → .* Out (\d+)$/)).filter(Boolean).map((m) => [m[2], m[1]]).sort(([a], [b]) => a - b));
  const shown = (what) => until(what, async () => same(await seen(pages[0]), plays(eye)) && same(await seen(pages[1]), plays(eye)), 5000).then(() => true, () => false);
  let lost = 0;
  for (const p of pages) await t.lockTo(p.browser, "direct");
  for (let i = 0; i < ROUNDS; i++) {
    await set(START, near);
    await shown("the start is drawn");
    await sleep(900);
    const at = [await t.cellAt(browser, "Mix 1", col(3)), await t.cellAt(second, "Mix 1", col(4))];
    await Promise.all([browser.click(at[0]), second.click(at[1])]);
    const both = await until("both", () => plays(eye)[3] === "Mix 1" && plays(eye)[4] === "Mix 1", 3000).then(() => true, () => false);
    if (!both || !(await shown("what is set is drawn"))) lost += 1;
  }
  ok(lost === 0, `crossing: two browsers pressed at once: ${lost} of ${ROUNDS} lost`);
  lost = 0;
  const say = new Set();
  for (let i = 0; i < ROUNDS; i++) {
    await set(START, near);
    await t.lockTo(browser, "edit");
    await shown("the start is drawn");
    await sleep(900);
    for (let o = 3; o <= 22; o++) await pages[0].cell(o % 2 ? "Mix 1" : "Vox 1", col(o));
    await pages[0].says("Take 20");
    await sleep(900);
    const asked = near[0].press(span(i, 0, 60), "Mix", 2, 23);
    const [told] = await Promise.all([asked, pages[0].press()]);
    if (told) say.add(told);
    const all = () => {
      const is = plays(eye);
      return is[23] === "Mix 2" && is[1] === "Mix 1" && Array.from({ length: 20 }, (_, k) => k + 3).every((o) => is[o] === (o % 2 ? "Mix 1" : "Vox 1"));
    };
    const made = await until("all 21", all, 4000).then(() => true, () => false);
    if (told || !made || !(await shown("what is set is drawn"))) lost += 1;
    const l = await until("the take over", async () => ((l) => /taken/.test(l.line) && l)(await pages[0].lock()), 5000).catch(() => pages[0].lock());
    if (l.bad || !/^20 taken/.test(l.line)) say.add(l.line);
    await t.lockTo(browser, "locked");
  }
  ok(lost === 0 && say.size === 0, `crossing: a TAKE of 20 beside a single press: ${lost} of ${ROUNDS} lost (${[...say].join("; ")})`);
  near.forEach((p) => p.close());
  eye.close();
}
