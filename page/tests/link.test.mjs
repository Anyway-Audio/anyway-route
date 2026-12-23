// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The link sign: what the page asks the core about, and what the core answers.
// node --test page/tests/
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";

import { Attention, BEAT_MS, BUSY_MS, linkDevices, linkSummary } from "../page.mjs";

const peer = (key, state, name, more = {}) => ({ key, link: { state }, identity: name === null ? null : { name }, foundName: "", isAnyway: true, ...more });
/** The core's limit (view::link::HEARD_LIMIT_MS). */
const HEARD = 20_000;
const HOME = "ws://192.0.2.10:8080/";

test("before the first answer a device is named by its address and is being asked, not lost", () => {
  const seen = new Map();
  const d = linkDevices([peer(HOME, "connecting", null, { isAnyway: null })], HOME, new Map(), seen, 1000);
  assert.deepEqual(d, [{ name: "192.0.2.10:8080", state: "connecting", since_ms: null, waited_ms: 0, connected: true, model: undefined, version: undefined }]);
  // Waiting, never live: still not "lost", and no time.
  const again = linkDevices([peer(HOME, "waiting", null, { isAnyway: null })], HOME, new Map(), seen, 2000);
  assert.deepEqual([again[0].state, again[0].since_ms], ["connecting", null]);
});

test("a device that answered and no longer does is lost since the page first saw it so, and the time goes when it is back", () => {
  const seen = new Map();
  const at = (state, now) => linkDevices([peer(HOME, state, "Laptop")], HOME, new Map(), seen, now)[0];
  assert.deepEqual([at("live", 1000).state, at("live", 1000).since_ms], ["live", 1000]);
  assert.deepEqual([at("waiting", 5000).state, at("waiting", 5000).since_ms], ["lost", 5000]);
  assert.equal(at("waiting", 9000).since_ms, 5000);
  assert.equal(at("closed", 9500).since_ms, 5000);
  assert.equal(at("live", 10000).state, "live");
  assert.equal(at("waiting", 12000).since_ms, 12000);
});

test("forty devices that never answer make the sign a cross after 10 s, not before; one that comes back into the list is asked anew", () => {
  const seen = new Map();
  const dead = Array.from({ length: 40 }, (_, i) => peer(`ws://192.0.2.${100 + i}:8080/`, i % 2 ? "waiting" : "connecting", null, { isAnyway: null, foundName: `Pi ${i}` }));
  const sum = (now, list = dead) => linkSummary(linkDevices([peer(HOME, "live", "Laptop"), ...list], HOME, new Map(), seen, now), 0);
  assert.equal(sum(1000).state, "good");
  assert.equal(sum(10_999).state, "good");
  const s = sum(11_000);
  assert.deepEqual([s.state, s.word, s.count, s.devices[0].text], ["degraded", "Live", "1 of 41 live", "Pi 0 · Not reachable"]);
  assert.equal(sum(12_000, []).state, "good");
  assert.equal(sum(13_000).state, "good");
});

test("a device whose connection stands but that says nothing for 20 s is not live, since it was last heard", () => {
  const seen = new Map();
  const at = (quietMs) => linkSummary(linkDevices([peer(HOME, "live", "Laptop"), peer("ws://192.0.2.11:8080/", "live", "Pi 1", { quietMs })], HOME, new Map(), seen, Date.UTC(2026, 11, 22, 18, 42, 30)), 0);
  assert.equal(at(19_999).state, "good");
  const s = at(20_000);
  assert.deepEqual([s.state, s.devices[0].text], ["degraded", "Pi 1 · Not reachable since 18:42"]);
  assert.equal(at(100).state, "good");
});

test("a page that was stopped or too busy to read does not take its own silence for a device's", () => {
  let now = 0;
  let queue = [];
  const a = new Attention(() => now, (f) => queue.push(f));
  const drain = () => { for (const f of queue.splice(0)) f(); };
  const run = (ms, every = BEAT_MS) => { for (const end = now + ms; now < end; ) { now += every; a.beat(); drain(); } };
  run(1000);
  assert.deepEqual([a.listened, a.stopped], [1000, false]);
  // However long the stop, it counts for 2 s at most.
  for (const stop of [12_000, 22_000, 50_000, 3_600_000]) {
    const before = a.listened;
    now += stop;
    assert.equal(a.stopped, true, "before any beat has told of the stop");
    assert.equal(a.beat(), true);
    drain();
    assert.deepEqual([a.listened - before, a.stopped, a.wokeAt], [BUSY_MS, false, now]);
    run(1000);
  }
  // A long draw is no stop.
  now += 4000;
  assert.equal(a.beat(), false);
  drain();
  // Busy: the beats come, and what is posted behind them does not. No time was listened.
  const before = a.listened;
  for (let i = 0; i < 80; i++) { now += BEAT_MS; a.beat(); }
  assert.equal(a.listened, before);
  // A message read then counts from the time it is read: read first, in its turn.
  const heardAt = a.ms;
  drain();
  assert.equal(Math.max(0, a.listened - heardAt), 0);
  // A device that is dead is told in 20 s of listening, whatever came before.
  run(HEARD - 250);
  assert.ok(a.listened - heardAt < HEARD);
  run(250);
  assert.ok(a.listened - heardAt >= HEARD);
  // Also where every beat comes 3 s after the last: ten of them.
  const slow = a.listened;
  run(30_000, 3000);
  assert.equal(a.listened - slow, HEARD);
  // Asked by that clock too.
  const seen = new Map();
  const sum = (listened) => linkSummary(linkDevices([peer(HOME, "live", "Laptop"), peer("ws://192.0.2.11:8080/", "connecting", null, { isAnyway: null })], HOME, new Map(), seen, 60_000 + listened * 10, listened), 0).state;
  assert.deepEqual([sum(0), sum(9999), sum(10_000)], ["good", "good", "degraded"]);
});

test("the matrix's name wins, a device that is no Anyway engine is not counted, and only the page's own engine is connected", () => {
  const peers = [peer(HOME, "live", "Laptop"), peer("ws://192.0.2.11:8080/", "live", "Pi 1"), peer("ws://192.0.2.12:8080/", "live", "Mixer", { isAnyway: false }), peer("ws://192.0.2.13:8080/", "connecting", "", { foundName: "Pi 3" })];
  const d = linkDevices(peers, HOME, new Map([["ws://192.0.2.11:8080/", "Stage / Pi 1"]]), new Map(), 0);
  assert.deepEqual(d.map((x) => [x.name, x.connected]), [["Laptop", true], ["Stage / Pi 1", false], ["Pi 3", false]]);
});

test("who runs an older version is said once, from what each engine says of itself", () => {
  const on = (version) => ({ identity: { model: "Anyway Route engine", version } });
  const peers = [peer(HOME, "live", "Laptop", on("0.1.0-beta.10")), peer("ws://192.0.2.11:8080/", "live", "Pi 1", on("0.1.0-beta.9"))];
  const sum = linkSummary(linkDevices(peers, HOME, new Map([[HOME, "Laptop"], ["ws://192.0.2.11:8080/", "Pi 1"]]), new Map(), 0), 0);
  assert.deepEqual([sum.behind, sum.show], ["1 of 2 computers runs an older version", "Show"]);
  assert.deepEqual(sum.devices.map((d) => d.text), ["Laptop · Live · 0.1.0-beta.10", "Pi 1 · Live · 0.1.0-beta.9, older"]);
});

test("the core gives the sign, the words and the list", () => {
  const sum = linkSummary(
    [
      { name: "Laptop", state: "live", since_ms: null, connected: true },
      { name: "Pi 2", state: "lost", since_ms: Date.UTC(2026, 11, 22, 18, 42, 10), connected: false },
      { name: "Pi 1", state: "live", since_ms: null, connected: false },
    ],
    0,
  );
  assert.deepEqual([sum.state, sum.name, sum.word, sum.text, sum.count], ["degraded", "Laptop", "Live", "Laptop · Live", "2 of 3 live"]);
  assert.equal(sum.spoken, "Connected to Laptop, Live, 2 of 3 devices live");
  assert.deepEqual(sum.devices.map((d) => d.text), ["Pi 2 · Not reachable since 18:42", "Laptop · Live", "Pi 1 · Live"]);
  assert.deepEqual(sum.devices.map((d) => d.connected), [false, true, false]);
  assert.deepEqual([linkSummary([], 0).state, linkSummary([{ name: "Laptop", state: "lost", since_ms: null, connected: true }], 0).word], ["none", "Lost"]);
});

test("a name comes back as it went in: markup, and 255 bytes of it", () => {
  const markup = '<img src=x onerror="alert(1)"> & <b>Desk</b>';
  const long = "\u{1F3B5}".repeat(63) + "abc";
  for (const name of [markup, long]) {
    const sum = linkSummary([{ name, state: "live", since_ms: null, connected: true }], 0);
    assert.equal(sum.name, name);
    assert.equal(sum.devices[0].name, name);
  }
  assert.equal(new TextEncoder().encode(long).length, 255);
});
