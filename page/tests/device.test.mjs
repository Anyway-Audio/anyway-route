// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// A device opened (its view, what an edit plans) and the clear of alerts and events:
// node --test page/tests/
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";

import {
  NONE,
  NO_AID,
  ROUTE_MODEL,
  alertList,
  webHref,
  readCutoffs,
  CUTOFFS_KEPT,
  clockHistoryRows,
  subLabelPlan,
  alertSections,
  clearAlerts,
  clearEvents,
  deviceRoute,
  deviceHash,
  engineDetail,
  enablePlan,
  eventList,
  formatUptime,
  fromInput,
  hostDetail,
  labelProblem,
  loadAlertBook,
  observeAlerts,
  newSendPlan,
  planShown,
  portCountPlan,
  portsSettable,
  saveAlertBook,
  pickPlan,
  sendChannelsPlan,
  sendNamePlan,
  streamAdaptation,
  toOutput,
} from "../page.mjs";

const out = (i, role = `Out ${i}`) => ({ Owner: 4096, ID: { Direction: 2, Index: i }, Role: role });
const inp = (i, role = `In ${i}`) => ({ Owner: 4096, ID: { Direction: 1, Index: i }, Role: role });
const PORTS = [out(1, "Speakers L"), out(2, "Speakers R"), inp(1, "Mic"), inp(2), inp(3)];

const sub = (id, name, map) => ({
  IDInternal: id,
  Direction: 1,
  UserLabel: "",
  ChannelMap: map,
  AdaptationData: streamAdaptation(name),
  RedundantSetID: 0,
});
const send = (id, name, inputs) => ({
  IDInternal: id,
  Direction: 2,
  UserLabel: name,
  ChannelMap: inputs.map((x, i) => fromInput(i + 1, x)),
  AdaptationData: [],
  RedundantSetID: 0,
});
const AID = "0123456789abcdef0123456789abcdef";

function engine(more = {}) {
  return {
    key: "ws://192.0.2.10:65001/",
    url: "ws://192.0.2.10:65001/",
    served: true,
    reachable: true,
    identity: { name: "Desk", model: ROUTE_MODEL, version: "0.1.0-alpha.1" },
    isAnyway: true,
    hasEngine: true,
    deviceInfo: { aid: AID, caps: 0, state: 0, uptime: 93784 },
    webUrl: "http://192.0.2.10:8080/",
    ports: PORTS,
    endpoints: [sub(2, "Stage", [toOutput(1, 1), toOutput(2, 2)]), send(1, "Desk", [1, 2])],
    endpointsStale: false,
    statuses: [],
    states: [{ id: 2, fine: 3, flags: 0, name: "Stage", identity: "", lastHeard: 0, delay: 3.25 }],
    sendStates: [{ id: 1, fine: 1, flags: 0, name: "Desk", uid: "", destination: "239.69.1.2:5004", sent: 0 }],
    streamsSeen: [],
    clock: null,
    health: null,
    unsupported: [],
    ...more,
  };
}

// --- small words

test("an uptime is said in its two largest units", () => {
  assert.equal(formatUptime(45), "45 s");
  assert.equal(formatUptime(250), "4 min 10 s");
  assert.equal(formatUptime(7500), "2 h 5 min");
  assert.equal(formatUptime(93784), "1 d 2 h");
  assert.equal(formatUptime(null), NONE);
  assert.equal(formatUptime("18446744073709551615"), NONE);
});

test("a name is refused when empty, with a control character, or too long", () => {
  assert.equal(labelProblem("Desk"), "");
  assert.match(labelProblem("  "), /empty/);
  assert.match(labelProblem("a\tb"), /control/);
  assert.equal(labelProblem("ü".repeat(255)), "");
  assert.match(labelProblem("x".repeat(256)), /255 characters/);
  // The device name's limit is 255 bytes (SetDeviceName): 128 two-byte characters are 256.
  assert.match(labelProblem("ü".repeat(128), { bytes: true }), /255 bytes/);
  assert.equal(labelProblem("ü".repeat(127), { bytes: true }), "");
});

test("a device's place in the address is read back as written", () => {
  for (const [kind, id] of [
    ["engine", "ws://192.0.2.10:65001/"],
    ["host", "192.0.2.26"],
    ["clock", "00-1D-C1-FF-FE-12-34-56"],
  ]) {
    assert.deepEqual(deviceRoute(deviceHash(kind, id)), { kind, id });
  }
  assert.equal(deviceRoute(""), null);
  assert.equal(deviceRoute("#nothing"), null);
  assert.equal(deviceRoute("#device=nope:x"), null);
});

// --- an engine opened

test("an engine opened shows its facts, channels, sends and receives", () => {
  const d = engineDetail([engine()], "ws://192.0.2.10:65001/");
  assert.equal(d.kind, "engine");
  assert.equal(d.name, "Desk");
  assert.equal(d.editable, true);
  const facts = Object.fromEntries(d.facts.map((f) => [f.label, f.value]));
  assert.equal(facts.Version, "0.1.0-alpha.1");
  assert.equal(facts.Address, "192.0.2.10:65001");
  assert.equal(facts.Page, "http://192.0.2.10:8080/");
  assert.equal(facts.Metrics, NONE, "an engine that serves no metrics, or does not say");
  assert.equal(facts.Uptime, "1 d 2 h");
  assert.equal(facts["Device ID"], AID);
  assert.ok(!("Patch" in facts), "nothing said of a patch that takes changes");
  assert.deepEqual(d.inputs.map((x) => [x.index, x.name]), [[1, "Mic"], [2, "In 2"], [3, "In 3"]]);
  assert.deepEqual(d.outputs.map((x) => x.name), ["Speakers L", "Speakers R"]);
  assert.deepEqual(d.sends, [
    {
      id: 1,
      name: "Desk",
      channels: 2,
      inputs: [
        { index: 1, missing: false },
        { index: 2, missing: false },
      ],
      destination: "239.69.1.2:5004",
      on: true,
      words: "Sending",
      problem: false,
    },
  ]);
  assert.equal(d.receives.length, 1);
  assert.deepEqual(
    { ...d.receives[0], words: d.receives[0].words },
    {
      id: 2,
      name: "Stage",
      label: "",
      outputs: "1 → Speakers L, 2 → Speakers R",
      path2: null,
      inSet: false,
      delay: "3.3 ms",
      on: true,
      words: "Playing",
      problem: false,
    },
  );
});

test("a pinned engine is shown, and nothing of it can be changed", () => {
  const d = engineDetail([engine({ deviceInfo: { aid: AID, state: 2, uptime: 5 } })], "ws://192.0.2.10:65001/");
  assert.equal(d.editable, false);
  assert.equal(d.why, "pinned");
  assert.equal(d.facts.find((f) => f.label === "Patch").value, "Pinned");
});

test("an engine the page cannot reach is shown, not editable, its values a dash", () => {
  const d = engineDetail([engine({ reachable: false })], "ws://192.0.2.10:65001/");
  assert.equal(d.editable, false);
  assert.equal(d.why, "not reachable");
  assert.equal(engineDetail([engine()], "ws://elsewhere/"), null);
  const unread = engineDetail([engine({ endpoints: null, deviceInfo: null })], "ws://192.0.2.10:65001/");
  assert.equal(unread.editable, false);
  assert.equal(unread.facts.find((f) => f.label === "Uptime").value, NONE);
});

test("a send's state words and problem come from its fine state", () => {
  const d = engineDetail(
    [engine({ sendStates: [{ id: 1, fine: 10, flags: 0, name: "Desk", uid: "", destination: "239.69.1.2:5004", sent: 0 }] })],
    "ws://192.0.2.10:65001/",
  );
  assert.equal(d.sends[0].problem, true);
  assert.match(d.sends[0].words, /announces its address/);
  const off = engineDetail(
    [engine({ sendStates: [{ id: 1, fine: 0, flags: 0, name: "Desk", uid: "", destination: "239.69.1.2:5004", sent: 0 }] })],
    "ws://192.0.2.10:65001/",
  );
  assert.equal(off.sends[0].on, false);
  assert.equal(off.sends[0].problem, false);
});

// --- a device that is not an engine

test("an address that sends streams opens read-only: its streams and who sees them", () => {
  const seen = (name, host, destination, channels) => ({
    name,
    origin: host,
    sessionId: "1",
    host,
    destination,
    channels,
    encoding: "L24",
    sampleRate: 48000,
    packetTime: 1000,
    own: false,
  });
  const a = engine({ streamsSeen: [seen("AVIO-1 : 2", "192.0.2.26", "239.1.2.3:5004", 2), seen("Other", "192.0.2.27", "239.1.2.4:5004", 8)] });
  const b = engine({
    key: "ws://192.0.2.11:65001/",
    url: "ws://192.0.2.11:65001/",
    identity: { name: "Lounge" },
    streamsSeen: [seen("AVIO-1 : 2", "192.0.2.26", "239.1.2.3:5004", 2)],
    devicesFound: [],
  });
  a.devicesFound = [{ name: "AVIO-1", wsUrl: "", address: "192.0.2.26:65000", aid: NO_AID, caps: 0 }];
  const d = hostDetail([a, b], "192.0.2.26");
  assert.equal(d.kind, "host");
  assert.equal(d.name, "AVIO-1");
  assert.equal(d.editable, false);
  assert.deepEqual(d.streams, [
    { name: "AVIO-1 : 2", channels: 2, format: "L24 48 kHz", destination: "239.1.2.3:5004", seenBy: "Desk, Lounge" },
  ]);
  assert.equal(d.facts.find((f) => f.label === "Address").value, "192.0.2.26");
  assert.equal(hostDetail([a, b], "192.0.2.99").streams.length, 0);
});

// --- what an edit plans

test("renaming a send checks the name and sets its label", () => {
  const p = engine();
  assert.deepEqual(sendNamePlan(p, 1, "Desk mics"), { ops: [{ method: "SetEndpointUserLabel", args: [1, "Desk mics"] }] });
  assert.deepEqual(sendNamePlan(p, 1, "Desk"), { ops: [] });
  assert.match(sendNamePlan(p, 1, "").error, /empty/);
  assert.match(sendNamePlan(p, 9, "X").error, /gone/);
  const two = engine({ endpoints: [send(1, "Desk", [1]), send(3, "Talkback", [2])] });
  assert.match(sendNamePlan(two, 1, "Talkback").error, /another send/);
});

test("a send's channel count: fewer drops the last, more carry the next inputs", () => {
  const p = engine();
  assert.deepEqual(sendChannelsPlan(p, 1, 1), { ops: [{ method: "SetEndpointChannelMap", args: [1, [fromInput(1, 1)]] }] });
  assert.deepEqual(sendChannelsPlan(p, 1, 2), { ops: [] });
  assert.deepEqual(sendChannelsPlan(p, 1, 5).ops[0].args[1], [fromInput(1, 1), fromInput(2, 2), fromInput(3, 3), fromInput(4, 1), fromInput(5, 2)]);
  assert.match(sendChannelsPlan(p, 1, 9).error, /1 to 8/);
  assert.match(sendChannelsPlan(p, 1, 0).error, /1 to 8/);
  assert.match(sendChannelsPlan(p, 2, 1).error, /gone/);
  assert.match(sendChannelsPlan(engine({ endpointsStale: true }), 1, 1).error, /read again/);
});

test("turning a send or a receive on and off", () => {
  const p = engine();
  assert.deepEqual(enablePlan(p, 1, false), { ops: [{ method: "ApplyEndpointCommand", args: [1, "Stop"] }] });
  assert.deepEqual(enablePlan(p, 2, true), { ops: [{ method: "ApplyEndpointCommand", args: [2, "Start"] }] });
  assert.match(enablePlan(p, 7, true).error, /gone/);
});

test("a rename is shown once the endpoints carry the new label", () => {
  const ops = [{ method: "SetEndpointUserLabel", args: [1, "New"] }];
  assert.equal(planShown([send(1, "Old", [1])], ops, new Set([1])), false);
  assert.equal(planShown([send(1, "New", [1])], ops, new Set([1])), true);
});

// --- alerts: acknowledged, resolved, cleared

const alerting = (alerts, more = {}) => engine({ alerts, ...more });
const alert = (seq, text, level = 1, since = 1000) => ({ seq, kind: 3, level, id: 2, since, text });

test("clear acknowledges the alerts that stand: they are kept, not dropped", () => {
  const book = loadAlertBook(null);
  const now = alertList([alerting([alert(1, "silence: no packets", 2), alert(2, "resyncing")])]);
  observeAlerts(book, now, new Set([AID]), 5000);
  let s = alertSections(book, now);
  assert.equal(s.standing.length, 2);
  clearAlerts(book, now);
  s = alertSections(book, now);
  assert.equal(s.standing.length, 0);
  assert.equal(s.acknowledged.length, 2, "an acknowledged alert that still stands is still listed");
});

test("an acknowledged alert comes back when its text changes or it is raised again", () => {
  const book = loadAlertBook(null);
  let now = alertList([alerting([alert(1, "PTP leader changed: from A to B")])]);
  observeAlerts(book, now, new Set([AID]), 1);
  clearAlerts(book, now);
  now = alertList([alerting([alert(1, "PTP leader changed: from B to C")])]);
  observeAlerts(book, now, new Set([AID]), 2);
  assert.equal(alertSections(book, now).standing.length, 1, "the condition changed");
  clearAlerts(book, now);
  now = alertList([alerting([alert(2, "PTP leader changed: from B to C", 1, 9000)])]);
  observeAlerts(book, now, new Set([AID]), 3);
  assert.equal(alertSections(book, now).standing.length, 1, "raised again: a new alert");
});

test("an alert that goes is kept as resolved until cleared", () => {
  const book = loadAlertBook(null);
  observeAlerts(book, alertList([alerting([alert(1, "silence: no packets", 2)])]), new Set([AID]), 1000);
  const none = alertList([alerting([])]);
  observeAlerts(book, none, new Set([AID]), 2000);
  let s = alertSections(book, none);
  assert.equal(s.resolved.length, 1);
  assert.equal(s.resolved[0].ended, 2000);
  assert.equal(s.resolved[0].text, "silence: no packets");
  clearAlerts(book, none);
  s = alertSections(book, none);
  assert.equal(s.resolved.length, 0);
});

test("an engine the page cannot read now resolves none of its alerts", () => {
  const book = loadAlertBook(null);
  observeAlerts(book, alertList([alerting([alert(1, "x")])]), new Set([AID]), 1);
  observeAlerts(book, [], new Set(), 2);
  assert.equal(alertSections(book, []).resolved.length, 0);
});

test("the book is kept as text and read back; a broken one starts empty", () => {
  const book = loadAlertBook(null);
  const now = alertList([alerting([alert(1, "a")])]);
  observeAlerts(book, now, new Set([AID]), 1);
  clearAlerts(book, now);
  const again = loadAlertBook(saveAlertBook(book));
  assert.equal(alertSections(again, now).acknowledged.length, 1);
  assert.equal(alertSections(loadAlertBook("{broken"), now).standing.length, 1);
  assert.equal(alertSections(loadAlertBook('{"acked":5}'), now).standing.length, 1);
});

test("an alert is known by the engine's device ID, so another address of it agrees", () => {
  const [a] = alertList([alerting([alert(4, "x")])]);
  const [b] = alertList([alerting([alert(4, "x")], { key: "ws://192.0.2.10:65002/" })]);
  assert.equal(a.id, b.id);
  const [c] = alertList([alerting([alert(4, "x")], { deviceInfo: null })]);
  assert.notEqual(c.id, a.id);
});

// --- events: clear is a cutoff

const ev = (seq, time, text = `event ${seq}`) => ({ seq, time, version: 2, kind: 3, id: 0, source: { kind: 0, principal: "", name: "", via: 0, peer: "" }, text });

test("clear hides the events shown, and newer ones still come", () => {
  const p = engine({ events: [ev(3, 3000), ev(2, 2000), ev(1, 1000)] });
  const cut = clearEvents([p], {});
  assert.deepEqual(cut, { [AID]: { seq: 3, time: 3000 } });
  assert.equal(eventList([p], 10, cut).length, 0);
  const later = engine({ events: [ev(4, 4000), ev(3, 3000)] });
  assert.deepEqual(eventList([later], 10, cut).map((e) => e.text), ["event 4"]);
});

test("after the engine restarts, its new events show though their numbers start again", () => {
  const cut = { [AID]: { seq: 50, time: 9000 } };
  const restarted = engine({ events: [ev(2, 12000), ev(1, 11000)] });
  assert.equal(eventList([restarted], 10, cut).length, 2);
});

test("clear never moves a cutoff back", () => {
  const cut = { [AID]: { seq: 9, time: 9000 } };
  const p = engine({ events: [ev(3, 3000)] });
  assert.deepEqual(clearEvents([p], cut), cut);
});

// --- what else the device says: access, faults, history, the clock's last minutes

test("a viewer sees every control disabled, and why; an operator may route but not rename", () => {
  const viewer = engineDetail([engine({ access: { role: 1, kind: 2, name: "", locked: false } })], "ws://192.0.2.10:65001/");
  assert.equal(viewer.canOperate, false);
  assert.equal(viewer.canAdminister, false);
  assert.equal(viewer.why, "viewer");
  assert.equal(viewer.facts.find((f) => f.label === "Access").value, "Viewer");
  const op = engineDetail([engine({ access: { role: 2, kind: 2, name: "", locked: false } })], "ws://192.0.2.10:65001/");
  assert.equal(op.canOperate, true);
  assert.equal(op.canAdminister, false);
  assert.equal(op.adminWhy, "needs admin");
  const admin = engineDetail([engine()], "ws://192.0.2.10:65001/");
  assert.equal(admin.canAdminister, true, "an engine that does not say gives full access");
  const locked = engineDetail([engine({ access: { role: 3, kind: 1, name: "", locked: true } })], "ws://192.0.2.10:65001/");
  assert.equal(locked.canOperate, false);
  assert.equal(locked.why, "locked");
});

test("device-wide faults and the operational state are said", () => {
  const ok = engineDetail([engine({ deviceStates: [], operational: "NormalOperation" })], "ws://192.0.2.10:65001/");
  assert.equal(ok.facts.find((f) => f.label === "State").value, "Normal");
  const bad = engineDetail(
    [engine({ deviceStates: [{ code: 1, text: "needs a wired network" }, { code: 2, text: "no input device" }], operational: 3 })],
    "ws://192.0.2.10:65001/",
  );
  assert.equal(bad.facts.find((f) => f.label === "State").value, "Fault: needs a wired network, no input device");
  assert.equal(bad.fault, true);
});

test("the device's history is listed newest first, each line about its endpoint", () => {
  const src = { kind: 2, principal: "", name: "", via: 2, peer: "192.0.2.50:5000" };
  const d = engineDetail(
    [
      engine({
        history: [
          { seq: 9, time: 9000, id: 1, line: "renamed", source: src },
          { seq: 8, time: 8000, id: 2, line: "added", source: src },
          { seq: 7, time: 7000, id: 0, line: "engine started", source: { kind: 0, principal: "", name: "", via: 0, peer: "" } },
        ],
      }),
    ],
    "ws://192.0.2.10:65001/",
  );
  assert.deepEqual(
    d.history.map((h) => [h.about, h.text, h.who]),
    [
      ["Desk", "renamed", "anonymous"],
      ["Stage", "added", "anonymous"],
      ["engine", "engine started", "the device"],
    ],
  );
});

test("the clock's last minutes are summed up: locked seconds, path delay and jitter ranges", () => {
  const pt = (locked, delay, jitter, known = 2 | 4) => ({ time: 1, role: 2, locked, known, offsetNs: 0, pathDelayNs: delay, jitterNs: jitter, leader: "L" });
  const rows = clockHistoryRows([pt(true, 12000, 300), pt(true, 40000, 900), pt(false, 0, 0, 0)]);
  assert.deepEqual(rows, [
    { label: "Last 3 s", value: "locked 2 s of 3" },
    { label: "Path delay, last 3 s", value: "12.0 µs to 40.0 µs" },
    { label: "Jitter, last 3 s", value: "300 ns to 900 ns" },
  ]);
  assert.deepEqual(clockHistoryRows([]), []);
  assert.deepEqual(clockHistoryRows([pt(false, 0, 0, 0)].map((x) => ({ ...x, role: 0 }))), [], "no clock ran");
  assert.deepEqual(clockHistoryRows(null), []);
});

test("a subscription's label may be set, or emptied", () => {
  const p = engine();
  assert.deepEqual(subLabelPlan(p, 2, "Stage left"), { ops: [{ method: "SetEndpointUserLabel", args: [2, "Stage left"] }] });
  assert.deepEqual(subLabelPlan(p, 2, ""), { ops: [] });
  assert.match(subLabelPlan(p, 2, "a\nb").error, /control/);
  assert.match(subLabelPlan(p, 1, "x").error, /gone/);
});

// --- from the review

test("an engine's page address is a link only when it is http or https", () => {
  assert.equal(webHref("http://192.0.2.10:8080/"), "http://192.0.2.10:8080/");
  assert.equal(webHref("javascript:alert(1)"), "");
  assert.equal(webHref("not a url"), "");
  const d = engineDetail([engine({ webUrl: "javascript:alert(1)" })], "ws://192.0.2.10:65001/");
  const page = d.facts.find((f) => f.label === "Page");
  assert.equal(page.href, "");
  assert.equal(page.value, "javascript:alert(1)", "said as text");
});

test("an event whose time is not known is never hidden by a cutoff", () => {
  const cut = { [AID]: { seq: 50, time: 9000 } };
  assert.equal(eventList([engine({ events: [ev(2, 0)] })], 10, cut).length, 1);
});

test("a kept book with a malformed ended alert drops it; standing alerts are not kept", () => {
  const good = { id: "a#1#1", engineId: "a", engine: "Desk", about: "clock", level: "warn", text: "x", since: 1, ended: 2 };
  const book = loadAlertBook(JSON.stringify({ acked: {}, resolved: [good, { ...good, level: 5 }, { id: "b", text: "y" }] }));
  assert.equal(book.resolved.length, 1);
  observeAlerts(book, alertList([engine({ alerts: [alert(1, "z")] })]), new Set([AID]), 1);
  assert.ok(!("standing" in JSON.parse(saveAlertBook(book))));
});

test("event cutoffs kept are checked and capped", () => {
  assert.deepEqual(readCutoffs({ a: { seq: "x", time: 1 }, b: { seq: 1, time: 2 } }), { b: { seq: 1, time: 2 } });
  assert.deepEqual(readCutoffs([1]), {});
  const many = Object.fromEntries(Array.from({ length: 100 }, (_, i) => [`e${i}`, { seq: i, time: i }]));
  const kept = readCutoffs(many);
  assert.equal(Object.keys(kept).length, CUTOFFS_KEPT);
  assert.ok("e99" in kept && !("e0" in kept), "the newest cuts are kept");
});

// --- channel labels, the second path, the metrics link (the device view's gaps closed)

import {
  ENGINE,
  ENGINE_CALLS,
  PATH_FLAGS,
  Reader,
  acknowledgeParams,
  engineKeepsAlerts,
  engineKeepsEvents,
  freeSetId,
  newSubscription,
  orphanIds,
  parseAdaptation,
  parseAddress,
  removePathPlan,
  routePlan,
  secondPathAdaptation,
  secondPathPlan,
  stringBytes,
  subscriptionsOf,
} from "../page.mjs";

test("the metrics link is the engine's MetricsURL, only when http", () => {
  const d = engineDetail([engine({ metricsUrl: "http://192.0.2.10:9100/metrics" })], "ws://192.0.2.10:65001/");
  const m = d.facts.find((f) => f.label === "Metrics");
  assert.equal(m.value, "http://192.0.2.10:9100/metrics");
  assert.equal(m.href, "http://192.0.2.10:9100/metrics");
  const odd = engineDetail([engine({ metricsUrl: "javascript:alert(1)" })], "ws://192.0.2.10:65001/");
  assert.equal(odd.facts.find((f) => f.label === "Metrics").href, undefined);
  assert.equal(ENGINE.metricsUrl.method, 12);
});

test("a second path is shown with its address and what the flags say of the two", () => {
  const set = (e, id) => ({ ...e, RedundantSetID: id });
  const path = set(
    { ...sub(5, "Stage", []), AdaptationData: secondPathAdaptation(streamAdaptation("Stage"), "Stage", "239.2.2.2", 5006) },
    7,
  );
  const p = engine({
    endpoints: [set(sub(2, "Stage", [toOutput(1, 1)]), 7), path, send(1, "Desk", [1])],
    states: [{ id: 2, fine: 3, flags: PATH_FLAGS.secondDown, name: "Stage", identity: "", lastHeard: 0, delay: 3 }],
  });
  const subs = subscriptionsOf(p);
  assert.equal(subs.length, 1, "the second path is the same subscription");
  assert.deepEqual(subs[0].second, { id: 5, destination: "239.2.2.2:5006" });
  const d = engineDetail([p], p.key);
  assert.deepEqual(d.receives[0].path2, { id: 5, destination: "239.2.2.2:5006", words: "path 2 down", problem: true });
  assert.equal(d.receives[0].inSet, true);
  // A subscription that plays nowhere is an orphan even in a set; its second path never is.
  const lonely = engine({ endpoints: [set(sub(2, "Stage", []), 7), path] });
  assert.deepEqual(orphanIds(lonely), [2]);
});

test("an address is a.b.c.d:port", () => {
  assert.deepEqual(parseAddress("239.69.1.2:5004"), { group: "239.69.1.2", port: 5004 });
  for (const bad of ["", "239.69.1.2", "239.69.1.256:5004", "239.69.1.2:0", "239.69.1.2:70000", "host:5004", "0.1.2.3:5"]) {
    assert.equal(parseAddress(bad), null, bad);
  }
});

test("a second path's description is the first's, moved to its address", () => {
  const first = Array.from(
    new TextEncoder().encode(
      "anyway-route-stream 1\nname: Stage\n\nv=0\r\no=- 1 1 IN IP4 192.0.2.9\r\ns=Stage\r\nc=IN IP4 239.1.1.1/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/48000/8\r\n",
    ),
  );
  const two = new TextDecoder().decode(Uint8Array.from(secondPathAdaptation(first, "Stage", "239.2.2.2", 5006)));
  assert.match(two, /^anyway-route-stream 1\nname: Stage\n\n/);
  assert.match(two, /c=IN IP4 239\.2\.2\.2\/32/);
  assert.match(two, /m=audio 5006 RTP\/AVP 97/);
  assert.match(two, /L24\/48000\/8/, "the format kept");
  assert.equal(parseAdaptation(Array.from(new TextEncoder().encode(two))).destination, "239.2.2.2:5006");
  // No first description: a short one at the address.
  const bare = new TextDecoder().decode(Uint8Array.from(secondPathAdaptation(streamAdaptation("Stage"), "Stage", "239.2.2.2", 5006)));
  assert.match(bare, /m=audio 5006 /);
  assert.match(bare, /c=IN IP4 239\.2\.2\.2/);
});

test("a second path is added in the subscription's set, or the subscription is made again in one", () => {
  const inSet = { ...sub(2, "Stage", [toOutput(1, 1)]), RedundantSetID: 3 };
  const p = engine({ endpoints: [inSet, send(1, "Desk", [1])] });
  const plan = secondPathPlan(p, 2, "239.2.2.2:5006");
  assert.equal(plan.remake, false);
  assert.equal(plan.ops.length, 1);
  const [ep, status] = plan.ops[0].args;
  assert.equal(plan.ops[0].method, "AddEndpoint");
  assert.equal(ep.RedundantSetID, 3);
  assert.equal(status, "Running");
  assert.equal(parseAdaptation(ep.AdaptationData).destination, "239.2.2.2:5006");
  assert.match(secondPathPlan(p, 2, "nope").error, /a\.b\.c\.d:port/);
  assert.match(secondPathPlan(p, 9, "239.2.2.2:5006").error, /gone/);
  // Not in a set: made again in a new one (label, map and on kept), the path added, the old removed.
  const plain = engine({ endpoints: [{ ...sub(2, "Stage", [toOutput(1, 1)]), UserLabel: "Mon" }, send(1, "Desk", [1])] });
  const again = secondPathPlan(plain, 2, "239.2.2.2:5006");
  assert.equal(again.remake, true);
  assert.deepEqual(
    again.ops.map((o) => o.method),
    ["AddEndpoint", "AddEndpoint", "DeleteEndpoint"],
  );
  const made = again.ops[0].args[0];
  assert.equal(made.RedundantSetID, 1);
  assert.equal(made.UserLabel, "Mon");
  assert.deepEqual(made.ChannelMap, [toOutput(1, 1)]);
  assert.equal(again.ops[1].args[0].RedundantSetID, 1);
  assert.deepEqual(again.ops[2].args, [2]);
  // A second path already there is removed by its own ID; then none is left to remove.
  const two = engine({
    endpoints: [inSet, { ...sub(5, "Stage", []), RedundantSetID: 3 }, send(1, "Desk", [1])],
  });
  assert.match(secondPathPlan(two, 2, "239.2.2.3:5006").error, /already/);
  assert.deepEqual(removePathPlan(two, 2), { ops: [{ method: "DeleteEndpoint", args: [5] }] });
  assert.match(removePathPlan(p, 2).error, /no second path/);
});

test("a new subscription gets a redundant set of its own, so a second path needs no remake", () => {
  const p = engine({ endpoints: [{ ...sub(2, "Stage", [toOutput(1, 1)]), RedundantSetID: 1 }, send(1, "Desk", [1])] });
  assert.equal(freeSetId(p), 2);
  const plan = routePlan(p, { name: "Other", channel: 1, output: 2 }, true);
  const add = plan.ops.find((o) => o.method === "AddEndpoint");
  assert.equal(add.args[0].RedundantSetID, 2);
  assert.equal(newSubscription("x", []).RedundantSetID, 0);
});

test("AcknowledgeAlert's inputs are a u64 and an OCP.1 string", () => {
  const b = acknowledgeParams(5, "Läuft");
  const r = new Reader(b);
  assert.equal(r.u64(), 5);
  assert.equal(r.string(), "Läuft");
  assert.deepEqual(Array.from(stringBytes("ab")), [0, 2, 97, 98]);
  assert.equal(new Reader(acknowledgeParams("18446744073709551615", "")).u64(), "18446744073709551615");
  assert.equal(ENGINE_CALLS.acknowledgeAlert.method, 8);
  assert.equal(ENGINE_CALLS.clearEvents.method, 10);
});

test("alerts acknowledged on the engine are every browser's; an engine without them uses the book", () => {
  const alerts = [
    { seq: 1, kind: 3, level: 2, id: 0, since: 1000, text: "silence" },
    { seq: 2, kind: 1, level: 1, id: 0, since: 2000, text: "clock unlocked" },
  ];
  const kept = engine({ alerts, acknowledgedAlerts: [{ seq: 1, text: "silence" }] });
  assert.equal(engineKeepsAlerts(kept), true);
  const list = alertList([kept]);
  const book = loadAlertBook("");
  let s = alertSections(book, list);
  assert.deepEqual(s.acknowledged.map((a) => a.seq), [1]);
  assert.deepEqual(s.standing.map((a) => a.seq), [2]);
  // Clear asks the engine for those not acknowledged yet, and keeps nothing in the book for them.
  const ask = clearAlerts(book, list);
  assert.deepEqual(ask, [{ engineKey: kept.key, seq: 2, text: "clock unlocked" }]);
  assert.equal(book.acked.size, 0);
  // Another text than the one acknowledged: standing again.
  const changed = engine({ alerts: [{ ...alerts[0], text: "silence for 10 s" }], acknowledgedAlerts: [{ seq: 1, text: "silence" }] });
  s = alertSections(book, alertList([changed]));
  assert.equal(s.standing.length, 1);
  // An engine that answers BadMethod (version 1): the book, as before.
  const old = engine({ alerts, acknowledgedAlerts: null, unsupported: ["acknowledgedAlerts", "eventsCleared"] });
  assert.equal(engineKeepsAlerts(old), false);
  const oldList = alertList([old]);
  assert.deepEqual(clearAlerts(book, oldList), []);
  assert.equal(alertSections(book, oldList).acknowledged.length, 2);
});

test("events cleared on the engine are hidden for every browser; an engine without it uses this browser's cutoff", () => {
  const ev = (seq, time) => ({ seq, time, version: 1, kind: 3, id: 0, source: null, text: `event ${seq}` });
  const kept = engine({ events: [ev(3, 3000), ev(2, 2000), ev(1, 1000)], eventsCleared: { seq: 2, time: 2000 } });
  assert.equal(engineKeepsEvents(kept), true);
  assert.deepEqual(eventList([kept]).map((e) => e.text), ["event 3"]);
  // Never cleared: all shown.
  assert.equal(eventList([engine({ events: [ev(1, 1000)], eventsCleared: { seq: 0, time: 0 } })]).length, 1);
  // clearEvents leaves an engine that keeps its own cutoff alone (it is asked instead).
  assert.deepEqual(clearEvents([kept], {}), {});
  const old = engine({ events: [ev(1, 1000)], eventsCleared: null, unsupported: ["eventsCleared"] });
  const cut = clearEvents([old], {});
  assert.deepEqual(Object.values(cut), [{ seq: 1, time: 1000 }]);
  assert.equal(eventList([old], 10, cut).length, 0);
});

// --- a virtual sound card: settable counts, missing routes, a new send

const VIRTUAL = { aid: AID, caps: 1 << 17, state: 0, uptime: 5 };

test("a hardware device's outputs and inputs are fixed; a virtual card's are set by AddPort and DeletePort", () => {
  const hw = engine();
  assert.equal(portsSettable(hw), false);
  assert.equal(engineDetail([hw], hw.key).portsSettable, false);
  assert.match(portCountPlan(hw, true, 4).error, /hardware/);
  const v = engine({ deviceInfo: VIRTUAL });
  assert.equal(portsSettable(v), true);
  assert.equal(engineDetail([v], v.key).portsSettable, true);
  // Two outputs to four: two AddPorts (the engine names them). Three inputs to one: the last two, last first.
  assert.deepEqual(portCountPlan(v, true, 4).ops, [
    { method: "AddPort", args: ["", 2] },
    { method: "AddPort", args: ["", 2] },
  ]);
  assert.deepEqual(portCountPlan(v, false, 1).ops, [
    { method: "DeletePort", args: [{ Direction: 1, Index: 3 }] },
    { method: "DeletePort", args: [{ Direction: 1, Index: 2 }] },
  ]);
  assert.deepEqual(portCountPlan(v, true, 2).ops, []);
  assert.deepEqual(portCountPlan(v, true, 0).ops.length, 2);
  assert.match(portCountPlan(v, true, 65).error, /0 to 64/);
  assert.match(portCountPlan(v, true, -1).error, /0 to 64/);
  assert.match(portCountPlan({ ...v, ports: null }, true, 3).error, /read/);
});

test("a route on an output taken away is kept, missing: said in the device view and kept through an edit", () => {
  // Stage plays channel 2 on output 3, which the card no longer has.
  const p = engine({ deviceInfo: VIRTUAL, endpoints: [sub(2, "Stage", [toOutput(1, 1), toOutput(2, 3)]), send(1, "Desk", [1, 5])] });
  const d = engineDetail([p], p.key);
  assert.equal(d.receives[0].outputs, "1 → Speakers L, 2 → Out 3 (missing)");
  assert.deepEqual(d.sends[0].inputs, [
    { index: 1, missing: false },
    { index: 5, missing: true },
  ]);
  // A route made beside it: the map given leaves output 3 out (the engine refuses a port it has
  // not), and the plan is shown once the engine's map has it back.
  const on = routePlan(p, { name: "Stage", channel: 2, output: 2 }, true);
  assert.deepEqual(on.ops, [{ method: "SetEndpointChannelMap", args: [2, [toOutput(1, 1), toOutput(2, 2)]], kept: [toOutput(2, 3)] }]);
  const after = [sub(2, "Stage", [toOutput(1, 1), toOutput(2, 2), toOutput(2, 3)])];
  assert.equal(planShown(after, on.ops, new Set([2])), true);
  assert.equal(planShown([sub(2, "Stage", [toOutput(1, 1), toOutput(2, 2)])], on.ops, new Set([2])), false);
  // The last route it plays turned off: the subscription stays, for the route kept.
  const off = routePlan(p, { name: "Stage", channel: 1, output: 1 }, false);
  assert.deepEqual(off.ops, [{ method: "SetEndpointChannelMap", args: [2, []], kept: [toOutput(2, 3)] }]);
});

test("a new send carries the inputs picked, by AddEndpoint with direction Output", () => {
  const p = engine();
  const plan = newSendPlan(p, "Desk B", [2, 3]);
  assert.equal(plan.ops.length, 1);
  const [e, status] = plan.ops[0].args;
  assert.equal(plan.ops[0].method, "AddEndpoint");
  assert.equal(status, "Running");
  assert.equal(e.Direction, 2);
  assert.equal(e.UserLabel, "Desk B");
  assert.deepEqual(e.ChannelMap, [fromInput(1, 2), fromInput(2, 3)]);
  assert.equal(planShown([...p.endpoints, send(7, "Desk B", [2, 3])], plan.ops, new Set([1, 2])), true);
  assert.equal(planShown(p.endpoints, plan.ops, new Set([1, 2])), false);
  assert.match(newSendPlan(p, "Desk", [1]).error, /another send/);
  assert.match(newSendPlan(p, "", [1]).error, /empty/);
  assert.match(newSendPlan(p, "X", []).error, /1 to 8/);
  assert.match(newSendPlan(p, "X", [1, 2, 3, 1, 2, 3, 1, 2, 3]).error, /1 to 8/);
  assert.match(newSendPlan(p, "X", [9]).error, /no such input/);
  assert.match(newSendPlan(engine({ ports: [out(1)] }), "X", [1]).error, /no inputs/);
});

test("a send or subscription with a channel on a port taken away: an edit that would be refused is said, not sent", () => {
  // Desk's channel 2 takes input 5, which the card no longer has (the engine refuses a map naming it).
  const p = engine({ deviceInfo: VIRTUAL, endpoints: [sub(2, "Stage", [toOutput(1, 1), toOutput(2, 3)]), send(1, "Desk", [1, 5])] });
  assert.match(pickPlan(p, 1, 1, 2).error, /channel 2 takes an input the card no longer has: give it back first, or pick that channel again/);
  // That channel itself can be picked again: the map given then names inputs it has.
  assert.deepEqual(pickPlan(p, 1, 2, 3).ops, [{ method: "SetEndpointChannelMap", args: [1, [fromInput(1, 1), fromInput(2, 3)]] }]);
  // Fewer channels that drop it: fine; more, keeping it: said.
  assert.deepEqual(sendChannelsPlan(p, 1, 1).ops, [{ method: "SetEndpointChannelMap", args: [1, [fromInput(1, 1)]] }]);
  assert.match(sendChannelsPlan(p, 1, 3).error, /channel 2 takes an input/);
  // Two gone: neither can be picked alone.
  const two = engine({ deviceInfo: VIRTUAL, endpoints: [send(1, "Desk", [7, 5])] });
  assert.equal(pickPlan(two, 1, 1, 2).error, "channel 2 takes an input the card no longer has: give it back first");
  // A subscription in no set, made again for a second path, would lose its route on output 3.
  assert.match(secondPathPlan(p, 2, "239.69.250.1:5004").error, /no longer has/);
});
