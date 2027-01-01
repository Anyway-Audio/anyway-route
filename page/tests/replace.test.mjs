// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screen "Replace a computer" (page/replace.mjs), without a browser: node --test page/tests

import assert from "node:assert/strict";
import { test } from "node:test";
import { inputBytes } from "../page.mjs";
import { counts, placeBytes, placeState, readSystem, replaceScreen } from "../replace.mjs";

const ID = "000102030405060708090a0b0c0d0e0f";
const system = (more = {}) => JSON.stringify({ format: 1, by: "FOH", made: 5, devices: [{ id: ID, name: "Stage", patch: "a\n[[send]]\n[[subscription]]\n[[subscription]]\n" }], ...more });

test("a place is written as the engine reads it", () => {
  const b = placeBytes(inputBytes, { id: ID, number: 7, version: "1", patch: "pé", labels: "" }, 2 ** 40);
  const hex = Buffer.from(b).toString("hex");
  assert.equal(hex, `01${ID}0000000000000007000131${"00000003"}70c3a9${"00000000"}0000010000000000`);
});

test("a place's state is read", () => {
  const b = Uint8Array.from([...Buffer.from(ID, "hex"), 0, 0, 0, 0, 0, 0, 1, 0, 3, 0, 2, 0x61, 0x62]);
  assert.deepEqual(placeState(b), { id: ID, number: 256, state: 3, other: "ab" });
});

test("a system file is read, and another file is refused with the reason", () => {
  const s = readSystem(system());
  assert.deepEqual([s.sets, s.missing, s.lines], [[], [], ""]);
  assert.deepEqual(counts(s.devices[0].patch), { sends: 1, streams: 2 });
  for (const bad of ["", "{}", "[]", "null", '{"format":1}', system({ devices: [{ id: "x" }] })]) assert.throws(() => readSystem(bad), /^Error: not a system file$/, bad);
  assert.throws(() => readSystem('{"format":2}'), /format 2, newer/);
});

test("only a computer that is off is offered as broken, and only one not in use as new", async () => {
  const state = (id, n) => Uint8Array.from([...Buffer.from(id, "hex"), 0, 0, 0, 0, 0, 0, 0, 1, n, 0, 0]);
  const peer = (key, name, answer, used = 0) => ({ key, identity: { name }, reachable: true, routes: 1, used, askRoutes: () => (answer ? Promise.resolve(answer) : Promise.reject(new Error("NotImplemented"))) });
  const other = (n) => n.toString(16).padStart(32, "0");
  const peers = new Map(
    [peer("ws://192.0.2.1/", "Spare", state(other(1), 1)), peer("ws://192.0.2.2/", "Busy", state(other(2), 1), 2), peer("ws://192.0.2.3/", "Old", null), peer("ws://192.0.2.4/", "Mon (replaced)", state(other(4), 3))].map((p) => [p.key, p]),
  );
  const screen = replaceScreen({ network: { peers, peer: (k) => peers.get(k) }, inputBytes, queueDraw() {}, refusalText: String, used: (p) => p.used });
  const devices = [{ id: other(2), name: "Busy", patch: "" }, { id: ID, name: "Stage", patch: "" }];
  await screen.take("x.anyway", system({ devices }));
  screen.data("");
  await new Promise((r) => setTimeout(r, 20));
  const v = screen.data("");
  assert.deepEqual(v.broken.map((d) => [d.name, d.on]), [["Busy", true], ["Stage", false]]);
  assert.equal(v.old, ID);
  assert.deepEqual(v.fresh.map((p) => [p.name, p.why]), [["Spare", ""], ["Busy", "in use"], ["Old", "needs an update"]]);
  assert.deepEqual(v.silent.map((p) => p.name), ["Mon (replaced)"]);
  await screen.take("y.txt", "hello");
  assert.equal(screen.data("").error, "y.txt: not a system file");
  assert.equal(screen.data("").broken.length, 2, "what was loaded before stays");
});
