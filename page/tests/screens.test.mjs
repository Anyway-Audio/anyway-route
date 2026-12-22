// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screens by width, the lock's word and the tabs: node --test page/tests/
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";

import { lockAfterResize, lockKey, readFocus, readLock, screenOf, tabOf } from "../page.mjs";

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
