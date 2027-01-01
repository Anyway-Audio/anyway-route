// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screen "Join two networks" (page/networks.mjs), without a browser: node --test page/tests

import assert from "node:assert/strict";
import { test } from "node:test";
import { inputBytes } from "../page.mjs";
import { joinedRows, joinedTrace, networksScreen, readFacts } from "../networks.mjs";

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


const S = "\u0001";
const group = (name, destination) => ({ key: `${name}\u0000${destination}`, name, destination, channels: [{ key: `s${S}${name}\u0000${destination}${S}1`, n: 1 }] });
const [MIX, MIC] = [group("Mix", "239.69.1.1:5004"), group("Mic 1 (Theatre)", "239.69.1.2:5004")];
const RACK = "\u0002host\u0001192.0.2.11";
const JOIN = {
  computer: "Rack Pi",
  join: { home: "Arena", other: "Theatre", devices: 3, leader: "Booth", accuracy: "within 1 ms", fault: null },
  crossings: [{ name: "Mic 1 (Theatre)", group: "239.69.1.2:5004", stream: "Mic 1", first: 1, channels: 1, device: "Choir desk", from: "198.51.100.21", text: "Playing, 8 ms later", bad: false }],
};
const VIEW = {
  sends: [{ key: "booth", groups: [MIX] }, { key: RACK, groups: [MIC] }],
  receives: [{ key: "booth", blocks: [] }, { key: "rack", blocks: [] }],
};
const rowsOfCore = () =>
  VIEW.sends.flatMap((d) => [
    { type: "location", key: `r:at ${d.key}`, name: d.key, fold: null },
    { type: "device", key: `r:${d.key}`, device: d.key, name: d.key, fold: null },
    ...d.groups.flatMap((g) => [
      { type: "group", key: `r:${d.key}${S}${g.key}`, device: d.key, group: g, fold: null },
      { type: "channel", key: g.channels[0].key, device: d.key, group: g, ch: g.channels[0] },
    ]),
  ]);
const said = (rows) => rows.map((r) => [r.type, r.name ?? r.group.name, r.note ?? r.group?.late ?? ""].join("|"));

test("what came over stands under the other network and its own device", () => {
  const rows = joinedRows(VIEW, rowsOfCore(), new Set(), null, [JOIN]);
  assert.deepEqual(said(rows), [
    "location|Arena|2 devices",
    "location|booth|",
    "device|booth|",
    "group|Mix|",
    "channel|Mix|",
    "location|Theatre|3 devices · time from Booth, within 1 ms",
    "device|Choir desk|",
    "group|Mic 1|+8 ms",
    "channel|Mic 1|+8 ms",
    "device|2 other devices|streams",
  ]);
  // The row is the stream's own: its crosspoints are those at home.
  assert.equal(rows[8].key, MIC.channels[0].key);
  assert.equal(new Set(rows.map((r) => r.key)).size, rows.length);
});

test("a folded network stands for its channels, and a focus leaves out what it does not show", () => {
  const folded = joinedRows(VIEW, rowsOfCore(), new Set(["r:net:Theatre"]), null, [JOIN]);
  assert.deepEqual(folded.at(-1).fold, MIC.channels);
  const focused = joinedRows(VIEW, rowsOfCore().slice(0, 4), new Set(), [{ type: "group", device: "booth", group: MIX.key }], [JOIN]);
  assert.deepEqual(said(focused).slice(-1), ["location|Theatre|3 devices · time from Booth, within 1 ms"]);
});

test("a broken join says so at the network's name", () => {
  const since = new Date(2027, 0, 1, 14, 3).getTime();
  const broken = { ...JOIN, join: { ...JOIN.join, fault: { kind: "cable", text: "no cable", since_ms: since } } };
  const row = joinedRows(VIEW, rowsOfCore(), new Set(), null, [broken]).find((r) => r.name === "Theatre");
  assert.ok(row.bad && /^no cable since .*03/.test(row.note), row.note);
});

test("a trace has the step between the networks, and only where the stream came over", () => {
  const trace = (g) => ({ rows: [g.channels[0].key], sections: [{ steps: [{ kind: "Send", what: [{ words: "192.0.2.11" }, { words: " · channel 1" }], lines: [] }, { kind: "Receive", what: [], lines: [] }] }] });
  const [send, over, receive] = joinedTrace(trace(MIC), [JOIN]).sections[0].steps;
  assert.equal(send.what.map((w) => w.words).join(""), "Choir desk · channel 1");
  assert.deepEqual([over.kind, over.what[0].words, over.lines[0].parts[0].words], ["Over", "Rack Pi · Theatre to Arena", "+8 ms"]);
  assert.equal(receive.kind, "Receive");
  assert.deepEqual(joinedTrace(trace(MIX), [JOIN]), trace(MIX));
});
