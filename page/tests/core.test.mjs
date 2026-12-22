// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { glue } from "./core.mjs";
import { peerSnapshot } from "../page.mjs";

test("the page's module holds the core", () => {
  assert.equal(glue.displayName("  "), "(no name)");
  assert.equal(JSON.parse(glue.locationParse("FOH Booth/Rack B")).shown, "FOH Booth / Rack B");
  const v = new glue.RouteView("[]", "{}");
  assert.deepEqual(JSON.parse(v.matrix()).routes, {});
  v.free();
});

test("a peer's snapshot is what the core reads of it, a member not there left out", () => {
  const p = {
    key: "ws://192.0.2.10:8080/",
    reachable: true,
    isAnyway: false,
    identity: { name: "", model: "Amp" },
    ports: null,
    endpoints: undefined,
    counterReads: [{ at: 2000, entries: [] }],
  };
  assert.deepEqual(peerSnapshot(p), {
    id: "ws://192.0.2.10:8080/",
    reachable: true,
    engine: false,
    name: "Amp",
    ports: null,
    counterReads: [{ at: 2000, entries: [] }],
    identity: { model: "Amp", version: "" },
    acknowledgedAlerts: null,
  });
  assert.equal(peerSnapshot({ key: "k", isAnyway: true, identity: { name: "", model: "Amp" } }).name, "");
  // The core reads the snapshot as the page wrote it.
  const d = JSON.parse(glue.portsOf(JSON.stringify(peerSnapshot({ key: "k", reachable: true, isAnyway: true, ports: [] }))));
  assert.deepEqual(d, { outputs: [], inputs: [] });
});

test("the core lists the alerts and opens a device page from the page's snapshots", () => {
  const p = {
    key: "ws://192.0.2.10:65001/",
    reachable: true,
    isAnyway: true,
    identity: { name: "Amp rack", model: "Anyway Route engine", version: "0.1.0" },
    deviceInfo: { aid: "0123456789abcdef0123456789abcdef", caps: 0, state: 0, uptime: 250 },
    ports: [],
    endpoints: [],
    alerts: [{ seq: 5, kind: 3, level: 1, id: 0, since: 1000, text: "clock" }],
    acknowledgedAlerts: [{ seq: 5, text: "clock" }],
    unsupported: [],
    access: { role: 1, kind: 2, name: "", locked: false },
    webUrl: "http://192.0.2.10:8080/",
    operational: "NormalOperation",
  };
  const v = new glue.RouteView(JSON.stringify([peerSnapshot(p)]), "{}");
  const [a] = JSON.parse(v.alerts("{}"));
  assert.equal(a.acked, true);
  assert.equal(a.id, "0123456789abcdef0123456789abcdef#5#1000");
  const d = JSON.parse(v.devicePage(p.key));
  assert.equal(d.why, "viewer");
  assert.deepEqual(
    d.facts.filter((f) => ["Version", "Uptime", "State", "Access", "Page"].includes(f.label)).map((f) => f.value),
    ["0.1.0", "http://192.0.2.10:8080/", "4 min 10 s", "Normal", "Viewer"],
  );
  assert.equal(v.devicePage("ws://elsewhere/"), "null");
  // An engine that does not keep its alerts: the book's, never acked by the engine.
  const old = new glue.RouteView(JSON.stringify([peerSnapshot({ ...p, unsupported: ["acknowledgedAlerts"] })]), "{}");
  assert.equal(JSON.parse(old.alerts("{}"))[0].engineKeeps, false);
  v.free();
  old.free();
});

test("the core gives the device page's clock and history and the Clocks tab from the page's snapshots", () => {
  const p = {
    key: "ws://192.0.2.11:65001/",
    reachable: true,
    isAnyway: true,
    hasEngine: true,
    identity: { name: "Stagebox A", model: "Anyway Route engine", version: "0.1.0" },
    ports: [],
    endpoints: [],
    clock: {
      domain: 0,
      role: 1,
      locked: true,
      known: 12,
      leader: { identity: "", priority1: 0, clockClass: 0, accuracy: 0, variance: 0 },
      own: { identity: "02-00-00-FF-FE-00-00-01", priority1: 2, priority2: 128, clockClass: 248, accuracy: 0xfe, variance: 0xffff },
      offsetNs: 0,
      jitterNs: 0,
      steadiness: 0,
      timestamping: 0,
      settings: { priority1: 2, priority2: 128, neverLead: true },
    },
    health: { known: 1, pathDelayNs: 31000, offsetMinNs: 0, offsetMaxNs: 0, jitterMinNs: 0, jitterMaxNs: 0, leaderChanges: 1, links: [] },
    history: [{ seq: 4, time: 9000, id: 0, line: "engine started", source: { kind: 0, principal: "", name: "", via: 0, peer: "" } }],
    clockHistory: [{ time: 1000, role: 1, locked: true, known: 2, offsetNs: 0, pathDelayNs: 12000, jitterNs: 0, leader: "" }],
    unsupported: new Set(),
  };
  const v = new glue.RouteView(JSON.stringify([peerSnapshot(p)]), "{}");
  const d = JSON.parse(v.devicePage(p.key));
  assert.equal(d.clock.role, "backup");
  assert.equal(d.clock.settable, true);
  const rows = Object.fromEntries(d.clock.rows.map((r) => [r.label, r.value]));
  assert.equal(rows.Clock, "leading: it serves as a PTP master, domain 0");
  assert.equal(rows["Never lead"], "yes");
  assert.equal(rows["Path delay"], "31.0 µs");
  assert.equal(rows["Path delay, last 1 s"], "12.0 µs to 12.0 µs");
  assert.deepEqual(d.history, [{ seq: 4, time: 9000, about: "engine", text: "engine started", who: "the device" }]);
  const [c] = JSON.parse(v.clocks("{}")).items;
  assert.deepEqual([c.key, c.name, c.settable, c.role], [p.key, "Stagebox A", true, "backup"]);
  assert.deepEqual(c.summary, { state: "Leader", offset: "—", rank: "1/1", warning: "", alarm: false, title: "" });
  assert.equal(c.rows.find((r) => r.label === "Role").value, "pinned backup");
  // A member it does not have, from the Peer's Set: not reported.
  const old = new glue.RouteView(JSON.stringify([peerSnapshot({ ...p, unsupported: new Set(["clock"]) })]), "{}");
  assert.equal(JSON.parse(old.clocks("{}")).items[0].rows[0].value, "unknown (not reported by this device)");
  v.free();
  old.free();
});

test("a live Peer's snapshot reads its unsupported members from a Set, as a snapshot's from an array", () => {
  // A Peer keeps `unsupported` as a Set (Peer.snapshot() gives an array): both forms decide alike.
  const live = (unsupported) => ({ key: "k", reachable: true, isAnyway: true, acknowledgedAlerts: [{ seq: 1, text: "x" }], unsupported });
  assert.deepEqual(peerSnapshot(live(new Set(["clock"]))).acknowledgedAlerts, [{ seq: 1, text: "x" }]);
  assert.equal(peerSnapshot(live(new Set(["acknowledgedAlerts"]))).acknowledgedAlerts, null);
  assert.deepEqual(peerSnapshot(live(["clock"])).acknowledgedAlerts, [{ seq: 1, text: "x" }]);
  assert.equal(peerSnapshot(live(["acknowledgedAlerts"])).acknowledgedAlerts, null);
  assert.equal(peerSnapshot(live(undefined)).acknowledgedAlerts.length, 1);
});

test("the core answers the lock's default, and the location the user typed", () => {
  assert.equal(glue.lockDefault("phone"), "locked");
  assert.equal(glue.lockDefault("desktop"), "unlocked");
  const engine = (id, name, role) => ({ id, reachable: true, engine: true, name, role });
  const peers = JSON.stringify([
    engine("c", "Console", "FOH Booth / Rack B"),
    engine("l", "Laptop", "FOH Booth"),
    engine("n", "New"),
  ]);
  assert.equal(JSON.parse(glue.locationQuestion(peers, "n", "FohBooth")).ask, "Use FOH Booth?");
  assert.equal(glue.locationQuestion(peers, "n", "FOH Booth"), "null");
  assert.deepEqual(JSON.parse(glue.locationSuggest(peers, "n", "Fo")).map((s) => s.inUse), ["2 devices", "1 device"]);
});
