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
  });
  assert.equal(peerSnapshot({ key: "k", isAnyway: true, identity: { name: "", model: "Amp" } }).name, "");
  // The core reads the snapshot as the page wrote it.
  const d = JSON.parse(glue.portsOf(JSON.stringify(peerSnapshot({ key: "k", reachable: true, isAnyway: true, ports: [] }))));
  assert.deepEqual(d, { outputs: [], inputs: [] });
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
