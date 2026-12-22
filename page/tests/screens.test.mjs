// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screens by width, the lock's word and the tabs: node --test page/tests/
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";

import { byData, lockAfterResize, lockKey, nearestCell, readFocus, readLock, screenOf, tabOf } from "../page.mjs";

test("the screen is told by width at 700 and 1200 px", () => {
  assert.deepEqual([390, 699, 700, 1199, 1200].map(screenOf), ["phone", "phone", "narrow", "narrow", "desktop"]);
});

test("readLock keeps a stored word and otherwise opens the phone locked, the rest unlocked", () => {
  assert.equal(readLock("unlocked", "phone"), "unlocked");
  assert.equal(readLock(null, "phone"), "locked");
  assert.equal(readLock("yes", "desktop"), "unlocked");
  assert.equal(readLock("x", "phone"), "locked");
  assert.equal(readLock(null, "narrow"), "unlocked");
  assert.equal(lockKey("narrow"), "anyway-route-lock-desktop");
  assert.equal(lockKey("desktop"), "anyway-route-lock-desktop");
  assert.equal(lockKey("phone"), "anyway-route-lock-phone");
});

test("lockAfterResize keeps the mode in force", () => {
  assert.equal(lockAfterResize("locked", "phone", "desktop"), "locked");
  assert.equal(lockAfterResize("unlocked", "desktop", "phone"), "unlocked");
});

test("tabOf reads the address, a device route is no tab", () => {
  assert.deepEqual(["", "#tree", "#clocks", "#alerts", "#nope", "#device=engine%3Aws"].map(tabOf), ["matrix", "tree", "clocks", "alerts", "matrix", "matrix"]);
});

test("readFocus keeps a device still seen, else all devices", () => {
  assert.equal(readFocus("ws://192.0.2.12:8080/", ["ws://192.0.2.11:8080/", "ws://192.0.2.12:8080/"]), "ws://192.0.2.12:8080/");
  assert.equal(readFocus("ws://192.0.2.99:8080/", ["ws://192.0.2.11:8080/"]), "");
  assert.equal(readFocus(null, []), "");
});

// A fake grid: the rectangles are all nearestCell reads. Names column 0-100, header 0-50 tall,
// then crosspoints 40 px square at x 100.. and y 50.., two of the three rows having one in column 2.
// `scrolled` moves the body's rows up, the sticky header and names staying where they are drawn.
const rect = (left, top, w, h) => ({ left, top, right: left + w, bottom: top + h, width: w, height: h });
function fakeTable(scrolled = 0) {
  const cell = (name, l, t) => ({ name, getBoundingClientRect: () => rect(l, t - scrolled, 40, 40) });
  const buttons = [cell("a1", 100, 50), cell("a2", 140, 50), cell("b1", 100, 90), cell("c2", 140, 130)];
  const parts = {
    tbody: { getBoundingClientRect: () => rect(0, 50 - scrolled, 180, 120) },
    // the thead's own box has scrolled away; its sticky cell has not
    "thead tr:last-child th": { getBoundingClientRect: () => rect(0, 0, 100, 50) },
    "tbody th.rh": { getBoundingClientRect: () => rect(0, 50 - scrolled, 100, 40) },
  };
  return {
    querySelector: (q) => parts[q] ?? null,
    querySelectorAll: (q) => (q === "tbody button.x" ? buttons : []),
  };
}

test("nearestCell picks the crosspoint under the point, and the nearest one near it", () => {
  const t = fakeTable();
  assert.equal(nearestCell(t, 120, 70).name, "a1");
  assert.equal(nearestCell(t, 165, 72).name, "a2");
  assert.equal(nearestCell(t, 135, 105).name, "b1");
  assert.equal(nearestCell(t, 160, 150).name, "c2");
});

test("nearestCell is null over the headers, the names, past the grid and where no crosspoint is near", () => {
  const t = fakeTable();
  assert.equal(nearestCell(t, 120, 20), null, "the sticky header");
  assert.equal(nearestCell(t, 50, 70), null, "the row names");
  assert.equal(nearestCell(t, 300, 70), null, "past the right edge");
  assert.equal(nearestCell(t, 120, 400), null, "below the grid");
  assert.equal(nearestCell(t, 110, 150), null, "no crosspoint in that cell: b2 is not routable");
});

test("nearestCell after a scroll: the sticky header still covers the cells under it", () => {
  const t = fakeTable(30);
  // a1 now spans y 20-60, half under the header (0-50): a point in the header is the header's.
  assert.equal(nearestCell(t, 120, 40), null, "under the sticky header");
  assert.equal(nearestCell(t, 120, 55).name, "a1", "below it, the cell that shows");
  assert.equal(nearestCell(t, 50, 70), null, "the sticky names");
});

test("byData finds a cell whose row key holds U+0000, which no CSS selector matches", () => {
  const row = "s\u0001Laptop play\u0000239.69.82.197:5004\u00011";
  const cells = [
    { dataset: { row: "s\u0001Other\u0000239.69.0.1:5004\u00011", col: "o\u0001ws://x/\u00017" } },
    { dataset: { row, col: "o\u0001ws://x/\u00016" } },
    { dataset: { row, col: "o\u0001ws://x/\u00017" } },
  ];
  const seen = [];
  const root = { querySelectorAll: (sel) => (seen.push(sel), cells) };
  assert.equal(byData(root, "button.x", { row, col: "o\u0001ws://x/\u00017" }), cells[2]);
  assert.equal(byData(root, "button.x", { row, col: "o\u0001ws://x/\u00018" }), null);
  assert.deepEqual(seen, ["button.x", "button.x"]);
});
