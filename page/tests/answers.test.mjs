// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The module's reading of the device core's answers (tools/anyway-route-page/src/answers.rs) held
// against the page's own readers that it replaced (old-readers.mjs): on answers recorded from
// two running engines (answers.json: 2026-12-25, among 30 simulated devices), on random ones, and on both cut short or
// damaged (outputGroups and danteBlocks are written by hand). node --test page/tests/   ANSWERS=<n>: how many random answers of each member.
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

import { DEVICE, ENGINE, decodeAnswer, decodePropertyChanged } from "../page.mjs";
import { READERS, decodeAnswer as oldDecode, readPage } from "./old-readers.mjs";

const MEMBERS = { ...DEVICE, ...ENGINE };
const COUNT = Number(process.env.ANSWERS) || 400;

let x = 20261226;
const roll = (n) => {
  x ^= x << 13;
  x >>>= 0;
  x ^= x >>> 17;
  x ^= x << 5;
  x >>>= 0;
  return x % n;
};
const one = (l) => l[roll(l.length)];
const bytes = (n) => Array.from({ length: n }, () => roll(256));
const utf8 = (s) => [...new TextEncoder().encode(s)];
const CHARS = ["a", "Z", "0", " ", '"', "\\", "/", "\n", "\t", "\u0000", "\u001f", "\u007f", "é", "ß", " ", "﻿", "�", "語", "🎛", "\u{10ffff}", "NaN", "null"];
// Each kind of value, its ends and its odd ones first.
const KIND = {
  b: () => one([[0], [1], [2], [255], bytes(1)]),
  h: () => one([[0, 0], [255, 255], bytes(2)]),
  w: () => one([[0, 0, 0, 0], [255, 255, 255, 255], [0x80, 0, 0, 0], bytes(4)]),
  // 0, 2^53 - 1, 2^53, 2^53 + 1, -2^53, the largest and the smallest i64, -1.
  q: () => one(["0000000000000000", "001fffffffffffff", "0020000000000000", "0020000000000001", "ffe0000000000000", "7fffffffffffffff", "8000000000000000", "ffffffffffffffff", "0000018c00000000"].map((h) => h.match(/../g).map((b) => parseInt(b, 16))).concat([bytes(8), [0, 0, 0, ...bytes(5)]])),
  // NaN (two of them), the infinities, both zeros, the smallest, the largest, 0.1, any.
  f: () => one([[0x7f, 0xc0, 0, 0], [0xff, 0x80, 0, 1], [0x7f, 0x80, 0, 0], [0xff, 0x80, 0, 0], [0, 0, 0, 0], [0x80, 0, 0, 0], [0, 0, 0, 1], [0x7f, 0x7f, 0xff, 0xff], [0x3d, 0xcc, 0xcc, 0xcd], bytes(4)]),
  s: () => {
    const t = Array.from({ length: one([0, 1, 3, 12]) }, () => one(CHARS)).join("");
    const n = Array.from(t).length;
    return [n >> 8, n & 255, ...utf8(t)];
  },
  a: () => one([Array(16).fill(0), bytes(16)]),
  t: () => [one([0, 0, 0, 1]), ...one([KIND.q(), [0, 0, 0, 0, 0, 0, 0, one([0, 36, 37, 38])], [0, 0, 0, 0, 0x65, ...bytes(3)]]), ...KIND.w(), one([0, 1, 2, 3])],
};
// Each member's values in order; a list in brackets, and one within another.
const SHAPE = {
  deviceInfo: "hawwwwqthhhh",
  states: "[wbhssqf]",
  sendStates: "[wbhsssq]",
  deviceStates: "[hs]",
  latencies: "[wbw]",
  clock: "bbbhsbbbhsbbbbhqqhbbbb",
  history: "[qtwsbssbs]",
  access: "bbsb",
  streamsSeen: "[ssqsshswwb]",
  devicesFound: "[sssaw]",
  webUrl: "s",
  alerts: "[qbbwts]",
  health: "hqqqqqq[wbhqqqqfq]",
  clockHistory: "[tbbhqqqs]",
  events: "[qtbhwbssbss]",
  acknowledgedAlerts: "[qs]",
  eventsCleared: "qt",
  outputGroups: "[hhbssbss]",
  danteBlocks: "a[asbbbhhh]hww[ahssh[sssqhbsh]haaqbhs]s",
  metricsUrl: "s",
};
function made(shape) {
  const out = [];
  for (let i = 0; i < shape.length; i++) {
    if (shape[i] !== "[") {
      out.push(...KIND[shape[i]]());
      continue;
    }
    let end = i;
    for (let open = 1; open > 0; ) open += { "[": 1, "]": -1 }[shape[++end]] ?? 0;
    const n = one([0, 1, 2, 5]);
    out.push(0, n);
    for (let k = 0; k < n; k++) out.push(...made(shape.slice(i + 1, end)));
    i = end;
  }
  return out;
}

const read = (f) => {
  try {
    return { value: f() };
  } catch {
    return "refused";
  }
};
const old = (key, b) => read(() => oldDecode(b, MEMBERS[key].paged ? readPage(READERS[key]) : READERS[key]));
const now = (key, b) => read(() => decodeAnswer(b, key, MEMBERS[key].paged));
/** Both read `b` alike; whether they could. */
function same(key, b) {
  const [was, is] = [old(key, b), now(key, b)];
  assert.deepStrictEqual(is, was, `${key}: ${Buffer.from(b).toString("hex")}`);
  return is !== "refused";
}

test("every member the page reads has a reader, then and now", () => {
  assert.deepEqual(Object.keys(MEMBERS).sort(), Object.keys(READERS).sort());
  assert.deepEqual(Object.keys(MEMBERS).sort(), Object.keys(SHAPE).sort());
  assert.throws(() => decodeAnswer([0, 0], "no such member"));
});

test("recorded answers are read as before, whole and cut short anywhere", async () => {
  const recorded = JSON.parse(await readFile(new URL("answers.json", import.meta.url), "utf8"));
  assert.deepEqual(Object.keys(recorded).sort(), Object.keys(MEMBERS).sort());
  for (const [key, list] of Object.entries(recorded)) {
    for (const hex of list) {
      const b = Uint8Array.from(Buffer.from(hex, "hex"));
      assert.ok(same(key, b), key);
      assert.ok(same(key, [...b, 1, 2, 3]), "what follows is left alone");
      for (let n = 0; n < b.length; n++) same(key, b.subarray(0, n));
    }
  }
});

test("random answers are read as before, whole, cut short, and damaged", () => {
  for (const key of Object.keys(MEMBERS)) {
    let whole = 0;
    for (let i = 0; i < COUNT; i++) {
      const b = made(SHAPE[key]);
      if (MEMBERS[key].paged) b.unshift(...KIND.w(), ...KIND.w());
      assert.ok(same(key, i % 2 ? b : Uint8Array.from(b)), key);
      whole += 1;
      same(key, b.slice(0, roll(b.length)));
      if (b.length) b[roll(b.length)] = roll(256);
      same(key, b);
    }
    assert.equal(whole, COUNT);
  }
});

test("a property raised is read as before", () => {
  for (const table of [DEVICE, ENGINE]) {
    for (const [key, m] of Object.entries(table)) {
      if (!m.property) continue;
      for (let i = 0; i < 40; i++) {
        const generation = m.paged || m.generation;
        const b = generation ? KIND.w() : made(SHAPE[key]);
        const value = generation ? new DataView(Uint8Array.from(b).buffer).getUint32(0) : READERS[key] && oldDecode(b, READERS[key]);
        const data = [...m.property.split(".").flatMap((n) => [0, Number(n)]), ...b, 1];
        const d = decodePropertyChanged(i % 2 ? data : Uint8Array.from(data), table);
        assert.deepStrictEqual(d, { id: m.property, key, value });
      }
    }
    assert.deepEqual(decodePropertyChanged([0, 9, 0, 9], table), { id: "9.9", key: null, value: null });
    assert.throws(() => decodePropertyChanged([0, 3, 0], table));
    assert.throws(() => decodePropertyChanged(undefined, table));
  }
});
