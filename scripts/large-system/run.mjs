// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// A large network and its turnover, measured on a real engine: see README.md beside this file.
//   node scripts/large-system/run.mjs short|sizes|turnover|year|names|page [options]
import { parseArgs } from "node:util";
import { DanteDevice, EngineAd, MdnsSide, SapDevice, SapSide, sendAudio, TTLS } from "./devices.mjs";
import * as b from "./bench.mjs";
import { open, treeMemory } from "./browser.mjs";
import { writeFileSync } from "node:fs";

const { values: opt, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    devices: { type: "string", default: "50,200,500,1000" },
    engines: { type: "string", default: "2" },
    rounds: { type: "string", default: "50" },
    crew: { type: "string", default: "300" },
    round: { type: "string", default: "90" },
    ads: { type: "string", default: "0" },
    overlap: { type: "boolean", default: false },
    ttl: { type: "string", default: "120" },
  },
});
const mode = positionals[0] ?? "short";
const ENGINES = Number(opt.engines);
await b.isolate();
TTLS.host = Number(opt.ttl);

const say = (...x) => console.log(...x);
let failed = 0;
const check = (ok, what) => {
  say(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failed += 1;
};

const mdns = new MdnsSide(b.SIM);
const sap = new SapSide(b.SIM);
await mdns.open();
await sap.open();

const hex = (n, w) => n.toString(16).padStart(w, "0");
/** Dante device `i` of crew `crew`: a name, address and ID of its own. */
const dante = (crew, i) => new DanteDevice({ name: `Crew ${crew} box ${String(i).padStart(4, "0")}`, ip: `10.77.${4 + ((crew * 8 + (i >> 8)) % 240)}.${i & 255}`, id: `001dc1fffe${hex(crew, 2)}${hex(i, 4)}`, host: `box-${crew}-${i}` });
/** AES67 sender `i` of crew `crew`: 1 to 8 streams. */
const sender = (crew, i) =>
  new SapDevice({
    ip: `10.77.2.${i + 1}`,
    streams: Array.from({ length: 1 + (i % 8) }, (_, k) => ({ name: `Crew ${crew} sender ${i} : ${k + 1}`, group: `239.70.${(crew * 100 + i) % 256}.${k + 1}`, session: (crew + 1) * 100_000 + i * 10 + k })),
  });
/** A network of `n` devices: one in ten an AES67 sender, the others Dante devices. */
const crewOf = (crew, n) => ({ dante: Array.from({ length: n - Math.floor(n / 10) }, (_, i) => dante(crew, i)), sap: Array.from({ length: Math.floor(n / 10) }, (_, i) => sender(crew, i)) });
const streamsIn = (c) => c.sap.reduce((n, d) => n + d.streams.length, 0);

const metricsPort = 9100;
async function first(extra = []) {
  const e = await b.startEngine(1, "Main rack", ["--metrics", String(metricsPort), ...extra]);
  const p = await b.reader(e);
  p.metricsAt = `http://${b.engineIp(1)}:${metricsPort}/metrics`;
  return [e, p];
}
const alertsNow = (p) => (p.alerts ?? []).map((a) => a.text ?? a.detail ?? JSON.stringify(a, (_, v) => (typeof v === "bigint" ? Number(v) : v)));
async function program(e2name = "Playout") {
  const e = await b.startEngine(2, e2name, ["--send-on-wifi", "--send-own-clock"]);
  const p = await b.reader(e);
  await b.addSend(p, "Programme");
  return [e, p];
}
async function listen(p, name = "Programme") {
  await b.subscribe(p, name);
  await b.until(`${name} received`, () => p.states.some((s) => s.fine === 3), 90_000);
  return b.subscriptionsOf(p.snapshot())[0].id;
}
/** Waits until the listed device count holds still for `ms`. */
async function settled(p, ms = 8000) {
  let [n, at] = [-1, 0];
  for (const end = Date.now() + 240_000; Date.now() < end; await b.sleep(200)) {
    const now = p.devicesFound.length;
    if (now !== n) [n, at] = [now, Date.now()];
    else if (Date.now() - at > ms) break;
  }
  return n;
}

async function sizes() {
  for (const n of opt.devices.split(",").map(Number)) {
    const [e, p] = await first();
    const others = [];
    for (let i = 2; i <= ENGINES; i++) others.push(b.startEngine(i, `Engine ${String(i).padStart(3, "0")}`));
    const engines = await Promise.all(others);
    if (engines.length) await b.until("the other engines listed", () => p.devicesFound.filter((d) => d.wsUrl).length >= engines.length, 120_000).catch((x) => say(String(x), p.devicesFound.length));
    const empty = b.figures(e.child.pid);
    const ads = Array.from({ length: Number(opt.ads) }, (_, i) => new EngineAd({ name: `Rack ${String(i).padStart(4, "0")}`, ip: `10.77.3.${i & 255}`, id: `aa${hex(i, 30)}`, host: `rack-${i}` }));
    for (const d of ads) mdns.up(d);
    const c = crewOf(1, n);
    const t0 = performance.now();
    for (const d of c.dante) mdns.up(d);
    for (const d of c.sap) sap.up(d);
    const got = await settled(p);
    const times = c.dante.map((d) => p.listed.get(d.name)).filter(Boolean).map((l) => l.from - t0);
    const loaded = b.figures(e.child.pid);
    await b.sleep(30_000);
    const idle = b.figures(e.child.pid);
    say(`\n== ${n} devices (${c.dante.length} Dante, ${c.sap.length} AES67 senders with ${streamsIn(c)} streams), ${ENGINES} engines`);
    const adsGot = ads.filter((d) => p.listed.get(d.name)?.to === null).length;
    if (ads.length) say(`engines announced only: ${adsGot} of ${ads.length} listed`);
    say(`listed: ${got - engines.length - adsGot} of ${c.dante.length} Dante, ${engines.length} engines, ${p.streamsSeen?.length} of ${streamsIn(c)} streams`);
    say(`listed after: ${times.length ? b.spread(times) : "never"}`);
    say(`memory: ${(empty.rss / 1024).toFixed(1)} MiB before, ${(idle.rss / 1024).toFixed(1)} after (anonymous ${(empty.anon / 1024).toFixed(1)} -> ${(idle.anon / 1024).toFixed(1)})`);
    say(`CPU: ${b.cpuBetween(empty, loaded).toFixed(1)} % while they came, ${b.cpuBetween(loaded, idle).toFixed(1)} % after; threads ${idle.threads}, files ${idle.files}`);
    say(`alerts: ${JSON.stringify(alertsNow(p))}`);
    say(`queries heard ${mdns.queries}, answers sent ${mdns.sent}`);
    p.close();
    for (const d of c.dante) mdns.down(d, false);
    for (const d of [...ads]) mdns.down(d, false);
    for (const d of c.sap) sap.down(d, false);
    await Promise.all([e, ...engines].map((x) => b.stopEngine(x)));
  }
}

async function turnover() {
  const n = Number(opt.crew);
  const [e, p] = await first();
  await program();
  const id = await listen(p);
  const house = crewOf(0, 50);
  for (const d of house.dante) mdns.up(d);
  for (const d of house.sap) sap.up(d);
  await settled(p);
  const quiet0 = await b.audio(p, id);
  await b.sleep(60_000);
  const quiet1 = await b.audio(p, id);
  say("audio, 60 s with nothing coming or going:", JSON.stringify(b.less(quiet0, quiet1)));
  for (const [what, together] of [["one after another over 60 s", false], ["all at once", true]]) {
    const c = crewOf(together ? 2 : 1, n);
    const at = new Map();
    const f0 = b.figures(e.child.pid);
    const a0 = await b.audio(p, id);
    for (const [i, d] of c.dante.entries()) {
      at.set(d.name, performance.now());
      mdns.up(d);
      if (!together) await b.sleep(60_000 / c.dante.length);
      else if (i % 50 === 49) await b.sleep(5);
    }
    for (const d of c.sap) sap.up(d);
    await settled(p, 15_000);
    const f1 = b.figures(e.child.pid);
    const a1 = await b.audio(p, id);
    const times = c.dante.filter((d) => p.listed.get(d.name)?.to === null).map((d) => p.listed.get(d.name).from - at.get(d.name));
    say(`\n== load-in of ${n}, ${what}: ${times.length} of ${c.dante.length} Dante devices listed: ${times.length ? b.spread(times) : ""}`);
    say(`CPU ${b.cpuBetween(f0, f1).toFixed(1)} %, memory ${(f0.rss / 1024).toFixed(1)} -> ${(f1.rss / 1024).toFixed(1)} MiB; streams ${p.streamsSeen.length}; alerts ${JSON.stringify(alertsNow(p))}`);
    say("audio meanwhile:", JSON.stringify(b.less(a0, a1)));
    const gone = performance.now();
    c.dante.forEach((d, i) => mdns.down(d, i % 5 === 0)); // one in five says goodbye
    for (const d of c.sap) sap.down(d, false);
    const names = c.dante.filter((d) => p.listed.get(d.name)?.to === null).map((d) => [d.name, c.dante.indexOf(d) % 5 === 0]);
    await b.until("the crew no longer listed", () => names.every(([x]) => p.listed.get(x).to !== null), 400_000, 500).catch((x) => say(String(x)));
    const f2 = b.figures(e.child.pid);
    const of = (bye) => names.filter(([x, g]) => g === bye && p.listed.get(x).to !== null).map(([x]) => p.listed.get(x).to - gone);
    say(`== load-out: with a goodbye ${b.spread(of(true))}; power pulled ${b.spread(of(false))}; still listed ${names.filter(([x]) => p.listed.get(x).to === null).length}`);
    await b.until("their streams gone", () => !p.streamsSeen.some((s) => s.name.startsWith("Crew 1 ") || s.name.startsWith("Crew 2 ")), 420_000, 500).catch((x) => say(String(x)));
    say(`their streams gone after ${((performance.now() - gone) / 1000).toFixed(0)} s`);
    say(`CPU ${b.cpuBetween(f1, f2).toFixed(1)} %; memory ${(b.figures(e.child.pid).rss / 1024).toFixed(1)} MiB`);
    say("audio meanwhile:", JSON.stringify(b.less(a1, await b.audio(p, id))));
  }
  say("disk:", JSON.stringify(b.disk(e.dir)));
  check((await b.audio(p, id)).missing === quiet0.missing, "the stream playing never went missing");
}

async function year() {
  const [n, rounds, length] = [Number(opt.crew), Number(opt.rounds), Number(opt.round) * 1000];
  const [e, p] = await first();
  await program();
  const id = await listen(p);
  const a0 = await b.audio(p, id);
  const f0 = b.figures(e.child.pid);
  say(`round 0: ${(f0.rss / 1024).toFixed(1)} MiB (anonymous ${(f0.anon / 1024).toFixed(1)}), files ${f0.files}, disk ${JSON.stringify(b.disk(e.dir))}`);
  let last = f0;
  for (let r = 1; r <= rounds; r++) {
    const c = crewOf(r, n);
    const end = Date.now() + length;
    for (const [i, d] of c.dante.entries()) {
      mdns.up(d);
      if (i % 50 === 49) await b.sleep(50);
    }
    for (const d of c.sap) sap.up(d);
    await b.sleep(length / 3);
    const shown = c.dante.filter((d) => p.listed.get(d.name)?.to === null).length;
    // One in five says goodbye; the others lose power.
    c.dante.forEach((d, i) => mdns.down(d, i % 5 === 0));
    c.sap.forEach((d, i) => sap.down(d, i % 5 === 0));
    await b.sleep(end - Date.now());
    const f = b.figures(e.child.pid);
    say(`round ${r}: ${shown}/${c.dante.length} Dante listed; ${(f.rss / 1024).toFixed(1)} MiB (anonymous ${(f.anon / 1024).toFixed(1)}), CPU ${b.cpuBetween(last, f).toFixed(1)} %, threads ${f.threads}, files ${f.files}; left ${p.devicesFound.length} devices, ${p.streamsSeen.length} streams`);
    last = f;
  }
  await b.sleep(Math.max(TTLS.host * 1000, 330_000));
  const f = b.figures(e.child.pid);
  say(`all gone: ${(f.rss / 1024).toFixed(1)} MiB (anonymous ${(f.anon / 1024).toFixed(1)}, peak ${(f.peak / 1024).toFixed(1)}), left ${p.devicesFound.length} devices, ${p.streamsSeen.length} streams`);
  say("disk:", JSON.stringify(b.disk(e.dir)));
  say("history held:", p.history?.length, "events:", p.events?.length);
  say("audio over the whole run:", JSON.stringify(b.less(a0, await b.audio(p, id))));
}

/** Whether an engine ever takes a new device for an old one: by a stream's name, by its address. */
async function names() {
  const [e, p] = await first();
  const state = () => {
    const s = p.states[0];
    return JSON.stringify(s, (_, v) => (typeof v === "bigint" ? Number(v) : v));
  };
  const history = () => (p.history ?? []).slice(0, 6).map((h) => h.line ?? h.text);
  const box = (ip, name, group, session) => new SapDevice({ ip, streams: [{ name, group, session }] });

  const old = box("10.77.2.1", "Lectern", "239.71.0.1", 11);
  sap.up(old);
  let rtp = sendAudio(b.SIM, "239.71.0.1", 5004, 1000);
  const id = await listen(p, "Lectern");
  say("patched and playing:", state());

  say("\n-- another box announces the name while the first plays");
  const rival = box("10.77.2.2", "Lectern", "239.71.0.2", 22);
  if (opt.overlap) sap.up(rival);
  let rtp2 = sendAudio(b.SIM, "239.71.0.2", 5004, 2000);
  await b.sleep(8000);
  say(state(), alertsNow(p), history());

  say("\n-- the first loses its power: another box has the name");
  sap.down(old, !opt.overlap);
  rtp.stop();
  if (!opt.overlap) await b.sleep(5000), sap.up(rival);
  await b.sleep(8000);
  const x0 = await b.audio(p, id);
  await b.sleep(2000);
  const moved = b.less(x0, await b.audio(p, id));
  say("packets taken from the other box in 2 s:", moved.received);
  say(state(), alertsNow(p), history());
  const byName = moved.received > 0;

  sap.down(rival, true);
  rtp2.stop();

  say("\n-- another subscription; its box is switched off properly (a goodbye), and later a box of another name sends to the same multicast address");
  const mic = box("10.77.2.4", "Pulpit", "239.71.0.4", 44);
  sap.up(mic);
  rtp = sendAudio(b.SIM, "239.71.0.4", 5004, 1000);
  await b.subscribe(p, "Pulpit", 2);
  const of = () => p.states.find((s) => s.name === "Pulpit");
  await b.until("Pulpit received", () => of()?.fine === 3);
  const mine = of().id;
  sap.down(mic, true);
  rtp.stop();
  await b.sleep(10_000);
  say("gone:", JSON.stringify(of()), history());
  const third = box("10.77.2.3", "Dressing room mic", "239.71.0.4", 33);
  sap.up(third);
  rtp2 = sendAudio(b.SIM, "239.71.0.4", 5004, 3000);
  await b.sleep(45_000);
  const y0 = await b.audio(p, mine);
  await b.sleep(2000);
  const reused = b.less(y0, await b.audio(p, mine));
  say("packets of \"Dressing room mic\" played as \"Pulpit\" in 2 s:", reused.received);
  say(JSON.stringify(of()), alertsNow(p), history());
  const byAddress = reused.received > 0;
  rtp2.stop();
  say(`\nRESULT a new box with the old one's stream name is played as it: ${byName}; one with another name but the old one's multicast address: ${byAddress}`);
}

/** The routing page on a network of each size, in each browser CHROME and FIREFOX name. */
async function page() {
  for (const n of opt.devices.split(",").map(Number)) {
    const [e, p] = await first();
    const others = [];
    for (let i = 2; i <= ENGINES; i++) others.push(b.startEngine(i, `Engine ${String(i).padStart(3, "0")}`));
    await Promise.all(others);
    const c = crewOf(1, n);
    for (const d of c.dante) mdns.up(d);
    for (const d of c.sap) sap.up(d);
    await settled(p);
    say(`\n== ${n} devices, ${ENGINES} engines; the engine lists ${p.devicesFound.length} devices, ${p.streamsSeen.length} streams`);
    for (const [kind, bin] of [["chrome", process.env.CHROME], ["firefox", process.env.FIREFOX]]) {
      if (!bin) continue;
      const w = await open[kind](bin);
      try {
        const t0 = performance.now();
        await w.navigate(e.url);
        const look = `JSON.stringify({ rows: document.querySelectorAll('#matrix tbody tr').length, cells: document.querySelectorAll('#matrix button.x').length, engines: document.querySelectorAll('#matrix thead th.device').length, nodes: document.getElementsByTagName('*').length })`;
        let [last, first1, lastAt] = ["", 0, 0];
        for (const end = Date.now() + 180_000; Date.now() < end; await b.sleep(100)) {
          const now = await w.evaluate(look).catch(() => "");
          if (now && !first1 && JSON.parse(now).rows) first1 = performance.now() - t0;
          if (now !== last) [last, lastAt] = [now, performance.now()];
          else if (performance.now() - lastAt > 8000) break;
        }
        say(`${w.name}: first rows ${(first1 / 1000).toFixed(1)} s, whole ${((lastAt - t0) / 1000).toFixed(1)} s, ${last}, ${treeMemory(w.child.pid).toFixed(0)} MiB in all`);
        // Each: from the press to the second frame after it, five times.
        const press = await w.evaluate(`(async () => {
          const frame = () => new Promise((r) => requestAnimationFrame(r));
          const out = [];
          for (let i = 0; i < 6; i++) {
            const f = document.querySelector('#matrix tbody button.fold');
            if (!f) return JSON.stringify('nothing to fold');
            const t = performance.now();
            f.click();
            await frame(); await frame();
            out.push(Math.round(performance.now() - t));
            await new Promise((r) => setTimeout(r, 300));
          }
          return JSON.stringify(out);
        })()`);
        if (w.profile) {
          const once = `(async () => { const f = document.querySelector('#matrix tbody button.fold'); f?.click(); await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); return ''; })()`;
          await w.evaluate(once);
          say("  profile of unfolding all:", JSON.stringify(await w.profile(() => w.evaluate(once)), null, 1));
          say("  profile of 5 s at rest:", JSON.stringify(await w.profile(() => b.sleep(5000)), null, 1));
        }
        const scroll = await w.evaluate(`(async () => {
          const frame = () => new Promise((r) => requestAnimationFrame(r));
          const all = [document.scrollingElement, ...document.querySelectorAll('*')].filter((x) => x.scrollHeight > x.clientHeight + 200 && /auto|scroll/.test(getComputedStyle(x).overflowY) || x === document.scrollingElement);
          const s = all.sort((a, b) => (b.scrollHeight - b.clientHeight) - (a.scrollHeight - a.clientHeight))[0];
          const out = [];
          let t = performance.now();
          for (let i = 0; i < 60; i++) { s.scrollTop += 150; await frame(); const now = performance.now(); out.push(now - t); t = now; }
          out.sort((a, b) => a - b);
          return JSON.stringify({ median: Math.round(out[30]), most: Math.round(out[59]), height: s.scrollHeight });
        })()`);
        // The longest the page did not answer in 20 s of a hundred devices coming and going.
        const stall = w.evaluate(`(async () => { let [m, t] = [0, performance.now()]; const end = t + 20000; while (t < end) { await new Promise((r) => setTimeout(r, 10)); const now = performance.now(); m = Math.max(m, now - t); t = now; } return JSON.stringify(Math.round(m)); })()`);
        const more = Array.from({ length: 100 }, (_, i) => dante(9, i));
        for (const d of more) mdns.up(d), await b.sleep(80);
        for (const d of more) mdns.down(d, true), await b.sleep(80);
        say(`  fold press to drawn (ms) ${press}; scroll frame (ms) ${scroll}; longest stall while 100 come and go (ms) ${await stall}`);
        const said = await w.evaluate(`JSON.stringify([...document.querySelectorAll('header *, .note, [role=status], [role=alert]')].filter((x) => !x.children.length && /not opened|at most|not listed/.test(x.textContent)).map((x) => x.textContent).concat([...document.querySelectorAll('*')].filter((x) => !x.children.length && x.offsetParent && /not opened/.test(x.textContent)).map((x) => 'shown: ' + x.textContent)))`);
        say(`  said of limits: ${said}`);
        if (process.env.SCREENSHOTS) writeFileSync(`${process.env.SCREENSHOTS}/${kind}-${n}-${ENGINES}.png`, Buffer.from(await w.screenshot(), "base64"));
      } finally {
        w.close();
      }
    }
    p.close();
    for (const d of c.dante) mdns.down(d, false);
    for (const d of c.sap) sap.down(d, false);
    const all = [e, ...(await Promise.all(others))];
    await Promise.all(all.map((x) => b.stopEngine(x)));
  }
}

/** Under a minute, for the gates: a small load-in and load-out, with the audio kept playing. */
async function short() {
  TTLS.host = 10;
  const [, p] = await first();
  await program();
  const id = await listen(p);
  const c = crewOf(1, 100);
  const a0 = await b.audio(p, id);
  for (const d of c.dante) mdns.up(d);
  for (const d of c.sap) sap.up(d);
  const listed = () => c.dante.filter((d) => p.listed.get(d.name)?.to === null).length;
  await b.until("the load-in listed", () => listed() === c.dante.length, 20_000).catch(() => {});
  check(listed() === c.dante.length, `${listed()} of ${c.dante.length} Dante devices listed`);
  const streams = () => p.streamsSeen.filter((s) => s.name.startsWith("Crew 1 ")).length;
  await b.until("the streams", () => streams() === streamsIn(c), 10_000).catch(() => {});
  check(streams() === streamsIn(c), `${streams()} of ${streamsIn(c)} streams listed`);
  c.dante.forEach((d, i) => mdns.down(d, i % 5 === 0));
  await b.until("the load-out", () => listed() === 0, 25_000).catch(() => {});
  check(listed() === 0, `${listed()} still listed after the load-out`);
  const a = b.less(a0, await b.audio(p, id));
  check(a.missing === 0, `the stream playing never went missing (${JSON.stringify(a)})`);
}

try {
  const run = { short, sizes, turnover, year, names, page }[mode];
  if (!run) throw new Error(`no such measurement: ${mode}`);
  await run();
} catch (e) {
  say(e.stack ?? String(e));
  failed += 1;
}
process.exit(failed ? 1 : 0);
