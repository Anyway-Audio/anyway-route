// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screens by width, the lock's word and the tabs: node --test page/tests/
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";

import {
  byData,
  cellUnsettled,
  controlKey,
  controlPlaces,
  gridMoved,
  scrollJudge,
  gridPlaces,
  lockAfterResize,
  lockKey,
  nearestCell,
  otherWasThere,
  readFocus,
  readLock,
  samePlaces,
  screenOf,
  PRESS_SETTLE_MS,
  tabOf,
} from "../page.mjs";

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

// A fake matrix for gridPlaces: rows 40 px high from y 50, columns 40 px wide from x 100.
function fakeGrid(rowKeys, colKeys, shown = true) {
  const rows = rowKeys.map((k, i) => ({ dataset: { row: k }, parentElement: { getBoundingClientRect: () => rect(0, 50 + 40 * i, 300, 40) } }));
  const cols = colKeys.map((k, i) => ({ dataset: { col: k }, getBoundingClientRect: () => rect(100 + 40 * i, 0, 40, 50) }));
  return {
    getClientRects: () => (shown ? [rect(0, 0, 300, 300)] : []),
    querySelectorAll: (q) => (q.startsWith("tbody") ? rows : cols),
  };
}

test("a row added before others moves them, and the rows and columns that stayed did not move", () => {
  const before = gridPlaces(fakeGrid(["Booth 1", "Booth 2", "Tree 1"], ["A1", "A2"]));
  // Another controller makes the send "Aux": its row is drawn first.
  const after = gridPlaces(fakeGrid(["Aux 1", "Booth 1", "Booth 2", "Tree 1"], ["A1", "A2"]));
  const m = gridMoved(before, after);
  assert.deepEqual([...m.rows].sort(), ["Aux 1", "Booth 1", "Booth 2", "Tree 1"]);
  assert.deepEqual([...m.cols], []);
  // A row added after them moves none of them; it is new where it is.
  const last = gridMoved(before, gridPlaces(fakeGrid(["Booth 1", "Booth 2", "Tree 1", "Zed 1"], ["A1", "A2", "B1"])));
  assert.deepEqual([...last.rows], ["Zed 1"]);
  assert.deepEqual([...last.cols], ["B1"]);
});

test("the user's own scroll moves nothing; what is not where that scroll puts it has moved", () => {
  const places = (rows, cols) => ({ rows: new Map(rows), cols: new Map(cols) });
  const before = places([["a", 100], ["b", 124]], [["x", 200], ["y", 224]]);
  // Scrolled down by 30 and right by 10: everything is 30 higher and 10 further left.
  const scrolled = places([["a", 70], ["b", 94]], [["x", 190], ["y", 214]]);
  let m = gridMoved(before, scrolled, { dx: 10, dy: 30 });
  assert.equal(m.rows.size + m.cols.size, 0);
  // The same places with no scroll of the user's: all moved.
  m = gridMoved(before, scrolled);
  assert.deepEqual([[...m.rows].sort(), [...m.cols].sort()], [["a", "b"], ["x", "y"]]);
  // A px of rounding is the scroll's; a row drawn anew 24 px lower during the scroll is not.
  m = gridMoved(before, places([["a", 71], ["b", 118]], [["x", 190], ["y", 214], ["z", 238]]), { dx: 10, dy: 30 });
  assert.deepEqual([[...m.rows], [...m.cols]], [["b"], ["z"]]);
});

test("a scroll that comes with a change of the window's size is never the user's, in either order", () => {
  const none = { viewAt: -Infinity, theirsAt: -Infinity };
  const at = (now, o = {}) => ({ now, resized: false, scrolled: false, input: false, strict: false, ...o });
  // The user's wheel, then its scroll: theirs.
  let j = scrollJudge(none, at(1000, { scrolled: true, input: true }));
  assert.deepEqual([j.users, j.takenBack, j.theirsAt], [true, false, 1000]);
  // A scroll nobody asked for, and one around a draw: not theirs.
  assert.equal(scrollJudge(none, at(1000, { scrolled: true })).users, false);
  assert.equal(scrollJudge(none, at(1000, { scrolled: true, input: true, strict: true })).users, false);
  // The size and the scroll in one look, right after a key: not theirs.
  j = scrollJudge(none, at(1000, { resized: true, scrolled: true, input: true }));
  assert.deepEqual([j.users, j.takenBack, j.viewAt], [false, false, 1000]);
  // The size first, the scroll a look later (100 ms), the key still fresh: not theirs.
  j = scrollJudge(j, at(1100, { scrolled: true, input: true }));
  assert.deepEqual([j.users, j.takenBack], [false, false]);
  // 250 ms after the size changed a scroll is the user's again.
  assert.equal(scrollJudge(j, at(1250, { scrolled: true, input: true })).users, true);
  assert.equal(scrollJudge(j, at(1249, { scrolled: true, input: true })).users, false);
  // The other order: the scroll first, taken for theirs, and the size a look later: taken back, once.
  j = scrollJudge(none, at(2000, { scrolled: true, input: true }));
  assert.equal(j.users, true);
  j = scrollJudge(j, at(2100, { resized: true }));
  assert.deepEqual([j.users, j.takenBack, j.theirsAt], [false, true, -Infinity]);
  assert.equal(scrollJudge(j, at(2200, { resized: true })).takenBack, false);
  // A size that changes 250 ms or more after the user's scroll takes nothing back.
  j = scrollJudge(scrollJudge(none, at(3000, { scrolled: true, input: true })), at(3250, { resized: true }));
  assert.deepEqual([j.takenBack, j.theirsAt], [false, 3000]);
});

test("a matrix not drawn before has moved under nothing", () => {
  assert.equal(gridPlaces(fakeGrid(["a"], ["b"], false)), null);
  const m = gridMoved(null, gridPlaces(fakeGrid(["a"], ["b"])));
  assert.equal(m.rows.size + m.cols.size, 0);
});

test("a crosspoint whose row or column moved takes no press for PRESS_SETTLE_MS, the others at once", () => {
  assert.equal(PRESS_SETTLE_MS, 800);
  const moves = [{ at: 1000, rows: new Set(["r2"]), cols: new Set(["c9"]) }];
  assert.equal(cellUnsettled(moves, "r2", "c1", 1001), true, "its row moved");
  assert.equal(cellUnsettled(moves, "r1", "c9", 1799), true, "its column moved");
  assert.equal(cellUnsettled(moves, "r1", "c1", 1001), false, "neither moved");
  assert.equal(cellUnsettled(moves, "r2", "c1", 1800), false, "long enough ago");
  assert.equal(cellUnsettled([{ at: 1000, all: true, rows: new Set(), cols: new Set() }], "r1", "c1", 1500), true, "the whole matrix moved");
  assert.equal(cellUnsettled([], "r1", "c1", 0), false);
});

const control = (tag, data, text, r, attrs = {}) => ({
  tagName: tag,
  id: "",
  dataset: data,
  textContent: text,
  classList: { contains: (c) => c === attrs.class },
  getAttribute: (n) => attrs[n] ?? null,
  getBoundingClientRect: () => r,
  // Inside the matrix (`attrs.matrix`): not measured.
  closest: (q) => (attrs.matrix && q === "table.matrix" ? {} : null),
});

test("a control is the same control wherever it is drawn, and another is another", () => {
  const a = control("A", { alert: "7", list: "standing" }, "Acknowledge", rect(10, 10, 80, 20));
  const again = control("A", { list: "standing", alert: "7" }, " Acknowledge ", rect(10, 40, 80, 20));
  const other = control("A", { alert: "8", list: "standing" }, "Acknowledge", rect(10, 10, 80, 20));
  assert.equal(controlKey(a), controlKey(again));
  assert.notEqual(controlKey(a), controlKey(other));
});

test("a press where another control was a moment ago is known, and one where none was is not", () => {
  const ack7 = control("A", { alert: "7" }, "Acknowledge", rect(10, 10, 80, 20));
  const ack8 = control("A", { alert: "8" }, "Acknowledge", rect(10, 40, 80, 20));
  const cell = control("BUTTON", { row: "r", col: "c" }, "", rect(200, 10, 20, 20), { class: "x" });
  const hidden = control("BUTTON", {}, "Clear", rect(0, 0, 0, 0));
  const root = (list) => ({ querySelectorAll: () => list });
  const fold = control("BUTTON", { fold: "g" }, "Tree desk", rect(100, 10, 80, 20), { class: "fold", matrix: true });
  const was = controlPlaces(root([ack7, ack8, cell, hidden, fold]));
  assert.deepEqual(was.map((p) => p.top), [10, 40], "no crosspoints, nothing not drawn, nothing of the matrix's own");
  // Alert 7 ends: alert 8's link is drawn where 7's was.
  const up = control("A", { alert: "8" }, "Acknowledge", rect(10, 10, 80, 20));
  const now = controlPlaces(root([up]));
  assert.equal(samePlaces(was, now), false);
  assert.equal(samePlaces(was, controlPlaces(root([ack7, ack8]))), true);
  const moves = [{ at: 1000, was }];
  assert.equal(otherWasThere(moves, controlKey(up), 20, 20, 1300), true, "7 was there");
  assert.equal(otherWasThere(moves, controlKey(up), 20, 20, 1800), false, "long enough ago");
  assert.equal(otherWasThere(moves, controlKey(ack7), 20, 20, 1300), false, "the same control, not moved");
  assert.equal(otherWasThere(moves, controlKey(up), 300, 300, 1300), false, "nothing was there");
});
