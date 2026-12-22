// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The page's member tables against the device core's register (page/numbers.json, a copy of
// anyway-control-face's numbers.json): node --test page/tests/
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

import { DEVICE, DEVICE_ROLE, ENGINE, ENGINE_CALLS, ENGINE_ROLE, PAGE_MAX, STREAMS_ROLE } from "../page.mjs";

const numbers = JSON.parse(await readFile(new URL("../numbers.json", import.meta.url), "utf8"));

test("the roles the page finds objects by are the register's", () => {
  assert.equal(DEVICE_ROLE, numbers.roles.device);
  assert.equal(ENGINE_ROLE, numbers.roles.engine);
  assert.equal(STREAMS_ROLE, numbers.roles.streams);
  assert.equal(numbers.classes.AnywayDevice.role, DEVICE_ROLE);
  assert.equal(numbers.classes.AnywayEngine.role, ENGINE_ROLE);
});

for (const [table, cls] of [
  [DEVICE, "AnywayDevice"],
  [ENGINE, "AnywayEngine"],
]) {
  test(`every ${cls} member the page reads has the register's number`, () => {
    const c = numbers.classes[cls];
    for (const [key, m] of Object.entries(table)) {
      assert.equal(c.methods[m.name], `3.${m.method}`, `${key}: method ${m.name}`);
      if (m.propertyName) assert.equal(c.properties[m.propertyName], m.property, `${key}: property ${m.propertyName}`);
      else assert.equal(m.property, "", `${key}: no property`);
    }
  });
}

test("every AnywayEngine method the page calls has the register's number", () => {
  for (const [key, m] of Object.entries(ENGINE_CALLS)) {
    assert.equal(numbers.classes.AnywayEngine.methods[m.name], `3.${m.method}`, key);
  }
});

test("a page of a paged list is at most the register's 64", () => {
  assert.equal(PAGE_MAX, 64);
});
