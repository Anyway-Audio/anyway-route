// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The levels an engine tells, and what the page's meters show of them: node --test page/tests/
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import "./core.mjs";
import {
  CLIP_HOLD_MS,
  DEVICE_ROLE,
  LEVEL_LISTS,
  LEVELS_STALE_MS,
  MATRIX_LEVELS,
  MAX_LEVEL_ENGINES,
  Network,
  TRACE_LEVELS,
  LevelBook,
  levelKeys,
  outputColKey,
  Peer,
  readLevels,
  ROUTE_MODEL,
  STREAMS_ROLE,
  streamRowKey,
} from "../page.mjs";

const NONE = 0;
const SILENT = 1;
const CLIP = 255;
const f = (...v) => Float64Array.from(v);

test("a list is read with its unknown values unknown", () => {
  // As anyway-control-web writes a float with no JSON number of its own.
  const got = readLevels({ Reading: [-6, "NaN", "-Infinity"] });
  assert.equal(got[0], -6);
  assert.ok(Number.isNaN(got[1]));
  assert.equal(got[2], -Infinity);
  assert.equal(readLevels(null).length, 0);
});

test("a channel shows not measured until it is, then silent, signal, clip", () => {
  const book = new LevelBook();
  assert.equal(book.code("a"), NONE);
  assert.equal(book.words("a"), "not measured");
  assert.deepEqual(book.take("e", "sends", ["a", "b", "c", "d"], f(-144, -144, -20, -23, 0, -3, NaN, NaN), 0), ["a", "b", "c"]);
  assert.equal(book.code("a"), SILENT);
  assert.equal(book.words("a"), "silent");
  assert.equal(book.words("b"), "-20 dBFS peak, -23 RMS");
  assert.ok(book.code("b") > SILENT && book.code("b") < CLIP);
  assert.equal(book.code("c"), CLIP);
  assert.equal(book.code("d"), NONE);
  // The same again changes no mark.
  assert.deepEqual(book.take("e", "sends", ["a", "b", "c", "d"], f(-144, -144, -20, -23, 0, -3, NaN, NaN), 100), []);
});

test("a clip is shown for a while, and never over a channel no longer measured", () => {
  const book = new LevelBook();
  book.take("e", "sends", ["a"], f(0, -3), 0);
  book.take("e", "sends", ["a"], f(-20, -23), 100);
  assert.equal(book.code("a"), CLIP, "held");
  assert.equal(book.words("a"), "-20 dBFS peak, -23 RMS", "the words are the level now");
  book.take("e", "sends", ["a"], f(NaN, NaN), 200);
  assert.equal(book.code("a"), NONE);
  book.take("e", "sends", ["a"], f(-20, -23), CLIP_HOLD_MS);
  assert.ok(book.code("a") < CLIP);
});

test("levels that stop coming are not measured, not the last heard", () => {
  const book = new LevelBook();
  book.take("e", "sends", ["a"], f(-20, -23), 0);
  assert.deepEqual(book.expire(LEVELS_STALE_MS), []);
  assert.deepEqual(book.expire(LEVELS_STALE_MS + 1), ["a"]);
  assert.equal(book.words("a"), "not measured");
});

test("a list that does not fit the channels the page knows says nothing of any of them", () => {
  const book = new LevelBook();
  book.take("e", "sends", ["a", "b"], f(-20, -23, -30, -33), 0);
  book.take("other", "sends", ["z"], f(-20, -23), 0);
  assert.deepEqual(book.take("e", "sends", ["a", "b"], f(-20, -23), 100), ["a", "b"]);
  assert.equal(book.code("a"), NONE);
  assert.notEqual(book.code("z"), NONE, "another engine's stand");
  // A channel gone from the list is let go.
  book.take("e", "sends", ["a", "b"], f(-20, -23, -30, -33), 200);
  assert.deepEqual(book.take("e", "sends", ["b"], f(-30, -33), 300), ["a"]);
});

test("the lists are found by the roles of the device core's register", async () => {
  const { roles } = JSON.parse(await readFile(new URL("../numbers.json", import.meta.url), "utf8"));
  assert.deepEqual({ ...LEVEL_LISTS }, {
    sends: `${roles.meters}/${roles.send_levels}`,
    receives: `${roles.meters}/${roles.receive_levels}`,
    inputs: `${roles.meters}/${roles.input_levels}`,
    outputs: `${roles.meters}/${roles.output_levels}`,
  });
});

const port = (dir, i) => ({ Owner: 1, ID: { Direction: dir, Index: i }, Role: "" });
const endpoint = (id, direction, map) => ({ IDInternal: id, Direction: direction, UserLabel: `Send ${id}`, ChannelMap: map, AdaptationData: [] });
const input = (ch, i) => [ch, { Direction: 1, Index: i }];

test("a list's channels are the sends in the endpoints' order, and the outputs by port", () => {
  const peer = {
    key: "ws://a/",
    ports: [port(2, 1), port(2, 2), port(1, 1)],
    endpoints: [endpoint(3, 1, []), endpoint(9, 2, [input(1, 1), input(2, 2)]), endpoint(5, 2, [input(1, 1)])],
    sendStates: [
      { id: 5, fine: 1, flags: 0, name: "Five", destination: "239.0.0.5:5004" },
      { id: 9, fine: 1, flags: 0, name: "Nine", destination: "239.0.0.9:5004" },
    ],
  };
  assert.deepEqual(levelKeys(peer, "receives"), [outputColKey("ws://a/", 1), outputColKey("ws://a/", 2)]);
  // The card's own, by the keys the core's trace gives its steps.
  assert.deepEqual(levelKeys(peer, "inputs"), ["i\u0001ws://a/\u00011"]);
  assert.deepEqual(levelKeys(peer, "outputs"), ["p\u0001ws://a/\u00011", "p\u0001ws://a/\u00012"]);
  assert.deepEqual(levelKeys(peer, "sends"), [
    streamRowKey("Nine", "239.0.0.9:5004", 1),
    streamRowKey("Nine", "239.0.0.9:5004", 2),
    streamRowKey("Five", "239.0.0.5:5004", 1),
  ]);
  assert.deepEqual(levelKeys({ key: "x", ports: null, endpoints: null }, "sends"), []);
});

/** The parts of anyway-control-web's Engine a peer going live uses; subscriptions recorded. */
class FakeEngine {
  constructor() {
    this.queue = [];
    this.on = new Set();
    FakeEngine.last = this;
  }
  transport() {}
  transmit() {
    return new Uint8Array(0);
  }
  takeChanges() {
    return this.queue.splice(0);
  }
  nextDeadline() {}
  handleTimeout() {}
  close() {}
  state() {
    return { state: "live" };
  }
  identity() {
    return { name: "E", model: ROUTE_MODEL };
  }
  find(role) {
    const n = FakeEngine.roles[role];
    if (n === undefined) throw new Error("no such role");
    return n;
  }
  object() {
    return { watched: true };
  }
  value() {
    throw new Error("not yet");
  }
  subscribe(ono, event) {
    this.on.add(`${ono}/${event}`);
  }
  unsubscribe(ono, event) {
    this.on.delete(`${ono}/${event}`);
  }
  callRaw() {
    return 1;
  }
  call() {
    return 1;
  }
}

test("a page that is seen subscribes to the levels, a hidden one does not, and neither draws for them", (t) => {
  FakeEngine.roles = { [STREAMS_ROLE]: 1, [DEVICE_ROLE]: 2, [LEVEL_LISTS.sends]: 71, [LEVEL_LISTS.receives]: 72, [LEVEL_LISTS.inputs]: 73, [LEVEL_LISTS.outputs]: 74 };
  let drawn = 0;
  const told = [];
  const peer = new Peer({
    url: "ws://127.0.0.1:1/",
    glue: { Engine: FakeEngine },
    WebSocketImpl: class {},
    now: () => 0,
    onChange: () => (drawn += 1),
    onLevels: (p, kind, readings) => told.push([kind, [...readings]]),
  });
  t.after(() => peer.close());
  const engine = FakeEngine.last;
  const levels = () => [...engine.on].filter((x) => x.endsWith("/3.1") && x !== "2/3.1").sort();
  peer.start();
  engine.queue.push({ type: "state", state: "live" });
  peer.drive();
  assert.deepEqual(levels(), [], "not asked for yet");
  // The matrix shows what is sent, at the rows, and what is received, at the columns.
  peer.wantLevels(MATRIX_LEVELS);
  assert.deepEqual(levels(), ["71/3.1", "72/3.1"]);
  // A trace opened, and closed: what is received and the card's too, for as long.
  peer.wantLevels(TRACE_LEVELS);
  assert.deepEqual(levels(), ["71/3.1", "72/3.1", "73/3.1", "74/3.1"]);
  peer.wantLevels(MATRIX_LEVELS);
  assert.deepEqual(levels(), ["71/3.1", "72/3.1"]);
  drawn = 0;
  engine.queue.push({ type: "notification", ono: 71, event: "3.1", name: "Observation", value: { Reading: [-6, -9] } });
  peer.drive();
  assert.deepEqual(told, [["sends", [-6, -9]]]);
  assert.equal(drawn, 0);
  // The engine starts again, its lists under other numbers.
  FakeEngine.roles[LEVEL_LISTS.sends] = 81;
  engine.queue.push({ type: "state", state: "live" });
  peer.drive();
  assert.deepEqual(levels(), ["72/3.1", "81/3.1"]);
  peer.wantLevels([]);
  assert.deepEqual(levels(), []);
  // An engine that measures nothing.
  delete FakeEngine.roles[LEVEL_LISTS.sends];
  delete FakeEngine.roles[LEVEL_LISTS.receives];
  peer.wantLevels(MATRIX_LEVELS);
  assert.deepEqual(levels(), []);
});

test("a page follows the levels of sixteen engines at most, its own first, and knows of how many", (t) => {
  FakeEngine.roles = { [STREAMS_ROLE]: 1, [DEVICE_ROLE]: 2, [LEVEL_LISTS.sends]: 71, [LEVEL_LISTS.receives]: 72 };
  const extraUrls = Array.from({ length: 19 }, (_, i) => `ws://127.0.0.1:${100 + i}/`);
  const net = new Network({ homeUrl: "ws://127.0.0.1:1/", extraUrls, glue: { Engine: FakeEngine }, WebSocketImpl: class {}, now: () => 0, onChange: () => {} });
  const peers = [...net.peers.values()];
  t.after(() => peers.forEach((p) => p.close()));
  const followed = () => peers.map((p) => p.engine.on.has("71/3.1") && p.engine.on.has("72/3.1"));
  const say = (p, state) => {
    p.engine.queue.push({ type: "state", state });
    p.drive();
  };
  net.wantLevels(MATRIX_LEVELS);
  assert.ok(followed().every((on) => !on), "none is there yet");
  // They come in any order; the page's own last.
  for (const p of [...peers].reverse()) say(p, "live");
  assert.deepEqual(followed(), peers.map((_, i) => i < MAX_LEVEL_ENGINES));
  assert.deepEqual(net.levelEngines, { followed: 16, of: 20 });
  // One goes: the next in the list takes its place.
  say(peers[3], "waiting");
  assert.equal(followed()[MAX_LEVEL_ENGINES], true);
  assert.deepEqual(net.levelEngines, { followed: 16, of: 19 });
  net.wantLevels([]);
  assert.ok(peers.every((p, i) => i === 3 || !followed()[i]), "a hidden page follows none");
});

test("a meter has one size in every state, and is no control", async () => {
  const css = await readFile(new URL("../page.css", import.meta.url), "utf8");
  const states = [...css.matchAll(/\.lv\[data-l="\w+"\][^{,]*\{([^}]*)\}/g)];
  assert.ok(states.length >= 3);
  for (const [rule, body] of states) {
    if (rule.includes("::after")) continue;
    assert.ok(!/(^|[;\s])(width|height|margin|padding|left|right|top|bottom)\s*:/.test(body), rule);
  }
  assert.match(css, /\n\.lv \{[^}]*position: absolute;[^}]*pointer-events: none;/);
});
