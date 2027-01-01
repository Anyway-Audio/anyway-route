// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screen "Join two networks" (page/networks.mjs), without a browser: node --test page/tests

import assert from "node:assert/strict";
import { test } from "node:test";
import { inputBytes } from "../page.mjs";
import { networksScreen, readFacts } from "../networks.mjs";

const bytes = (s) => Uint8Array.from([s.length >> 8, s.length & 255, ...Buffer.from(s)]);
const CLOCK = "02-00-00-FF-FE-AA-BB-CC";
const tick = () => new Promise((done) => setTimeout(done, 0));

function aScreen(answers) {
  const orders = [];
  const peer = {
    key: "ws://192.0.2.1:65001/",
    identity: { name: "Rack Pi" },
    reachable: true,
    clock: { known: 4, own: { identity: CLOCK } },
    findRole: (r) => ({ "Networks Order": 7, Networks: 8 })[r] ?? null,
    raw(ono, level, method, count, input) {
      if (ono === 7) {
        assert.deepEqual([level, method, count], [5, 2, 1]);
        orders.push(readFacts(input));
        return Promise.resolve(new Uint8Array(0));
      }
      assert.deepEqual([ono, level, method, count], [8, 5, 1, 0]);
      return Promise.resolve(bytes(JSON.stringify(answers(orders.at(-1)))));
    },
  };
  const peers = new Map([[peer.key, peer], ["old", { key: "ws://192.0.2.9/", reachable: true, findRole: () => null }]]);
  const screen = networksScreen({ el() {}, network: { peers, homeKey: peer.key }, inputBytes, refusalText: String, queueDraw() {} });
  return { screen, orders };
}

test("nothing known yet is no fault", () => {
  assert.deepEqual(readFacts(bytes("")), {});
  assert.deepEqual(readFacts(new Uint8Array(0)), {});
});

test("the ports are asked for, and clocks have the names of the engines that they are", async () => {
  const { screen, orders } = aScreen((o) => ({ said: { n: o.n, ok: true, text: "" }, look: { home: "", other: "Theatre", make_primary: CLOCK, why: `Clock ${CLOCK}` }, streams: [] }));
  screen.open();
  assert.deepEqual(orders.map((o) => o.do), ["ports"]);
  screen.data("");
  await tick();
  const d = screen.data("");
  assert.deepEqual(d.engines, [{ key: "ws://192.0.2.1:65001/", name: "Rack Pi" }]);
  assert.equal(d.facts.look.why, "Clock Rack Pi");
  assert.deepEqual(d.primary, { key: "ws://192.0.2.1:65001/", name: "Rack Pi" });
  assert.equal(d.busy, false);
});

test("a refused order says why", async () => {
  const { screen } = aScreen((o) => ({ said: { n: o.n, ok: false, text: "no such port" } }));
  screen.open();
  screen.data("");
  await tick();
  assert.equal(screen.data("").error, "No such port");
});

