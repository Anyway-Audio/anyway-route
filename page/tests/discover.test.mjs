// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Every device the engines can find is on the page, whatever it has: engines with no sound
// device (no outputs, no inputs, no sends), devices found that send no stream, and an
// engine's clock that idles. node --test page/tests/
//
// The fixtures of view.test.mjs always gave each engine outputs, inputs and a stream; an
// engine with none of them (a Pi with no sound card, as on the bench) fell out of the matrix
// and the phone's lists, and no test saw it. These fixtures have none.
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";

import {
  NONE,
  NO_AID,
  ROUTE_MODEL,
  addressHost,
  buildView,
  foundDevices,
  hostDetail,
} from "../page.mjs";

const AID_1 = "f2313b2700b7dca5c947c26c4666e259";
const AID_2 = "0a0b0c0d0e0f00112233445566778899";
const AID_STREAM = "11111111111111111111111111111111";

/** A clock that runs no PTP (GetClock's role 0), as an engine with no stream gives it. */
const IDLE = {
  domain: 0,
  role: 0,
  locked: false,
  known: 0,
  leader: { identity: "", priority1: 0, clockClass: 0, accuracy: 0, variance: 0 },
  own: { identity: "", priority1: 0, priority2: 0, clockClass: 0, accuracy: 0, variance: 0 },
  offsetNs: 0,
  jitterNs: 0,
  steadiness: 0,
  timestamping: 0,
  settings: { priority1: 250, priority2: 128, neverLead: false },
};

/** An engine with no sound device: no ports, no subscriptions, no sends. */
function bare(key, name, aid, more = {}) {
  return {
    key,
    url: key,
    served: false,
    reachable: true,
    identity: { name, model: ROUTE_MODEL },
    isAnyway: true,
    hasEngine: true,
    deviceInfo: { aid },
    ports: [],
    endpoints: [],
    endpointsStale: false,
    statuses: [],
    states: [],
    sendStates: [],
    streamsSeen: [],
    devicesFound: [],
    clock: IDLE,
    ...more,
  };
}

const AVIO_STREAM = {
  name: "AVIOUSBC-1a2b3c : 2",
  origin: "192.0.2.26",
  sessionId: "2652466",
  host: "192.0.2.26",
  destination: "239.69.192.21:5004",
  channels: 2,
  encoding: "L24",
  sampleRate: 48000,
  packetTime: 1000,
  own: false,
};

/** The bench as the owner saw it: two Pis with no sound card, one AVIO sending, one Stream instance found. */
function bench() {
  const found = [
    // The engine finds itself, under its core listener: the page leaves it out by its device ID.
    { name: "Pi 1 route engine", wsUrl: "ws://192.0.2.124:65001/", address: "192.0.2.124:65000", aid: AID_1, caps: 0 },
    { name: "Pi 2 route engine", wsUrl: "ws://192.0.2.22:65001/", address: "192.0.2.22:65000", aid: AID_2, caps: 0 },
    // An AES70 device that is no engine, sending nothing.
    { name: "Bench Stream", wsUrl: "ws://192.0.2.50:65001/", address: "192.0.2.50:65000", aid: AID_STREAM, caps: 0 },
  ];
  const pi1 = bare("ws://192.0.2.124:8080/", "Pi 1 route engine", AID_1, {
    served: true,
    streamsSeen: [AVIO_STREAM],
    devicesFound: found,
  });
  const pi2 = bare("ws://192.0.2.22:65001/", "Pi 2 route engine", AID_2, { streamsSeen: [AVIO_STREAM], devicesFound: found });
  return { pi1, pi2 };
}

test("engines with no outputs, no inputs and no sends are still on both sides", () => {
  const { pi1, pi2 } = bench();
  const v = buildView([pi2, pi1]);
  // The Receive side: both, ready, with nothing to route to.
  assert.deepEqual(
    v.receives.map((d) => [d.name, d.ready, d.blocks.length]),
    [
      ["Pi 1 route engine", true, 0],
      ["Pi 2 route engine", true, 0],
    ],
  );
  // The Send side: both engines, saying they send nothing, then the AVIO's stream and the
  // Stream instance with none.
  assert.deepEqual(
    v.sends.map((d) => [d.name, d.kind, d.note, d.groups.map((g) => `${g.name} ${g.detail}`)]),
    [
      ["Pi 1 route engine", "engine", "no sends", []],
      ["Pi 2 route engine", "engine", "no sends", []],
      ["192.0.2.26", "host", "", ["AVIOUSBC-1a2b3c : 2 2 ch L24 48 kHz"]],
      ["Bench Stream", "host", "no streams", []],
    ],
  );
  // Each opens in the device view: the engines as engines, the others read-only by address.
  assert.deepEqual(
    v.sends.map((d) => d.key),
    ["ws://192.0.2.124:8080/", "ws://192.0.2.22:65001/", "\u0002host\u0001192.0.2.26", "\u0002host\u0001192.0.2.50"],
  );
  assert.equal(v.routes.size, 0);
});

test("an engine not read yet is a receive that is not ready, and a Send device not said to have no inputs", () => {
  const p = bare("ws://192.0.2.1:8080/", "Loft", AID_1, { endpoints: null, ports: null, deviceInfo: null });
  const v = buildView([p]);
  assert.equal(v.receives[0].ready, false);
  assert.deepEqual(v.receives[0].blocks, []);
  assert.deepEqual(
    v.sends.map((d) => [d.name, d.note]),
    [["Loft", NONE]],
  );
});

test("each way a found entry is known for an engine is enough on its own", () => {
  const entry = (more) => ({ name: "DNS-SD name", wsUrl: "ws://192.0.2.9:65001/", address: "192.0.2.9:65000", aid: NO_AID, caps: 0, ...more });
  // By device ID alone: the engine renamed, at another address than the entry's.
  const renamed = bare("ws://engine.example:8080/", "Renamed", AID_2, { devicesFound: [entry({ aid: AID_2 })] });
  assert.deepEqual(foundDevices([renamed], [renamed]), []);
  // By URL alone: a peer opened at it, not yet probed (neither an engine nor not one).
  const unprobed = { key: "ws://192.0.2.9:65001/", url: "ws://192.0.2.9:65001/", isAnyway: null };
  const home = bare("ws://engine.example:8080/", "Home", AID_1, { devicesFound: [entry({ aid: AID_STREAM })] });
  assert.deepEqual(foundDevices([home, unprobed], [home]), []);
  // By address: the served engine not read yet (no name, no device ID) finds itself at its core listener.
  const served = bare("ws://192.0.2.9:8080/", "", AID_1, { identity: null, deviceInfo: null, devicesFound: [entry({ aid: AID_1 })] });
  assert.deepEqual(foundDevices([served], [served]), []);
  assert.deepEqual(buildView([served]).sends.map((d) => d.kind), ["engine"]);
  // An entry with no device ID at an engine's address, the engine renamed: that engine.
  const noAid = bare("ws://192.0.2.9:8080/", "Renamed", AID_1, { devicesFound: [entry()] });
  assert.deepEqual(foundDevices([noAid], [noAid]), []);
  // Another device at an engine's address, both with device IDs that differ: listed.
  const other = bare("ws://192.0.2.9:8080/", "Home", AID_1, { devicesFound: [entry({ aid: AID_STREAM, name: "Stream here" })] });
  assert.deepEqual(foundDevices([other], [other]), [{ host: "192.0.2.9", name: "Stream here" }]);
});

test("a device found is listed once: not when it is an engine, by device ID, address or name and host", () => {
  const { pi1, pi2 } = bench();
  assert.deepEqual(foundDevices([pi1, pi2], [pi1, pi2]), [
    { host: "192.0.2.50", name: "Bench Stream" },
    { host: "192.0.2.50", name: "Bench Stream" },
  ]);
  // Pi 2 not opened yet (its peer has no device ID yet): its entry is known by its URL.
  const early = { ...pi2, deviceInfo: null };
  assert.deepEqual(
    foundDevices([pi1, early], [pi1, early]).map((f) => f.name),
    ["Bench Stream", "Bench Stream"],
  );
  // An entry with no device ID, at an engine's address under the engine's name: that engine.
  const noAid = bare("ws://192.0.2.124:8080/", "Pi 1 route engine", NO_AID, {
    devicesFound: [{ name: "Pi 1 route engine", wsUrl: "ws://192.0.2.124:65001/", address: "192.0.2.124:65000", aid: NO_AID, caps: 0 }],
  });
  assert.deepEqual(foundDevices([noAid], [noAid]), []);
  // The view lists the found device once.
  assert.equal(buildView([pi1, pi2]).sends.filter((d) => d.name === "Bench Stream").length, 1);
});

test("a device opened that is not an Anyway device is a Send device, by its address", () => {
  const { pi1 } = bench();
  const amp = { key: "ws://192.0.2.60:65001/", url: "ws://192.0.2.60:65001/", reachable: false, identity: { name: "", model: "Amp 4" }, isAnyway: false };
  const v = buildView([pi1, amp]);
  const d = v.sends.find((x) => x.key === "\u0002host\u0001192.0.2.60");
  assert.deepEqual([d.name, d.note], ["Amp 4", "no streams"]);
  assert.equal(v.receives.length, 1);
});

test("a stream from a device found by DNS-SD goes under the device's name", () => {
  const { pi1 } = bench();
  const avio = { name: "Stage AVIO", wsUrl: "ws://192.0.2.26:65001/", address: "192.0.2.26:65000", aid: NO_AID, caps: 0 };
  const p = { ...pi1, devicesFound: [...pi1.devicesFound, avio] };
  const v = buildView([p]);
  const d = v.sends.find((x) => x.key === "\u0002host\u0001192.0.2.26");
  assert.equal(d.name, "Stage AVIO");
  assert.deepEqual(
    d.groups.map((g) => g.name),
    ["AVIOUSBC-1a2b3c : 2"],
  );
  assert.equal(d.note, "");
  // Its device view says the name too.
  assert.equal(hostDetail([p], "192.0.2.26").name, "Stage AVIO");
  assert.equal(hostDetail([p], "192.0.2.50").name, "Bench Stream");
  assert.equal(hostDetail([p], "192.0.2.50").streams.length, 0);
});

test("a device's address gives its host: IPv4 and port, IPv6 in brackets, a URL", () => {
  assert.equal(addressHost("192.0.2.22:65000"), "192.0.2.22");
  assert.equal(addressHost("192.0.2.22"), "192.0.2.22");
  assert.equal(addressHost("[2001:db8::1]:65000"), "2001:db8::1");
  assert.equal(addressHost("2001:db8::1"), "2001:db8::1");
  assert.equal(addressHost("ws://192.0.2.22:65001/"), "192.0.2.22");
  assert.equal(addressHost("ws://[2001:db8::1]:65001/"), "2001:db8::1");
  assert.equal(addressHost(""), "");
  assert.equal(addressHost(undefined), "");
});

test("a clock that runs no PTP says it idles, not a dash and not unknown", () => {
  // The rule is the core's (view::clocks, twinned there); the view draws what it says.
  const { pi1, pi2 } = bench();
  const v = buildView([pi1, pi2]);
  assert.deepEqual(
    v.clocks.map((c) => c.summary.state),
    ["Idle", "Idle"],
  );
  const by = Object.fromEntries(v.clocks[0].rows.map((r) => [r.label, r.value]));
  assert.equal(by.Clock, "idle: no PTP clock runs until a stream is received or sent, or the clock is pinned, domain 0");
  assert.equal(v.clocks[0].summary.title, "Idle: no PTP clock runs until a stream is received or sent, or the clock is pinned");
  // The clock's own six rows (the rank and health rows follow them).
  assert.ok(!v.clocks[0].rows.slice(0, 6).some((r) => /unknown/.test(r.value)), "no unknown");
  // Not read, or not reached: still a dash, never "Idle".
  assert.equal(buildView([{ ...pi1, clock: null }]).clocks[0].summary.state, NONE);
  assert.equal(buildView([{ ...pi1, reachable: false }]).clocks[0].summary.state, NONE);
});
