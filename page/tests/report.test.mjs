// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screen "Report" (page/report.mjs), without a browser: node --test page/tests

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { stringBytes } from "../page.mjs";
import { askReport, makeFile, numbering, readReport, reportScreen } from "../report.mjs";

/** GetReport's answer, as the engine writes it. */
function answer(text, codes = [], cut = 0, format = 1) {
  const utf8 = Buffer.from(text);
  const head = Buffer.alloc(6);
  head[0] = format;
  head[1] = cut;
  head.writeUInt32BE(utf8.length, 2);
  return Uint8Array.from(Buffer.concat([head, utf8, Buffer.from([codes.length >> 8, codes.length & 255]), ...codes.flat().map((s) => Buffer.from(stringBytes(s)))]));
}

test("an engine's answer is read, letters of more than one byte too", () => {
  const codes = [["name-1", "舞台 Ж 🎚"], ["addr-1", "192.0.2.1"]];
  assert.deepEqual(readReport(answer("é name-1\n", codes, 1)), { format: 1, cut: true, text: "é name-1\n", codes });
  assert.throws(() => readReport(answer("", [], 0, 2)), /format 2, newer/);
  assert.throws(() => readReport(answer("abc").subarray(0, 7)));
});

test("one device has one code in all parts, and what an engine kept to itself has one of its own", () => {
  const n = numbering();
  const a = { text: "name-1 hears name-2 at addr-1, 00-1D-C1-id-1, person-1, group-1", codes: [["name-1", "FOH"], ["name-2", "Stage"], ["addr-1", "192.0.2.2"], ["id-1", "x"]] };
  const b = { text: "name-1 hears name-10 and name-2; person-1 person-1 card-3", codes: [["name-1", "Stage"], ["name-10", "FOH"]] };
  assert.equal(n.part(a), "name-1 hears name-2 at addr-1, 00-1D-C1-id-1, person-1, group-1");
  assert.equal(n.part(b), "name-2 hears name-1 and name-3; person-2 person-2 card-1");
  assert.deepEqual(n.given().slice(0, 2), [["name-1", "FOH"], ["name-2", "Stage"]]);
});

test("the file names every engine by its code, and why one gave no report", () => {
  const report = { cut: true, text: "engine name-1\n", codes: [["name-1", "Stage"]] };
  const f = makeFile([{ name: "FOH", host: "192.0.2.1", why: "does not answer" }, { name: "Stage", host: "192.0.2.2", asked: 0, answered: 50, report }], 1000);
  assert.match(f.head, /^Anyway Route report of 1 engine of 2, format 1\nmade: 1970-01-01T00:00:01.000Z/);
  assert.match(f.head, /\nname-1 at addr-1: no report: does not answer\nname-2 at addr-2: 1 KB, older log entries left out, asked 1970-01-01T00:00:00.000Z, answered 1970-01-01T00:00:00.050Z\n$/);
  assert.deepEqual(f.parts, [{ title: "Stage · 1 KB", text: "\n######## name-2 at addr-2\nengine name-2\n" }]);
  assert.match(f.list, /^Never send this file[^]*\nname-1 {2}FOH\n/);
  for (const secret of ["FOH", "Stage", "192.0.2"]) assert.ok(!(f.head + f.parts[0].text).includes(secret), secret);
});

test("an engine that makes its report is asked again; one that refuses is not", async () => {
  let t = 0;
  // The timer of the whole wait never rings here.
  const time = {
    now: () => t,
    after: (ms, f) => {
      if (ms === 400) queueMicrotask(() => ((t += ms), f()));
      return () => {};
    },
  };
  let asked = 0;
  const r = await askReport(() => (++asked < 4 ? Promise.reject(new Error("the device answered ProcessingFailed")) : Promise.resolve(answer("x"))), time);
  assert.deepEqual([r.text, asked], ["x", 4]);
  asked = 0;
  await assert.rejects(askReport(() => (++asked, Promise.reject(new Error("the device answered NotImplemented"))), time), /NotImplemented/);
  assert.equal(asked, 1);
  await assert.rejects(askReport(() => Promise.reject(new Error("the device answered ProcessingFailed")), time), /ProcessingFailed/);
  assert.ok(t > 20_000);
});

test("one press asks all engines that are ticked, and names those that gave none", async () => {
  const peer = (n, raw, more = {}) => [`ws://192.0.2.${n}:1/`, { key: `ws://192.0.2.${n}:1/`, identity: { name: `E${n}` }, reachable: true, device: 9, raw, ...more }];
  const old = () => Promise.reject(new Error("the device answered BadMethod"));
  const peers = new Map([peer(1, async () => answer("one")), peer(2, old), peer(3, old, { reachable: false }), peer(4, old, { isAnyway: false })]);
  const network = { peers, peer: (k) => peers.get(k), goneDevices: () => [{ name: "Left" }] };
  const el = (tag, cls, words) => ({ tag, cls, words, append() {}, addEventListener() {} });
  const s = reportScreen({ el, network, refusalText: String, queueDraw() {} });
  s.open();
  assert.deepEqual(s.data("").engines.map((e) => [e.name, e.on, e.why]), [["E1", true, ""], ["E2", true, ""], ["E3", true, "does not answer"]]);
  const presses = {};
  const parts = { steps() {}, out: [], tools() {}, button: (words, f) => (presses[words] = f) };
  s.nodes(s.data(""), parts);
  await presses["Make report"]();
  assert.ok(s.data("").made > 0);
  const rows = [];
  s.nodes(s.data(""), { ...parts, steps: (h, r) => rows.push(h, ...r.map((x) => x.slice(1))) });
  assert.deepEqual(rows, ["No report from", ["E2", "192.0.2.2 · its version gives no report; needs an update"], ["E3", "192.0.2.3 · does not answer"], ["Left", "does not answer"]]);
});

test("the file is the one the apps' shared core makes of the same parts", () => {
  const golden = JSON.parse(readFileSync(new URL("report-golden.json", import.meta.url), "utf8"));
  assert.deepEqual(makeFile(golden.answers, golden.made), golden.expected);
});
