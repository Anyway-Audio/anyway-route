// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The routing page's Peer and Network, over a stand-in for anyway-control-web's Engine:
// node --test page/tests/
import "./core.mjs";
import test, { after } from "node:test";
import assert from "node:assert/strict";

import {
  GONE_KEPT,
  Attention,
  BEAT_MS,
  HALF_READS,
  DEVICE_ROLE,
  ENGINE_ROLE,
  KEEP_ALIVE_MS,
  MAX_PEERS,
  NO_AID,
  Network,
  PAGE_MAX,
  Peer,
  ROUTES_ROLE,
  ROUTE_MODEL,
  STREAMS_ROLE,
  joinedOps,
  peerSnapshot, takeAnswer, takeOfSet, takeUnheard } from "../page.mjs";

// The objects' usual numbers; the page finds them by role (numbers are not contract), so the
// stand-in gives other ones when asked to.
const STREAMS = 4096;
const DEVICE = 4097;
const ENGINE = 4098;

/**
 * A stand-in for anyway-control-web's Engine: what the page calls is recorded, and the test
 * (or `serve`, an engine's patch kept in memory) says what comes back, as changes.
 */
class FakeEngine {
  constructor(now, options) {
    this.options = options;
    this.roles = { ...FakeEngine.roles };
    this.queue = [];
    this.next = 1;
    this.calls = [];
    this.raw = [];
    this.kick = () => {};
    this.serve = null;
    FakeEngine.last = this;
  }
  transport() {
    return undefined;
  }
  transmit() {
    return new Uint8Array(0);
  }
  takeChanges() {
    const out = this.queue;
    this.queue = [];
    return out;
  }
  nextDeadline() {
    return undefined;
  }
  handleTimeout() {}
  retryNow() {}
  close() {}
  state() {
    return { state: "live", truncated: this.truncated ?? false };
  }
  closed(id) {
    (this.closedIds ??= []).push(id);
  }
  identity() {
    return this.who ?? { name: "Engine", model: ROUTE_MODEL };
  }
  find(role) {
    if (Object.hasOwn(this.roles, role) && this.roles[role] !== null) return this.roles[role];
    throw new Error("no such role");
  }
  object() {
    return { watched: false };
  }
  watch() {}
  value() {
    throw new Error("not watched yet");
  }
  subscribe() {}
  callRaw(ono, level, index, count, bytes) {
    const id = this.next++;
    this.raw.push({ id, ono, level, index, count, bytes: [...bytes] });
    return id;
  }
  call(ono, method, args) {
    const id = this.next++;
    this.calls.push({ id, ono, method, args });
    // The question before a plan (Network.heard) is answered at once, but by a silent device.
    if (method === "GetOperationalState" && !this.silent) this.push({ type: "answer", request: id, ok: true });
    else if (this.serve) this.serve(id, method, args);
    return id;
  }
  push(...changes) {
    this.queue.push(...changes);
  }
}

// The calls a plan makes: those on the transport object (the device manager's, its role read
// when the peer goes live, left out).
const planCalls = (fake) => fake.calls.filter((c) => c.ono !== 1);

// The roles each new stand-in has (a test may change them before it makes a peer).
FakeEngine.roles = { [STREAMS_ROLE]: STREAMS, [DEVICE_ROLE]: DEVICE, [ENGINE_ROLE]: ENGINE };
const glue = { Engine: FakeEngine };

// Every peer and network made, closed when the file is done, so that a failed step leaves no
// clock timer running.
const made = [];
after(() => {
  for (const m of made) for (const p of m.peers ? m.peers.values() : [m]) p.close();
});
const port = (dir, i) => ({ Owner: STREAMS, ID: { Direction: dir, Index: i }, Role: `${dir === 2 ? "Out" : "In"} ${i}` });
const PORTS = [port(2, 1), port(2, 2), port(1, 1), port(1, 2)];
const prop = (id, value, state = "current") => ({ type: "property", ono: STREAMS, id, state, value });
const enc = (s) => Array.from(new TextEncoder().encode(s));
const adaptation = (name) => enc(`anyway-route-stream 1\nname: ${name}\n`);

// OCP.1 values, written as an engine writes them.
const u16 = (v) => [(v >> 8) & 0xff, v & 0xff];
const u32 = (v) => [...u16(Math.floor(v / 65536)), ...u16(v % 65536)];
const u64 = (v) => {
  const b = BigInt(v);
  const out = [];
  for (let s = 56n; s >= 0n; s -= 8n) out.push(Number((b >> s) & 0xffn));
  return out;
};
const str = (s) => [...u16(Array.from(s).length), ...enc(s)];
const state = (id, fine, name) => [...u32(id), fine, ...u16(0), ...str(name), ...str(""), ...u64(0), 0, 0, 0, 0];
const states = (list) => [...u16(list.length), ...list.flat()];
// A PropertyChanged of AnywayDevice's States (3.2).
const statesChanged = (list) => ({
  type: "notification",
  ono: DEVICE,
  event: "1.1",
  data: [...u16(3), ...u16(2), ...states(list), 1],
});
// A receiver's counter set as anyway-control-web gives GetEndpointCounterSet's output.
const counterSet = (id, c) => ({
  ID: u32(id),
  Counters: [c.lost, c.late, c.gaps, c.resyncs].map((v, i) => ({ ID: i + 1, Value: v ?? 0, InitialValue: 0, Role: "", Notifiers: [] })),
});
// A page of a paged list: total, generation, the items (each already bytes).
const page = (total, generation, items) => [...u32(total), ...u32(generation), ...u16(items.length), ...items.flat()];
const found = (name, url, aid = NO_AID) => [
  ...str(name),
  ...str(url),
  ...str(""),
  ...aid.match(/../g).map((h) => parseInt(h, 16)),
  ...u32(0),
];

function livePeer(clock) {
  const peer = new Peer({
    url: "ws://127.0.0.1:1/",
    glue,
    WebSocketImpl: class {},
    now: clock ?? (() => 0),
    onChange: () => {},
  });
  const fake = FakeEngine.last;
  made.push(peer);
  peer.start();
  fake.push({ type: "state", state: "live" });
  peer.drive();
  return { peer, fake };
}

// The members' method indexes (level 3), as the page calls them, with their objects.
const M = {
  deviceInfo: [DEVICE, 1],
  states: [DEVICE, 2],
  sendStates: [DEVICE, 3],
  clock: [DEVICE, 6],
  streamsSeen: [ENGINE, 1],
  devicesFound: [ENGINE, 2],
  alerts: [ENGINE, 4],
  health: [ENGINE, 5],
  events: [ENGINE, 7],
};
const rawOf = (fake, [ono, index]) => fake.raw.filter((r) => r.ono === ono && r.index === index && r.level === 3);
// GetDeviceInfo's answer from the device with ID `aid`.
const deviceInfo = (aid) => [...u16(1), ...aid.match(/../g).map((h) => parseInt(h, 16)), ...u32(0), ...u32(0), ...u32(0), ...u32(0), ...u64(0), 0, ...u64(0), ...u32(0), 0, ...u16(0), ...u16(0), ...u16(0), ...u16(0)];
/** The answers a plan waits for on each connection: who the device is, and its states (none). */
function tellStates(fake, aid = NO_AID, not = "") {
  const bytes = { deviceInfo: deviceInfo(aid), states: states([]), sendStates: states([]) };
  for (const [key, b] of Object.entries(bytes)) {
    if (key !== not) fake.push({ type: "answer", request: rawOf(fake, M[key]).at(-1).id, ok: true, bytes: b });
  }
}
const flush = () => new Promise((resolve) => setImmediate(resolve));

test("nothing is sent to a device that does not answer, and a plan is made after its answer", async () => {
  const net = new Network({ homeUrl: "ws://127.0.0.1:1/", glue, WebSocketImpl: class {}, now: () => performance.now(), onChange: () => {}, answerMs: 250 });
  made.push(net);
  const fake = FakeEngine.last;
  const peer = net.peer(net.homeKey);
  fake.push({ type: "state", state: "live" });
  peer.drive();
  let planned = 0;
  const plan = () => ((planned += 1), { ops: [{ method: "Try", args: [] }] });
  const tried = () => fake.calls.filter((c) => c.method === "Try").length;
  fake.silent = true;
  let ended = 0;
  peer.connectAgain = () => (ended += 1);
  await assert.rejects(net.runNow(peer, plan, "a route"), /^Error: no answer: nothing was sent$/);
  assert.deepEqual([planned, tried(), ended, peer.pending], [0, 0, 1, ""]);
  // A slow way: the answer waits behind others, and those are heard meanwhile.
  peer.connectAgain = () => assert.fail("a connection that is heard is not ended");
  const words = setInterval(() => (peer.lastWord = performance.now()), 50);
  const slow = net.runNow(peer, () => ({ ops: [] }), "a route");
  await new Promise((r) => setTimeout(r, 700));
  clearInterval(words);
  fake.push({ type: "answer", request: fake.calls.at(-1).id, ok: true });
  peer.drive();
  await slow;
  peer.connectAgain = () => (ended += 1);
  // It answers; its call is given up: the connection ends, and nothing more is sent on it.
  fake.silent = false;
  fake.serve = (id) => fake.push({ type: "answer", request: id, ok: false, error: "no answer within the command timeout" });
  const two = () => ((planned += 1), { ops: [{ method: "Try", args: [] }, { method: "Try", args: [] }] });
  await assert.rejects(net.runNow(peer, two, "a route"), /^Error: No answer: maybe made\. Look before you press again\.$/);
  assert.deepEqual([planned, tried(), ended], [1, 1, 2]);
  // The connection goes while the call is out: it may have been made as well; it is made again by itself.
  for (const error of ["the connection is closed: the transport failed", "the connection is closed: nothing heard from the device for three keep-alive intervals"]) {
    fake.serve = (id) => fake.push({ type: "answer", request: id, ok: false, error });
    await assert.rejects(net.runNow(peer, plan, "a route"), /^Error: No answer: maybe made\./);
  }
  assert.equal(ended, 2);
  // A refusal is one.
  fake.serve = (id) => fake.push({ type: "answer", request: id, ok: false, error: "the device answered Locked" });
  await assert.rejects(net.runNow(peer, plan, "a route"), /^Error: the device answered Locked$/);
});

test("an older GetStates answer never overwrites a newer States change in the same batch", () => {
  const { peer, fake } = livePeer();
  const [ask] = rawOf(fake, M.states);
  // One message holds the answer (read before the change) and then the change.
  fake.push(
    { type: "answer", request: ask.id, ok: true, bytes: states([state(2, 1, "Desk")]) },
    statesChanged([state(2, 3, "Desk")]),
  );
  peer.drive();
  assert.equal(peer.states[0].fine, 3);
  // The other way round, the answer is the newer: it is kept.
  peer.readMember("states");
  const again = rawOf(fake, M.states).at(-1);
  fake.push(statesChanged([state(2, 3, "Desk")]), { type: "answer", request: again.id, ok: true, bytes: states([state(2, 7, "Desk")]) });
  peer.drive();
  assert.equal(peer.states[0].fine, 7);
  peer.close();
});

test("a watched value that goes away reads as unknown, not as it was", () => {
  const { peer, fake } = livePeer();
  fake.push(prop("3.10", []));
  peer.drive();
  assert.deepEqual(peer.endpoints, []);
  fake.push(prop("3.10", null, "failed"));
  peer.drive();
  assert.equal(peer.endpoints, null);
  peer.close();
});

test("counters are read while a subscription receives, and the last read and the minute are kept", async () => {
  let t = 0;
  const { peer, fake } = livePeer(() => t);
  const counterCalls = () => fake.calls.filter((c) => c.method === "GetEndpointCounterSet");
  peer.tick();
  assert.equal(counterCalls().length, 0, "nothing receives: no counters read");
  fake.push(statesChanged([state(2, 3, "Desk"), state(5, 1, "Stage")]));
  peer.drive();
  // Each read asks the transport object for each receiving endpoint's counter set, one call each.
  const answer = async (c) => {
    const n = counterCalls().length;
    peer.tick();
    const asked = counterCalls().slice(n);
    assert.deepEqual(
      asked.map((x) => x.args),
      [[2]],
    );
    fake.push({ type: "answer", request: asked[0].id, ok: true, outputs: [counterSet(2, c)] });
    peer.drive();
    await flush();
  };
  await answer({});
  assert.equal(peer.snapshot().rises.size, 0, "one read: nothing to compare");
  t = 2000;
  await answer({ resyncs: 4 });
  let r = peer.snapshot().rises.get(2);
  assert.equal(r.dropping, true);
  assert.equal(r.resyncs, 4);
  assert.equal(r.minute.resyncs, 4);
  // The reads go to the core with the peer's snapshot: it judges the routes from them.
  assert.equal(peerSnapshot(peer.snapshot()).counterReads.length, 2);
  // Steady for a while: the last read is clean, the minute still holds the 4.
  for (t = 4000; t <= 50000; t += 2000) await answer({ lost: t / 2000, resyncs: 4 });
  r = peer.snapshot().rises.get(2);
  assert.equal(r.dropping, false);
  assert.equal(r.minute.resyncs, 4);
  // A minute on, they are out of it.
  for (; t <= 70000; t += 2000) await answer({ resyncs: 4 });
  r = peer.snapshot().rises.get(2);
  assert.equal(r.minute.resyncs, 0);
  assert.ok(r.minute.ms <= 60000 && r.minute.ms >= 58000, String(r.minute.ms));
  // A tick while a read is under way asks nothing more.
  const n = counterCalls().length;
  peer.tick();
  peer.tick();
  assert.equal(counterCalls().length, n + 1);
  fake.push({ type: "answer", request: counterCalls().at(-1).id, ok: true, outputs: [counterSet(2, { resyncs: 4 })] });
  peer.drive();
  await flush();
  // When nothing receives any more, the counts are dropped.
  fake.push(statesChanged([state(2, 1, "Desk")]));
  peer.drive();
  peer.tick();
  assert.equal(peer.snapshot().rises, null);
  peer.close();
});

test("the page asks each device for a 10 s keep-alive", () => {
  const { fake } = livePeer();
  assert.deepEqual(fake.options, { keepAliveMs: KEEP_ALIVE_MS });
  assert.equal(KEEP_ALIVE_MS, 10000);
});

test("both objects are found by role, whatever their numbers, and each is subscribed to", () => {
  const saved = FakeEngine.roles;
  FakeEngine.roles = { [STREAMS_ROLE]: 7000, [DEVICE_ROLE]: 7001, [ENGINE_ROLE]: 7002 };
  const subs = [];
  const { peer, fake } = (() => {
    const orig = FakeEngine.prototype.subscribe;
    FakeEngine.prototype.subscribe = function (ono, ev) {
      subs.push([ono, ev]);
    };
    try {
      return livePeer();
    } finally {
      FakeEngine.prototype.subscribe = orig;
      FakeEngine.roles = saved;
    }
  })();
  // Their PropertyChanged, AnywayDevice's HistoryAdded (3.1), and the device manager's
  // PropertyChanged (its name, its operational state).
  assert.deepEqual(subs, [
    [7001, "1.1"],
    [7002, "1.1"],
    [7001, "3.1"],
    [1, "1.1"],
  ]);
  assert.ok(rawOf(fake, [7001, 2]).length, "GetStates asked of AnywayDevice");
  assert.ok(rawOf(fake, [7002, 4]).length, "GetAlerts asked of AnywayEngine");
  assert.equal(peer.snapshot().hasEngine, true);
  peer.close();
});

test("a device with AnywayDevice and no AnywayEngine is read, and nothing of an engine is asked", () => {
  const saved = FakeEngine.roles;
  FakeEngine.roles = { [STREAMS_ROLE]: STREAMS, [DEVICE_ROLE]: DEVICE };
  let made;
  try {
    made = livePeer();
  } finally {
    FakeEngine.roles = saved;
  }
  const { peer, fake } = made;
  assert.equal(peer.snapshot().isAnyway, true);
  assert.equal(peer.snapshot().hasEngine, false);
  assert.ok(rawOf(fake, M.states).length);
  assert.ok(rawOf(fake, M.clock).length);
  assert.equal(fake.raw.filter((r) => r.ono === ENGINE).length, 0);
  peer.tick();
  assert.equal(fake.raw.filter((r) => r.ono === ENGINE).length, 0);
  assert.deepEqual(peer.snapshot().unsupported, []);
  peer.close();
});

test("a device without AnywayDevice is not an Anyway device, whatever its model says", () => {
  const saved = FakeEngine.roles;
  FakeEngine.roles = { [STREAMS_ROLE]: STREAMS };
  let made;
  try {
    made = livePeer();
  } finally {
    FakeEngine.roles = saved;
  }
  assert.equal(made.peer.snapshot().isAnyway, false);
  assert.equal(made.fake.raw.length, 0);
  made.peer.close();
});

test("a paged list is read page by page, and again from the start when its generation moves", () => {
  const { peer, fake } = livePeer();
  const seen = (i) => [...str(`S${i}`), ...str(""), ...u64(i), ...str(""), ...str(""), ...u16(2), ...str("L24"), ...u32(48000), ...u32(1000), 0];
  const asks = () => rawOf(fake, M.streamsSeen);
  let [ask] = asks();
  assert.deepEqual(ask.bytes, [...u32(0), ...u16(PAGE_MAX)]);
  assert.equal(ask.count, 2);
  // 70 streams: a first page of 64 asks for the rest.
  const all = Array.from({ length: 70 }, (_, i) => seen(i));
  fake.push({ type: "answer", request: ask.id, ok: true, bytes: page(70, 1, all.slice(0, 64)) });
  peer.drive();
  assert.equal(peer.streamsSeen, null, "not kept until whole");
  ask = asks().at(-1);
  assert.deepEqual(ask.bytes, [...u32(64), ...u16(PAGE_MAX)]);
  // The list changed meanwhile: its second page is of another generation, so it starts again.
  fake.push({ type: "answer", request: ask.id, ok: true, bytes: page(70, 2, all.slice(64)) });
  peer.drive();
  ask = asks().at(-1);
  assert.deepEqual(ask.bytes, [...u32(0), ...u16(PAGE_MAX)]);
  fake.push({ type: "answer", request: ask.id, ok: true, bytes: page(70, 2, all.slice(0, 64)) });
  peer.drive();
  fake.push({ type: "answer", request: asks().at(-1).id, ok: true, bytes: page(70, 2, all.slice(64)) });
  peer.drive();
  assert.equal(peer.streamsSeen.length, 70);
  assert.equal(peer.streamsSeen[69].name, "S69");
  // The property raises the generation: the same one asks nothing; a new one reads it all again.
  const before = asks().length;
  const raised = (g) => ({ type: "notification", ono: ENGINE, event: "1.1", data: [...u16(3), ...u16(1), ...u32(g), 1] });
  fake.push(raised(2));
  peer.drive();
  assert.equal(asks().length, before);
  fake.push(raised(3));
  peer.drive();
  assert.equal(asks().length, before + 1);
  assert.deepEqual(asks().at(-1).bytes, [...u32(0), ...u16(PAGE_MAX)]);
  // The list held stays until the new one is whole.
  assert.equal(peer.streamsSeen.length, 70);
  peer.close();
});

test("events are one page of the newest", () => {
  const { peer, fake } = livePeer();
  const [ask] = rawOf(fake, M.events);
  assert.deepEqual(ask.bytes, [...u32(0), ...u16(10)]);
  const ev = [...u64(3), 0, ...u64(1_700_000_000), ...u32(0), 2, 1, ...u16(1), ...u32(0), 1, ...str(""), ...str(""), 6, ...str(""), ...str("engine started")];
  fake.push({ type: "answer", request: ask.id, ok: true, bytes: page(500, 9, [ev]) });
  peer.drive();
  assert.equal(peer.events.length, 1);
  assert.equal(peer.events[0].time, 1_700_000_000_000);
  assert.equal(rawOf(fake, M.events).length, 1, "the older pages are not read");
  peer.close();
});

// --- the network

function liveNetwork(more = {}) {
  const net = new Network({ homeUrl: "ws://127.0.0.1:1/", glue, WebSocketImpl: class {}, now: () => 0, onChange: () => {}, ...more });
  made.push(net);
  const peer = net.peer("ws://127.0.0.1:1/");
  const fake = FakeEngine.last;
  fake.push({ type: "state", state: "live" });
  peer.drive();
  return { net, peer, fake };
}

/** An engine's patch in memory: endpoints changed by the calls, raised just after each answer. */
/**
 * An engine's patch in memory: endpoints changed by the calls, raised just after each answer,
 * as they were just after that call. With `late`, each answer takes 5 ms (a round trip) and the
 * endpoints come 2 ms after it, so one call's change can arrive while the plan's next call waits.
 */
function servePatch(peer, fake, endpoints, { refuse = "", late = false, early = false, silent = false } = {}) {
  let nextId = 10;
  const later = (ms, fn) =>
    setTimeout(() => {
      fn();
      peer.drive();
    }, ms);
  // `early`: the change comes 2 ms before its answer. `silent`: the change never comes (lost).
  const answer = (change) => (late || early ? later(5, () => fake.push(change)) : fake.push(change));
  const control = { silent };
  const raise = () => {
    if (control.silent) return;
    const now = structuredClone(endpoints);
    later(late ? 7 : early ? 3 : 5, () => fake.push(prop("3.10", now)));
  };
  fake.serve = (id, method, args) => {
    if (method === refuse) {
      answer({ type: "answer", request: id, ok: false, error: "the device answered BufferOverflow" });
      return;
    }
    if (method === "AddEndpoint") {
      const ep = { ...args[0], IDInternal: nextId++ };
      // Mapping outputs in one takes them away from the one that had them.
      for (const e of endpoints) {
        e.ChannelMap = e.ChannelMap.filter(([, p]) => !ep.ChannelMap.some(([, q]) => q.Direction === p.Direction && q.Index === p.Index));
      }
      endpoints.push(ep);
    } else if (method === "DeleteEndpoint") {
      const at = endpoints.findIndex((e) => e.IDInternal === args[0]);
      if (at >= 0) endpoints.splice(at, 1);
    } else if (method === "SetEndpointAdaptationData") {
      endpoints.find((e) => e.IDInternal === args[0]).AdaptationData = args[1];
    } else if (method === "SetEndpointChannelMap") {
      const ep = endpoints.find((e) => e.IDInternal === args[0]);
      ep.ChannelMap = args[1];
      if (ep.Direction === 1) {
        for (const e of endpoints) {
          if (e === ep || e.Direction !== 1) continue;
          e.ChannelMap = e.ChannelMap.filter(([, p]) => !args[1].some(([, q]) => q.Direction === p.Direction && q.Index === p.Index));
        }
      }
    }
    answer({ type: "answer", request: id, ok: true, outputs: [] });
    if (method !== "ApplyEndpointCommand") raise();
  };
  tellStates(fake);
  fake.push(prop("3.1", PORTS), prop("3.10", structuredClone(endpoints)), prop("3.11", []));
  peer.drive();
  return control;
}

const studio = { name: "Studio desk", channel: 1, output: 1 };
const kitchen = { name: "Kitchen line", channel: 1, output: 1 };

test("two quick clicks on one output run one after the other, and leave one subscription", async () => {
  const { net, peer, fake } = liveNetwork();
  const endpoints = [];
  servePatch(peer, fake, endpoints);
  const first = net.route(peer.key, studio, true);
  const second = net.route(peer.key, kitchen, true);
  await Promise.all([first, second]);
  // The second takes the output from the first, which is left on none and removed.
  assert.deepEqual(
    planCalls(fake).map((c) => c.method),
    ["AddEndpoint", "AddEndpoint", "DeleteEndpoint"],
  );
  const inputs = endpoints.filter((e) => e.Direction === 1);
  assert.equal(inputs.length, 1);
  assert.match(new TextDecoder().decode(new Uint8Array(inputs[0].AdaptationData)), /name: Kitchen line/);
  assert.equal(peer.pending, "");
  peer.close();
});

test("the next plan waits for the endpoints raised after the last call, not after the first", async () => {
  // Add, then remove: the add's change arrives while the removal is still waiting.
  const { net, peer, fake } = liveNetwork();
  const sub = (id, name, map) => ({ IDInternal: id, Direction: 1, ChannelMap: map, AdaptationData: adaptation(name), RedundantSetID: 0 });
  const endpoints = [sub(2, "L", [[1, { Direction: 2, Index: 1 }]]), sub(3, "R", [[1, { Direction: 2, Index: 2 }]])];
  servePatch(peer, fake, endpoints, { late: true });
  await Promise.all([net.route(peer.key, studio, true), net.route(peer.key, kitchen, true)]);
  // Planned from what the first did: the second removes Studio desk's subscription, not L again.
  assert.deepEqual(
    planCalls(fake).map((c) => [c.method, c.args[0] && c.args[0].IDInternal === 0 ? "new" : c.args[0]]),
    [
      ["AddEndpoint", "new"],
      ["DeleteEndpoint", 2],
      ["AddEndpoint", "new"],
      ["DeleteEndpoint", 10],
    ],
  );
  const inputs = endpoints.filter((e) => e.Direction === 1);
  assert.deepEqual(
    inputs.map((e) => new TextDecoder().decode(new Uint8Array(e.AdaptationData)).match(/name: (.*)/)[1]),
    ["R", "Kitchen line"],
  );
});

test("a change that comes before its own answer ends the wait at once", async () => {
  const { net, peer, fake } = liveNetwork({ settleMs: 1000 });
  const endpoints = [];
  servePatch(peer, fake, endpoints, { early: true });
  const t0 = Date.now();
  await Promise.all([net.route(peer.key, studio, true), net.route(peer.key, kitchen, true)]);
  assert.ok(Date.now() - t0 < 500, `took ${Date.now() - t0} ms: it waited for the cap`);
  assert.deepEqual(
    planCalls(fake).map((c) => c.method),
    ["AddEndpoint", "AddEndpoint", "DeleteEndpoint"],
  );
  assert.equal(endpoints.filter((e) => e.Direction === 1).length, 1);
});

/** The engine's AnywayRoutes at 4100, on `endpoints`; `first`: what somebody else does just before each change. */
function serveRoutes(peer, fake, endpoints, first = () => {}) {
  peer.routes = 4100;
  const calls = [];
  const raw = fake.callRaw.bind(fake);
  fake.callRaw = (ono, level, index, count, bytes) => {
    const id = raw(ono, level, index, count, bytes);
    if (ono !== 4100) return id;
    assert.deepEqual([level, index, count], [3, 1, 3]);
    const v = new DataView(Uint8Array.from(bytes).buffer);
    let at = 4;
    const entries = () => {
      const n = v.getUint16(at);
      at += 2;
      return Array.from({ length: n }, () => [v.getUint16((at += 5) - 5), { Direction: v.getUint8(at - 3), Index: v.getUint16(at - 2) }]);
    };
    const [sub, set, clear] = [v.getUint32(0), entries(), entries()];
    assert.equal(at, bytes.length);
    calls.push([sub, set.map(([ch, p]) => [ch, p.Index]), clear.map(([ch, p]) => [ch, p.Index])]);
    first(calls.length);
    const i = endpoints.findIndex((e) => e.IDInternal === sub);
    const e = endpoints[i];
    const ok = Boolean(e) || !set.length;
    if (e) {
      const key = ([ch, p]) => `${ch}/${p.Index}`;
      e.ChannelMap = e.ChannelMap.filter((x) => !clear.some((y) => key(x) === key(y)) && !set.some(([, p]) => p.Index === x[1].Index)).concat(set);
      if (!e.ChannelMap.length) endpoints.splice(i, 1);
    }
    fake.push({ type: "answer", request: id, ok, error: ok ? undefined : "the device answered ParameterOutOfRange" });
    const now = structuredClone(endpoints);
    setTimeout(() => (fake.push(prop("3.10", now)), peer.drive()), 5);
    return id;
  };
  return calls;
}
const mapped = (id, name, map) => ({ IDInternal: id, Direction: 1, ChannelMap: map.map(([ch, o]) => [ch, { Direction: 2, Index: o }]), AdaptationData: adaptation(name), RedundantSetID: 0 });
const outs = (e) => e.ChannelMap.map(([ch, p]) => [ch, p.Index]);

test("an engine with AnywayRoutes is told what differs, and what somebody else put there meanwhile stays", async () => {
  const { net, peer, fake } = liveNetwork();
  const endpoints = [mapped(2, "Studio desk", [[2, 2]])];
  servePatch(peer, fake, endpoints);
  // In the same instant another person puts channel 5 on output 9.
  const calls = serveRoutes(peer, fake, endpoints, (n) => n === 1 && endpoints[0].ChannelMap.push([5, { Direction: 2, Index: 9 }]));
  await net.route(peer.key, studio, true);
  assert.deepEqual(calls, [[2, [[1, 1]], []]]);
  assert.deepEqual(outs(endpoints[0]), [[2, 2], [5, 9], [1, 1]]);
  await net.route(peer.key, studio, false);
  assert.deepEqual(calls[1], [2, [], [[1, 1]]]);
  assert.deepEqual(planCalls(fake), []);
  assert.equal(peer.error, "");
});

test("the last route off removes the subscription, but not with what somebody just put there", async () => {
  for (const other of [false, true]) {
    const { net, peer, fake } = liveNetwork();
    const endpoints = [mapped(2, "Studio desk", [[1, 1]])];
    servePatch(peer, fake, endpoints);
    const calls = serveRoutes(peer, fake, endpoints, () => other && endpoints[0].ChannelMap.push([2, { Direction: 2, Index: 2 }]));
    await net.route(peer.key, studio, false);
    assert.deepEqual(calls, [[2, [], [[1, 1]]]]);
    assert.deepEqual(endpoints.map(outs), other ? [[[2, 2]]] : []);
  }
});

test("a route onto a subscription that somebody removed in the same instant is planned again", async () => {
  const { net, peer, fake } = liveNetwork();
  const endpoints = [mapped(2, "Studio desk", [[2, 2]])];
  servePatch(peer, fake, endpoints);
  const calls = serveRoutes(peer, fake, endpoints, () => endpoints.splice(0));
  await net.route(peer.key, studio, true);
  assert.equal(calls.length, 1);
  assert.deepEqual(planCalls(fake).map((c) => c.method), ["AddEndpoint"]);
  assert.deepEqual(endpoints.map(outs), [[[1, 1]]]);
  assert.equal(peer.error, "");
});

test("a change refused for another reason is said, and not made again", async () => {
  const { net, peer, fake } = liveNetwork({ settleMs: 30 });
  const endpoints = [mapped(2, "Studio desk", [[2, 2]])];
  servePatch(peer, fake, endpoints);
  peer.routes = 4100;
  let asked = 0;
  const raw = fake.callRaw.bind(fake);
  fake.callRaw = (ono, ...rest) => {
    const id = raw(ono, ...rest);
    if (ono === 4100) (asked += 1), fake.push({ type: "answer", request: id, ok: false, error: "the device answered Locked" });
    return id;
  };
  await assert.rejects(net.route(peer.key, studio, true), /Locked/);
  assert.equal(asked, 1);
});

test("a route that somebody took back at once is no change still waited for", async () => {
  const { net, peer, fake } = liveNetwork({ settleMs: 60 });
  const endpoints = [mapped(2, "Studio desk", [[2, 2]])];
  servePatch(peer, fake, endpoints);
  serveRoutes(peer, fake, endpoints);
  const raw = fake.callRaw;
  // Made, and undone before the engine raises its endpoints: one list, without it.
  fake.callRaw = (...a) => {
    const id = raw(...a);
    if (a[0] === 4100) setTimeout(() => (fake.queue.length = 0, fake.push(prop("3.10", [mapped(2, "Studio desk", [[2, 2]])])), peer.drive()), 2);
    return id;
  };
  await net.route(peer.key, studio, true);
  assert.equal(peer.error, "");
});

test("a plan joined: what differs of each map, sends and second paths as they were, a set drawn", () => {
  const at = (l) => l.map(([ch, o]) => [ch, { Direction: 2, Index: o }]);
  const one = { ...mapped(2, "A", [[1, 1], [2, 2], [3, 99]]), RedundantSetID: 1 };
  const path = { ...mapped(3, "A", []), RedundantSetID: 1 };
  const send = { IDInternal: 4, Direction: 2, ChannelMap: [], RedundantSetID: 0 };
  const lone = mapped(5, "B", []);
  const all = [one, path, send, lone];
  const set = (map, kept) => ({ method: "SetEndpointChannelMap", args: [2, at(map)], ...(kept ? { kept: at(kept) } : {}) });
  const del = (id) => ({ method: "DeleteEndpoint", args: [id] });
  const said = (op) => joinedOps([op], all)[0];
  const change = (id, on, off) => ({ method: "ChangeEndpointChannelMap", args: [id, at(on), at(off)] });
  // What the engine keeps of outputs the card no longer has is no difference.
  assert.deepEqual(said(set([[1, 1], [4, 2]], [[3, 99]])), change(2, [[4, 2]], [[2, 2]]));
  assert.deepEqual(said(del(2)), change(2, [], [[1, 1], [2, 2], [3, 99]]));
  assert.deepEqual(said(del(3)), del(3));
  assert.deepEqual(said(del(4)), del(4));
  assert.deepEqual(said(del(5)), change(5, [], []));
  // A set that is free is drawn, the same for the two paths of one; one that is there is kept.
  const add = (id) => ({ method: "AddEndpoint", args: [{ RedundantSetID: id }, "Running"] });
  const draws = [0, 0.5];
  // A second path shows the map of its subscription, as the engine says it, or none: removed by its own ID.
  for (const map of [at([[1, 1]]), []]) {
    const legs = [7, 8].map((id) => ({ IDInternal: id, Direction: 1, RedundantSetID: 5, ChannelMap: id === 7 ? at([[1, 1]]) : map }));
    const gone = (id) => joinedOps([{ method: "DeleteEndpoint", args: [id] }], legs)[0];
    assert.deepEqual(gone(8), { method: "DeleteEndpoint", args: [8] });
    assert.equal(gone(7).method, "ChangeEndpointChannelMap");
  }
  const sets = joinedOps([add(2), add(2), add(1), add(0)], all, () => draws.shift()).map((op) => op.args[0].RedundantSetID);
  assert.deepEqual(sets, [32768, 32768, 1, 0]);
});

test("when the engine does not say what it did in time, the next click is not planned, and a later one is", async () => {
  const { net, peer, fake } = liveNetwork({ settleMs: 50 });
  const endpoints = [];
  const control = servePatch(peer, fake, endpoints, { silent: true });
  const first = net.route(peer.key, studio, true);
  const second = net.route(peer.key, kitchen, true);
  await first;
  await assert.rejects(second, /still waiting for the engine/);
  assert.match(peer.error, /still waiting for the engine/);
  assert.deepEqual(
    planCalls(fake).map((c) => c.method),
    ["AddEndpoint"],
  );
  // The engine's change comes at last; the person clicks again: planned from it.
  control.silent = false;
  fake.push(prop("3.10", structuredClone(endpoints)));
  peer.drive();
  await net.route(peer.key, kitchen, true);
  assert.deepEqual(
    planCalls(fake).map((c) => c.method),
    ["AddEndpoint", "AddEndpoint", "DeleteEndpoint"],
  );
  assert.equal(peer.error, "");
});

test("endpoints raised as stale are not planned from", async () => {
  const { net, peer, fake } = liveNetwork();
  servePatch(peer, fake, []);
  fake.push(prop("3.10", [], "stale"));
  peer.drive();
  assert.equal(peer.snapshot().endpointsStale, true);
  await assert.rejects(net.route(peer.key, studio, true), /being read again/);
  assert.equal(planCalls(fake).length, 0);
  fake.push(prop("3.10", []));
  peer.drive();
  assert.equal(peer.snapshot().endpointsStale, false);
});

test("after a reconnect no plan is made until the device says again who it is, and its states", async () => {
  const { net, peer, fake } = liveNetwork();
  servePatch(peer, fake, []);
  assert.equal(peer.snapshot().endpointsStale, false);
  for (const not of ["deviceInfo", "states", "sendStates"]) {
    fake.push({ type: "state", state: "connecting" }, { type: "state", state: "live" }, prop("3.10", []));
    peer.drive();
    assert.equal(peer.snapshot().endpointsStale, true);
    tellStates(fake, "11".repeat(16), not);
    peer.drive();
    await assert.rejects(net.route(peer.key, studio, true), /being read again/, `without ${not}`);
    // Refused for once: asked again with the clock, and read then.
    const asks = rawOf(fake, M[not]);
    fake.push({ type: "answer", request: asks.at(-1).id, ok: false, error: "the device answered DeviceError" });
    peer.drive();
    peer.tick();
    assert.equal(rawOf(fake, M[not]).length, asks.length + 1);
    tellStates(fake, "11".repeat(16));
    peer.drive();
    assert.equal(peer.snapshot().endpointsStale, false);
  }
  // Its ports, still those of the connection before.
  fake.push(prop("3.1", PORTS, "stale"));
  peer.drive();
  assert.equal(peer.snapshot().endpointsStale, true);
  fake.push(prop("3.1", PORTS));
  peer.drive();
  assert.equal(peer.snapshot().endpointsStale, false);
  assert.equal(planCalls(fake).length, 0);
});

test("the subscriptions on no output are removed when the person asks, those only", async () => {
  const { net, peer, fake } = liveNetwork();
  const sub = (id, name, map) => ({ IDInternal: id, Direction: 1, ChannelMap: map, AdaptationData: adaptation(name), RedundantSetID: 0 });
  const endpoints = [sub(2, "Desk", [[1, { Direction: 2, Index: 1 }]]), sub(5, "Stray", []), sub(6, "Stray 2", [])];
  servePatch(peer, fake, endpoints);
  await net.removeOrphans(peer.key, [5, 6]);
  assert.deepEqual(
    endpoints.map((e) => e.IDInternal),
    [2],
  );
});

test("no plan is made while the engine's endpoints are not read yet", async () => {
  const { net, peer, fake } = liveNetwork();
  fake.push(prop("3.1", PORTS));
  peer.drive();
  await assert.rejects(net.route(peer.key, studio, true), /not been read yet/);
  assert.equal(planCalls(fake).length, 0);
  peer.close();
});

test("a route refused leaves the old route as it was, and says why", async () => {
  const { net, peer, fake } = liveNetwork();
  const sub = (id, name, map) => ({ IDInternal: id, Direction: 1, ChannelMap: map, AdaptationData: adaptation(name), RedundantSetID: 0 });
  const endpoints = [sub(2, "L", [[1, { Direction: 2, Index: 1 }]]), sub(3, "R", [[1, { Direction: 2, Index: 2 }]])];
  servePatch(peer, fake, endpoints, { refuse: "AddEndpoint" });
  await assert.rejects(net.route(peer.key, { name: "New", channel: 1, output: 1 }, true));
  assert.match(peer.error, /no room for another subscription/);
  // The new route is asked for first: refused, the old one is never touched.
  assert.deepEqual(
    planCalls(fake).map((c) => c.method),
    ["AddEndpoint"],
  );
  assert.deepEqual(
    endpoints.map((e) => e.IDInternal),
    [2, 3],
  );
  peer.close();
});

test("a send's channel is given another input, and a channel added, with SetEndpointChannelMap", async () => {
  const { net, peer, fake } = liveNetwork();
  const send = { IDInternal: 1, Direction: 2, UserLabel: "Desk", ChannelMap: [[1, { Direction: 1, Index: 1 }], [2, { Direction: 1, Index: 2 }]], AdaptationData: [], RedundantSetID: 0 };
  const endpoints = [send];
  servePatch(peer, fake, endpoints);
  await net.pick(peer.key, 1, 2, 1);
  await net.pick(peer.key, 1, 3, 2);
  assert.deepEqual(
    planCalls(fake).map((c) => c.method),
    ["SetEndpointChannelMap", "SetEndpointChannelMap"],
  );
  assert.deepEqual(send.ChannelMap.map(([k, p]) => [k, p.Index]), [
    [1, 1],
    [2, 1],
    [3, 2],
  ]);
  // The one already there: nothing is called.
  await net.pick(peer.key, 1, 1, 1);
  assert.equal(planCalls(fake).length, 2);
  peer.close();
});
test("engines found are opened and closed as the served engine's list changes, local ones only", () => {
  const { net, peer } = liveNetwork();
  net.follow([
    { name: "B", wsUrl: "ws://127.0.0.2:8080/", address: "" },
    { name: "C", wsUrl: "ws://[::1]:8080/", address: "" },
    { name: "Far", wsUrl: "ws://203.0.113.9:8080/", address: "" },
  ]);
  assert.deepEqual([...net.peers.keys()].sort(), ["ws://127.0.0.1:1/", "ws://127.0.0.2:8080/", "ws://[::1]:8080/"]);
  assert.deepEqual(net.notes().ignored, ["ws://203.0.113.9:8080/"]);
  net.follow([{ name: "C", wsUrl: "ws://[::1]:8080/", address: "" }]);
  assert.deepEqual([...net.peers.keys()].sort(), ["ws://127.0.0.1:1/", "ws://[::1]:8080/"]);
  assert.deepEqual(net.notes().ignored, []);
  for (const p of net.peers.values()) p.close();
  assert.equal(peer.closedForGood, true);
});

test("the served device's devices found are followed, each opened once by its device ID, never itself", () => {
  const { net, peer, fake } = liveNetwork();
  const own = "11".repeat(16);
  const other = "22".repeat(16);
  // Its own ID, from GetDeviceInfo.
  const [info] = rawOf(fake, M.deviceInfo);
  const infoBytes = [...u16(1), ...own.match(/../g).map((h) => parseInt(h, 16)), ...u32(1 << 4), ...u32(0), ...u32(1), ...u32(0), ...u64(5), 0, ...u64(0), ...u32(0), 0, ...u16(4), ...u16(4), ...u16(8), ...u16(32)];
  fake.push({ type: "answer", request: info.id, ok: true, bytes: infoBytes });
  peer.drive();
  const [ask] = rawOf(fake, M.devicesFound);
  fake.push({
    type: "answer",
    request: ask.id,
    ok: true,
    bytes: page(4, 1, [
      found("Me", "ws://127.0.0.1:65001/", own),
      found("B", "ws://127.0.0.2:65001/", other),
      found("B again", "ws://127.0.0.3:65001/", other),
      found("No ID", "ws://127.0.0.4:65001/"),
    ]),
  });
  peer.drive();
  assert.deepEqual([...net.peers.keys()].sort(), ["ws://127.0.0.1:1/", "ws://127.0.0.2:65001/", "ws://127.0.0.4:65001/"]);
  for (const p of net.peers.values()) p.close();
});

test("a device that could not be read whole is read again, and is never called no Anyway device for it", async () => {
  const { net, peer, fake } = liveNetwork();
  assert.equal(peer.isAnyway, true);
  const roles = fake.roles;
  fake.transport = () => 7;
  const socket = () => ({ id: 7, socket: { close() {} } });
  const live = async () => {
    peer.sock = socket();
    fake.push({ type: "state", state: "live" });
    peer.drive();
    await new Promise((r) => setTimeout(r, 5));
  };
  // Back after a loss, its objects not read: still the engine it was, connected to again.
  fake.roles = {};
  fake.truncated = true;
  await live();
  assert.deepEqual([peer.isAnyway, peer.closedForGood, peer.reachable, fake.closedIds], [true, false, false, [7]]);
  // Read whole at the next: as before.
  fake.roles = roles;
  fake.truncated = false;
  await live();
  assert.deepEqual([peer.isAnyway, peer.reachable, peer.halfReads], [true, true, 0]);
  // One that is whole and has no Anyway object now (another device at the address) is judged
  // after the third time, not before.
  fake.roles = {};
  for (let i = 0; i < HALF_READS; i++) {
    await live();
    assert.equal(peer.isAnyway, true);
  }
  await live();
  assert.equal(peer.isAnyway, false);
  // A device never seen before, whole at once, with none: judged at once.
  const other = new Peer({ url: "ws://127.0.0.9:1/", glue, WebSocketImpl: class {}, now: () => 0, onChange: () => {} });
  const f2 = FakeEngine.last;
  f2.roles = {};
  f2.push({ type: "state", state: "live" });
  other.drive();
  assert.equal(other.isAnyway, false);
  other.close();
  for (const p of net.peers.values()) p.close();
});

test("an engine heard again after a silence is drawn at once, though it says nothing new", (tc) => {
  let now = 0;
  let sock = null;
  let draws = 0;
  const attention = new Attention(() => now);
  const p = new Peer({ url: "ws://127.0.0.9:1/", glue, WebSocketImpl: class { constructor() { sock = this; } close() {} send() {} }, now: () => now, onChange: () => (draws += 1), attention });
  tc.after(() => p.close());
  p.engine.receive = () => {};
  p.drive = () => {}; // what it says is nothing new
  p.openSocket(1);
  const run = (ms) => { for (const end = now + ms; now < end; ) { now += BEAT_MS; attention.beat(); } };
  const word = () => { draws = 0; sock.onmessage({ data: new ArrayBuffer(0) }); return draws; };
  word();
  run(2000);
  assert.equal(word(), 0, "its clock's answer as every 2 s: nothing to draw");
  run(22_000);
  assert.equal(word(), 1, "heard again");
  assert.equal(word(), 0);
});

test("after a stop the sign is held until each link that was live is heard again or has failed anew, 5 s at least and 20 s at most", () => {
  let now = 0;
  const { net, peer } = liveNetwork({ now: () => now });
  net.follow([1, 2].map((n) => ({ name: `E${n}`, wsUrl: `ws://127.0.4.${n}:8080/`, address: "" })));
  const [a, b] = [1, 2].map((n) => net.peer(`ws://127.0.4.${n}:8080/`));
  const set = (p, reachable, failed = 0) => { p.reachable = reachable; p.failedAttempts = () => failed; };
  const hear = (...ps) => { for (const p of ps) { p.heardAt = net.attention.ms; p.lastWord = now; } };
  const run = (ms) => { for (const end = now + ms; now < end; ) { now += BEAT_MS; net.beat(); } };
  const stop = (ms) => { for (const p of [peer, a, b]) set(p, true); hear(peer, a, b); now += ms; };
  run(1000);
  assert.equal(net.checking, false);
  // Its connections time out after the wake: held while they are made again, past the 5 s.
  // What was sent before the stop is read just after it, and is no sign of life.
  stop(50_000);
  assert.equal(net.checking, true, "before the first beat");
  net.beat();
  hear(peer, a, b);
  run(1500);
  set(a, false);
  set(b, false);
  run(5000);
  hear(peer);
  assert.equal(net.checking, true);
  set(a, true);
  hear(a);
  run(500);
  assert.equal(net.checking, true, "one is not back yet");
  set(b, true);
  run(500);
  assert.equal(net.checking, true, "connected is not heard");
  hear(b);
  run(BEAT_MS);
  assert.equal(net.checking, false);
  // Still "live" from before the stop, and nothing heard (no network yet): not judged by it.
  stop(50_000);
  net.beat();
  run(8000);
  assert.equal(net.checking, true);
  hear(peer, a, b);
  run(BEAT_MS);
  assert.equal(net.checking, false);
  // One that is gone: told once a new attempt has failed, from 10 s on. Those that failed before
  // say nothing: the computer's own network was away.
  stop(50_000);
  net.beat();
  set(b, false, 1);
  run(3000);
  hear(peer, a);
  run(5000);
  set(b, false, 3);
  run(4000);
  assert.equal(net.checking, true, "12 s after the wake, and none has failed since the 10th");
  set(b, false, 4);
  run(BEAT_MS);
  assert.equal(net.checking, false);
  // Asleep, awake for 3 s, asleep again, and the network back only 8 s after that: the second
  // sleep is no time in which anything was tried.
  stop(50_000);
  net.beat();
  run(3000);
  set(a, false);
  now += 50_000;
  net.beat();
  assert.equal(net.checking, true, "checked anew after the second stop");
  run(8000);
  assert.equal(net.checking, true);
  set(a, true);
  hear(peer, a, b);
  run(BEAT_MS);
  assert.equal(net.checking, false);
  // One that neither comes back nor fails: 20 s.
  stop(50_000);
  net.beat();
  set(b, false);
  run(3000);
  hear(peer, a);
  run(17_000 - BEAT_MS);
  assert.equal(net.checking, true);
  run(BEAT_MS);
  assert.equal(net.checking, false);
  // The page stopped again and again: 20 s of its running in all, then it says what it knows.
  stop(50_000);
  set(b, false);
  net.beat();
  let ran = 0;
  for (; net.checking && ran < 60_000; ran += 6000) {
    run(6000);
    if (!net.checking) break;
    now += 50_000;
    net.beat();
    hear(peer, a);
  }
  assert.ok(ran >= 12_000 && ran <= 18_000, `${ran} ms`);
  for (const p of net.peers.values()) p.close();
});

test("an engine that goes with no goodbye is kept until it is back, by its ID, or taken away; one that says goodbye is not", () => {
  let now = 1_000_000;
  let draws = 0;
  const { net } = liveNetwork({ now: () => now, onChange: () => (draws += 1) });
  const id = (n) => String(n).padStart(32, "0");
  const at = (n, host = n) => ({ name: `Pi ${n}`, wsUrl: `ws://127.0.5.${host}:8080/`, address: "", aid: id(n) });
  const live = (n, host = n) => Object.assign(net.peer(`ws://127.0.5.${host}:8080/`), { isAnyway: true, reachable: true, identity: { name: `Pi ${n}` }, deviceInfo: { aid: id(n) }, lastWord: now });
  const gone = () => net.goneDevices().map((g) => [g.name, g.state, g.gone]);
  net.follow([at(1), at(2), at(3), at(4)]);
  for (const n of [1, 2, 3]) live(n);
  // 2 was stopped as it should be: heard a moment before it left. 4 was never live.
  now += 1500;
  net.follow([at(1), at(3)]);
  assert.deepEqual(gone(), []);
  // 1 and 3 died: silent for a minute, then their entries ran out.
  now += 60_000;
  for (const n of [1, 3]) net.peer(`ws://127.0.5.${n}:8080/`).reachable = false;
  net.follow([at(3)]);
  assert.deepEqual(gone(), [["Pi 1", "lost", id(1)]]);
  assert.ok(Math.abs(Date.now() - 61_500 - net.goneDevices()[0].since_ms) < 1000, "since its last word");
  net.follow([]);
  assert.deepEqual(gone().map((g) => g[0]), ["Pi 1", "Pi 3"]);
  // 1 is back under another name and address: found is not enough, live is.
  net.follow([at(1, 9)]);
  assert.equal(gone().length, 2);
  Object.assign(live(1, 9), { identity: { name: "Stage" } });
  assert.deepEqual(gone().map((g) => g[0]), ["Pi 3"]);
  // Taken away by a person.
  draws = 0;
  net.forget(id(3));
  assert.deepEqual([gone(), draws], [[], 1]);
  // Found at another address: kept until it is live there, since it may have died on the way.
  now += 60_000;
  net.peer("ws://127.0.5.9:8080/").reachable = false;
  net.follow([at(1, 10)]);
  assert.deepEqual(gone().map((g) => g[2]), [id(1)]);
  live(1, 10);
  assert.deepEqual(gone(), []);
  // An entry runs out piece by piece: its address goes first, its name and ID a moment later.
  now += 60_000;
  net.peer("ws://127.0.5.10:8080/").reachable = false;
  net.follow([{ ...at(1, 10), wsUrl: "" }]);
  assert.deepEqual(gone().map((g) => g[0]), ["Pi 1"]);
  net.follow([]);
  assert.deepEqual(gone().map((g) => g[0]), ["Pi 1"]);
  net.follow([at(1, 10)]);
  live(1, 10);
  assert.deepEqual(gone(), []);
  // The page slept 50 s: 2 died meanwhile, its last words are read after the wake, then it leaves.
  net.follow([at(1, 10), at(2)]);
  live(2);
  net.beat();
  now += 50_000;
  net.beat();
  live(2);
  now += 6000;
  net.follow([at(1, 10)]);
  assert.deepEqual(gone().map((g) => g[0]), ["Pi 2"]);
  net.forget();
  // Bounded, the newest kept; all at once by one press.
  for (let i = 0; i < GONE_KEPT + 5; i++) net.leave({ key: `k${i}`, isAnyway: true, lastWord: 0, identity: { name: `Old ${i}` }, deviceInfo: { aid: id(1000 + i) } });
  assert.equal(gone().length, GONE_KEPT);
  assert.equal(gone().at(-1)[0], `Old ${GONE_KEPT + 4}`);
  net.forget();
  assert.deepEqual(gone(), []);
  for (const p of net.peers.values()) p.close();
});

test("past the limit, devices are counted as not opened; closed devices that are not engines do not count", () => {
  const { net } = liveNetwork();
  const found = Array.from({ length: 70 }, (_, i) => ({ name: `E${i}`, wsUrl: `ws://127.0.1.${i + 1}:8080/`, address: "" }));
  net.follow(found);
  assert.equal(net.peers.size, MAX_PEERS);
  assert.equal(net.notes().notOpened, 70 + 1 - MAX_PEERS);
  // Ten turn out not to be engines: they are closed, and make room.
  let n = 0;
  for (const p of net.peers.values()) {
    if (p.served || n >= 10) continue;
    p.isAnyway = false;
    p.close();
    n += 1;
  }
  net.follow(found);
  assert.equal(net.notes().notOpened, 0);
  assert.equal(net.peers.size, 71);
  for (const p of net.peers.values()) p.close();
});

test("an address that names an engine off the local network is not opened", () => {
  const net = new Network({
    homeUrl: "ws://127.0.0.1:1/",
    extraUrls: ["ws://127.0.0.2:1/"],
    ignoredUrls: ["ws://203.0.113.9:1/"],
    glue,
    WebSocketImpl: class {},
    now: () => 0,
    onChange: () => {},
  });
  assert.deepEqual([...net.peers.keys()].sort(), ["ws://127.0.0.1:1/", "ws://127.0.0.2:1/"]);
  assert.deepEqual(net.notes().ignored, ["ws://203.0.113.9:1/"]);
  for (const p of net.peers.values()) p.close();
});

test("a page opened as anyway.local talks to the engine that answers to that name, and opens the rest", () => {
  const net = new Network({ homeUrl: "ws://anyway.local:8080/", glue, WebSocketImpl: class {}, now: () => 0, onChange: () => {} });
  made.push(net);
  const home = net.peer("ws://anyway.local:8080/");
  assert.ok(home, "the engine that served it, under the name");
  assert.equal(home.served, true);
  // That engine lists the others by address (never itself): each opened once.
  net.follow([
    { name: "B", wsUrl: "ws://127.0.0.2:8080/", address: "" },
    { name: "C", wsUrl: "ws://127.0.0.3:8080/", address: "" },
  ]);
  assert.deepEqual([...net.peers.keys()].sort(), ["ws://127.0.0.2:8080/", "ws://127.0.0.3:8080/", "ws://anyway.local:8080/"]);
  assert.equal([...net.peers.values()].filter((p) => p.served).length, 1);
  for (const p of net.peers.values()) p.close();
});

test("a member the device answers it does not have is not asked again until it reconnects", () => {
  const { peer, fake } = livePeer();
  for (const m of [M.alerts, M.health, M.events]) {
    const [ask] = rawOf(fake, m);
    assert.ok(ask, `method ${m} asked at start`);
    fake.push({ type: "answer", request: ask.id, ok: false, error: "the device answered BadMethod" });
  }
  peer.drive();
  assert.deepEqual(peer.snapshot().unsupported.sort(), ["alerts", "events", "health"]);
  const before = fake.raw.length;
  peer.tick();
  peer.readMember("alerts");
  assert.ok(
    fake.raw.slice(before).every((r) => r.ono !== ENGINE || ![4, 5, 7].includes(r.index)),
    "not asked again",
  );
  // NotImplemented says the same, of a device member too.
  const [clock] = rawOf(fake, M.clock).slice(-1);
  fake.push({ type: "answer", request: clock.id, ok: false, error: "the device answered NotImplemented" });
  peer.drive();
  assert.ok(peer.snapshot().unsupported.includes("clock"));
  // Another refusal is not taken for a missing member.
  const [states] = rawOf(fake, M.states).slice(-1);
  fake.push({ type: "answer", request: states.id, ok: false, error: "the device answered DeviceError" });
  peer.drive();
  assert.ok(!peer.snapshot().unsupported.includes("states"));
  // A new connection asks again.
  fake.push({ type: "state", state: "connecting" }, { type: "state", state: "live" });
  peer.drive();
  assert.deepEqual(peer.snapshot().unsupported, []);
  assert.ok(rawOf(fake, M.alerts).length > 1);
  peer.close();
});

test("a clock role is set with SetClockSettings, then the engine that held it is set to automatic", async () => {
  const { net, peer, fake } = liveNetwork();
  const clock = (priority1, domain = 0) => ({ domain, settings: { priority1, priority2: 128, neverLead: false } });
  peer.clock = clock(250);
  const { peer: other, fake: otherFake } = livePeer();
  other.clock = clock(1);
  net.peers.set("ws://other/", other);
  // A primary in another domain is not this domain's: left alone.
  const { peer: far, fake: farFake } = livePeer();
  far.clock = clock(1, 110);
  net.peers.set("ws://far/", far);
  const setOn = (f) => f.raw.filter((r) => r.ono === DEVICE && r.level === 3 && r.index === 7);
  const done = net.setClockRole(peer.key, "primary");
  await flush();
  // The new primary first, so a failure never leaves none.
  const first = setOn(fake);
  assert.deepEqual(first.map((r) => [r.count, r.bytes]), [[4, [0, 1, 128, 0]]]);
  assert.equal(setOn(otherFake).length, 0);
  const before = rawOf(fake, M.clock).length;
  fake.push({ type: "answer", request: first[0].id, ok: true, bytes: [] });
  peer.drive();
  await flush();
  // Kept at once, and the clock read again.
  assert.equal(peer.clock.settings.priority1, 1);
  assert.equal(rawOf(fake, M.clock).length, before + 1);
  const second = setOn(otherFake);
  assert.deepEqual(second.map((r) => r.bytes), [[0, 250, 128, 0]]);
  otherFake.push({ type: "answer", request: second[0].id, ok: true, bytes: [] });
  other.drive();
  await done;
  assert.equal(other.clock.settings.priority1, 250);
  assert.equal(setOn(farFake).length, 0);

  // Refused: the old holder is not touched, and the refusal is said.
  peer.clock = clock(250);
  other.clock = clock(2);
  const refused = net.setClockRole(peer.key, "backup");
  await flush();
  const third = setOn(fake).at(-1);
  assert.deepEqual(third.bytes, [0, 2, 128, 0]);
  fake.push({ type: "answer", request: third.id, ok: false, error: "ParameterOutOfRange" });
  peer.drive();
  await assert.rejects(refused, /ParameterOutOfRange/);
  assert.equal(setOn(otherFake).length, 1, "the backup that held it was left as it was");
  assert.equal(other.clock.settings.priority1, 2);
  assert.equal(peer.clock.settings.priority1, 250);
  await assert.rejects(net.setClockRole(peer.key, "leader"), /no clock role/);
});

// --- a device view's reads and edits

test("a history line added makes the page read the newest lines again", () => {
  const { peer, fake } = livePeer();
  const before = rawOf(fake, [DEVICE, 8]).length;
  assert.ok(before >= 1, "GetHistory asked at the connection");
  assert.deepEqual(rawOf(fake, [DEVICE, 8])[0].bytes, [0, 20], "the newest 20 lines");
  fake.push({ type: "notification", ono: DEVICE, event: "3.1", data: [1, 2, 3] });
  peer.drive();
  assert.equal(rawOf(fake, [DEVICE, 8]).length, before + 1);
  peer.close();
});

test("the engine's name, changed by any controller, is taken from the device manager", () => {
  const { peer, fake } = livePeer();
  fake.push({ type: "notification", ono: 1, event: "1.1", id: "3.4", property: "DeviceName", value: "Renamed" });
  peer.drive();
  assert.equal(peer.snapshot().identity.name, "Renamed");
  peer.close();
});

test("a rename between a connection's first read and its subscription is not lost", () => {
  const { peer, fake } = livePeer();
  const name = () => peer.snapshot().identity.name;
  const asks = () => fake.calls.filter((c) => c.method === "GetDeviceName");
  assert.equal(asks().length, 1, "asked once it is subscribed");
  fake.push({ type: "answer", request: asks()[0].id, ok: true, outputs: ["Renamed"] });
  peer.drive();
  assert.equal(name(), "Renamed");
  // On each connection; a change raised after the answer, in one batch with it, is the newer.
  fake.push({ type: "state", state: "connecting" }, { type: "state", state: "live" });
  peer.drive();
  assert.equal(name(), "Engine");
  fake.push(
    { type: "answer", request: asks()[1].id, ok: true, outputs: ["Older"] },
    { type: "notification", ono: 1, event: "1.1", id: "3.4", property: "DeviceName", value: "Newer" },
  );
  peer.drive();
  assert.equal(name(), "Newer");
  peer.close();
});

test("a new address for a send is asked of AnywayDevice and answered", async () => {
  const { peer, fake } = livePeer();
  const p = peer.repickSend(258);
  const [r] = rawOf(fake, [DEVICE, 5]);
  assert.deepEqual(r.bytes, [0, 0, 1, 2]);
  assert.equal(r.count, 1);
  fake.push({ type: "answer", request: r.id, ok: true, bytes: [0, 15, ...new TextEncoder().encode("239.69.1.2:5004")] });
  peer.drive();
  assert.equal(await p, "239.69.1.2:5004");
  peer.close();
});

test("a delay, a send's address and Identify are asked of the engine as docs/aes70.md says", async () => {
  const { peer, fake } = livePeer();
  const last = () => fake.raw.at(-1);
  const done = (bytes = []) => {
    fake.push({ type: "answer", request: last().id, ok: true, bytes });
    peer.drive();
  };
  const delay = peer.setDelay(258, 70000);
  assert.deepEqual([last().ono, last().level, last().index, last().count, last().bytes], [DEVICE, 3, 11, 2, [0, 0, 1, 2, 0, 1, 0x11, 0x70]]);
  done();
  await delay;
  // An engine with no such object: refused here, and nothing is sent.
  const sent = fake.raw.length;
  await assert.rejects(peer.identifyNow());
  assert.equal(fake.raw.length, sent);
  peer.identify = 64002;
  const by = peer.identifyBy();
  assert.deepEqual([last().ono, last().level, last().index, last().bytes], [64002, 2, 8, []]);
  done([0, 4, ...new TextEncoder().encode("Tone")]);
  assert.equal(await by, "Tone");
  const now = peer.identifyNow();
  assert.deepEqual([last().ono, last().level, last().index, last().count, last().bytes], [64002, 4, 2, 1, [1]]);
  done();
  await now;
  // Its Active, as it is raised: shown while it is on.
  const active = (v) => {
    fake.push({ type: "notification", ono: 64002, event: "1.1", name: "PropertyChanged", property: "Active", id: "4.1", value: v });
    peer.drive();
    return peer.identifying;
  };
  assert.deepEqual([active(true), active(false)], [true, false]);
  peer.close();
});

test("the clock's last points and the operational state are read only while a view shows the engine", () => {
  const { peer, fake } = livePeer();
  assert.equal(rawOf(fake, [ENGINE, 6]).length, 0);
  assert.ok(!fake.calls.some((c) => c.method === "GetOperationalState"));
  peer.showDetail(true);
  assert.deepEqual(rawOf(fake, [ENGINE, 6])[0].bytes, [1, 44], "300 points");
  assert.ok(fake.calls.some((c) => c.method === "GetOperationalState"));
  peer.close();
});

test("AnywayEngine version 2: its acknowledgements, cutoff and metrics address are read, and asked of it", async () => {
  const { peer, fake } = livePeer();
  const [acks] = rawOf(fake, [ENGINE, 9]);
  const [cut] = rawOf(fake, [ENGINE, 11]);
  const [url] = rawOf(fake, [ENGINE, 12]);
  assert.ok(acks && cut && url, "read at start");
  const time = [0, ...u64(1000), ...u32(0), 2];
  fake.push(
    { type: "answer", request: acks.id, ok: true, bytes: [...u16(1), ...u64(4), ...str("silence")] },
    { type: "answer", request: cut.id, ok: true, bytes: [...u64(7), ...time] },
    { type: "answer", request: url.id, ok: true, bytes: str("http://192.0.2.10:9100/metrics") },
  );
  peer.drive();
  const s = peer.snapshot();
  assert.deepEqual(s.acknowledgedAlerts, [{ seq: 4, text: "silence" }]);
  assert.equal(s.eventsCleared.seq, 7);
  assert.equal(s.metricsUrl, "http://192.0.2.10:9100/metrics");
  // AcknowledgeAlert: method 3.8, (seq, text); then the list is read again.
  const done = peer.acknowledgeAlert(5, "clock");
  const [ack] = rawOf(fake, [ENGINE, 8]);
  assert.deepEqual(ack.bytes, [...u64(5), ...str("clock")]);
  assert.equal(ack.count, 2);
  fake.push({ type: "answer", request: ack.id, ok: true, bytes: [] });
  peer.drive();
  await done;
  assert.equal(rawOf(fake, [ENGINE, 9]).length, 2, "read again");
  // ClearEvents answered BadMethod (an engine that reads the cutoff but has no call): the
  // browser keeps it from now on.
  const cleared = peer.clearEvents();
  const [clear] = rawOf(fake, [ENGINE, 10]);
  assert.equal(clear.count, 0);
  fake.push({ type: "answer", request: clear.id, ok: false, error: "the device answered BadMethod" });
  peer.drive();
  await assert.rejects(cleared);
  assert.ok(peer.snapshot().unsupported.includes("eventsCleared"));
  assert.equal(peer.snapshot().eventsCleared, null);
  peer.close();
});

test("a channel is named with the transport object's SetPortName", async () => {
  const { peer, fake } = livePeer();
  const p = peer.setPortName(true, 2, "Speakers R");
  const call = fake.calls.find((c) => c.method === "SetPortName");
  assert.deepEqual(call.args, [{ Direction: 2, Index: 2 }, "Speakers R"]);
  fake.push({ type: "answer", request: call.id, ok: true });
  peer.drive();
  await p;
  peer.close();
});

test("a device's role is read from its device manager, and a device without one has none", async () => {
  const one = livePeer();
  const two = livePeer();
  const ask = (fake) => fake.calls.find((c) => c.method === "GetDeviceRole");
  assert.ok(ask(one.fake), "asked of the device manager");
  assert.equal(one.peer.role, null, "null until read");
  one.fake.push({ type: "answer", request: ask(one.fake).id, ok: true, outputs: ["FOH Booth"] });
  two.fake.push({ type: "answer", request: ask(two.fake).id, ok: false, error: "the device answered NotImplemented" });
  one.peer.drive();
  two.peer.drive();
  await new Promise((r) => setTimeout(r, 0));
  const withRole = one.peer;
  const without = two.peer;
  assert.equal(withRole.role, "FOH Booth");
  assert.equal(without.role, null);
  assert.ok(without.unsupported.has("role"));
  // A change of it (the device manager's property 3.6) is taken as it comes.
  assert.equal(withRole.managerChanged({ id: "3.6", value: "Stage" }), true);
  assert.equal(withRole.role, "Stage");
  assert.equal(peerSnapshot(withRole.snapshot()).role, "Stage");
});

test("a device that is no Anyway device is placed by the role it reports, then closed; one without a role has no location", async () => {
  const saved = FakeEngine.roles;
  FakeEngine.roles = { [STREAMS_ROLE]: STREAMS };
  let net, other, fake;
  try {
    ({ net } = liveNetwork());
    net.add("ws://127.0.0.9:65001/", false, "");
    other = net.peer("ws://127.0.0.9:65001/");
    fake = FakeEngine.last;
    fake.push({ type: "state", state: "live" });
    other.drive();
  } finally {
    FakeEngine.roles = saved;
  }
  assert.equal(other.isAnyway, false);
  const ask = fake.calls.find((c) => c.method === "GetDeviceRole");
  assert.ok(ask, "its role is asked of it too");
  assert.equal(other.closedForGood, false, "kept open until it answers");
  fake.push({ type: "answer", request: ask.id, ok: true, outputs: ["Stage/Rack A"] });
  other.drive();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(other.role, "Stage/Rack A");
  assert.equal(other.closedForGood, true, "closed once it has answered");
  assert.equal(peerSnapshot(other.snapshot()).role, "Stage/Rack A");

  // A device that refuses it: no location, and closed all the same.
  FakeEngine.roles = { [STREAMS_ROLE]: STREAMS };
  try {
    net.add("ws://127.0.0.10:65001/", false, "");
  } finally {
    FakeEngine.roles = saved;
  }
  const refusing = net.peer("ws://127.0.0.10:65001/");
  const f2 = FakeEngine.last;
  f2.push({ type: "state", state: "live" });
  refusing.drive();
  const ask2 = f2.calls.find((c) => c.method === "GetDeviceRole");
  f2.push({ type: "answer", request: ask2.id, ok: false, error: "the device answered BadMethod" });
  refusing.drive();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(refusing.role, null);
  assert.equal(refusing.closedForGood, true);
  for (const p of net.peers.values()) p.close();
});

test("a device that is no Anyway device and never says its role is closed after the role's deadline, with no location", async () => {
  const saved = FakeEngine.roles;
  FakeEngine.roles = { [STREAMS_ROLE]: STREAMS };
  let net, other, fake;
  try {
    ({ net } = liveNetwork({ roleMs: 20 }));
    net.add("ws://127.0.0.11:65001/", false, "");
    other = net.peer("ws://127.0.0.11:65001/");
    fake = FakeEngine.last;
    fake.push({ type: "state", state: "live" });
    other.drive();
  } finally {
    FakeEngine.roles = saved;
  }
  assert.ok(fake.calls.find((c) => c.method === "GetDeviceRole"));
  assert.equal(other.closedForGood, false);
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(other.roleRead, true);
  assert.equal(other.role, null);
  assert.equal(other.closedForGood, true, "closed at the deadline");
  for (const p of net.peers.values()) p.close();
});

test("a reconnect asks for the role again: it is not read until the new answer", () => {
  const { peer, fake } = livePeer();
  const ask = fake.calls.filter((c) => c.method === "GetDeviceRole").at(-1);
  fake.push({ type: "answer", request: ask.id, ok: true, outputs: ["Stage"] });
  peer.drive();
  return new Promise((r) => setTimeout(r, 0)).then(() => {
    assert.equal(peer.roleRead, true);
    fake.push({ type: "state", state: "connecting" }, { type: "state", state: "live" });
    peer.drive();
    assert.equal(peer.roleRead, false);
    peer.close();
  });
});

test("a location is set with SetDeviceRole and read back", async () => {
  const { net, peer, fake } = liveNetwork();
  const p = net.setLocation(peer.key, "FOH Booth / Rack B");
  const call = fake.calls.at(-1);
  assert.deepEqual({ ono: call.ono, method: call.method, args: call.args }, { ono: 1, method: "SetDeviceRole", args: ["FOH Booth / Rack B"] });
  fake.push({ type: "answer", request: call.id, ok: true });
  peer.drive();
  await p;
  assert.equal(peer.role, "FOH Booth / Rack B");
  assert.equal(peerSnapshot(peer.snapshot()).role, "FOH Booth / Rack B");
  // A blank text clears it.
  const q = net.setLocation(peer.key, "");
  const clear = fake.calls.at(-1);
  assert.deepEqual(clear.args, [""]);
  fake.push({ type: "answer", request: clear.id, ok: true });
  peer.drive();
  await q;
  assert.equal(peer.role, "");
});

test("a location over 255 bytes is refused before the engine is asked", async () => {
  const { net, peer, fake } = liveNetwork();
  const before = fake.calls.length;
  await assert.rejects(net.setLocation(peer.key, "é".repeat(128)), /255/);
  assert.equal(fake.calls.length, before, "nothing is asked of the engine");
});

test("an engine from before the one call for a take gets its plan's calls, and is not asked for it again", async () => {
  const { net, peer, fake } = liveNetwork();
  const endpoints = [mapped(2, "Studio desk", [[2, 2]])];
  servePatch(peer, fake, endpoints);
  peer.routes = 4100;
  const raw = fake.callRaw.bind(fake);
  const asked = [];
  fake.callRaw = (ono, level, index, count, bytes) => {
    const id = raw(ono, level, index, count, bytes);
    if (ono === 4100) {
      asked.push([level, index, count]);
      fake.push({ type: "answer", request: id, ok: false, error: "the device answered BadMethod" });
    }
    return id;
  };
  const plan = () => (peer.unsupported.has("take") ? { ops: [{ method: "StartEndpoint", args: [2] }] } : { ops: [{ method: "Take", args: [Uint8Array.of(1)] }] });
  await net.edit(peer.key, plan, "take");
  assert.deepEqual(asked, [[3, 2, 1]]);
  assert.deepEqual(planCalls(fake).map((c) => c.method), ["StartEndpoint"]);
  // An Undo has no other calls: it is refused.
  await assert.rejects(net.edit(peer.key, () => ({ ops: [{ method: "Take", args: [Uint8Array.of(1)] }] }), "undo"), /BadMethod/);
});

test("a take refused for a stream not heard yet goes by the plan's own calls", async () => {
  const answer = (...results) => Uint8Array.from([1, 0, ...Array(16).fill(0), 0, results.length, ...results.flatMap((r) => [0, 1, r, 0])]);
  assert.deepEqual([takeUnheard(answer(4, 0)), takeUnheard(answer(4, 2)), takeUnheard(answer(2, 0))], [true, false, false]);
  const { net, peer, fake } = liveNetwork();
  servePatch(peer, fake, [mapped(2, "Studio desk", [[2, 2]])]);
  peer.routes = 4100;
  const raw = fake.callRaw.bind(fake);
  fake.callRaw = (ono, ...rest) => {
    const id = raw(ono, ...rest);
    if (ono === 4100) fake.push({ type: "answer", request: id, ok: true, bytes: [...answer(4)] });
    return id;
  };
  let apart = false;
  const take = { method: "Take", args: [Uint8Array.of(1)], got: () => ((apart = true), "apart") };
  await net.edit(peer.key, () => ({ ops: [apart ? { method: "StartEndpoint", args: [2] } : take] }), "take");
  assert.deepEqual(planCalls(fake).map((c) => c.method), ["StartEndpoint"]);
});

test("a take's answer is read, and an Undo's call is made", () => {
  const answer = Uint8Array.from([1, 1, ...Array(16).fill(7), 0, 3, 0, 1, 1, 1, 0, 2, 2, 0, 0, 3, 4, 0]);
  assert.deepEqual(takeAnswer(answer), { applied: true, since: 1, not: 1 });
  const id = "000102030405060708090a0b0c0d0e0f";
  assert.deepEqual([...takeOfSet(Uint8Array.of(1, 2, 3, 4, 5, 6, 7, 8), id)], [1, 1, 2, 3, 4, 5, 6, 7, 8, ...Array.from({ length: 16 }, (_, i) => i), 0, 0, 0, 0]);
});
