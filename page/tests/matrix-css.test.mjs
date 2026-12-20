// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The matrix's sizes in page.css: every crosspoint square and the same size in every column
// (the browser test measures them laid out): node --test page/tests/
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const css = await readFile(new URL("../page.css", import.meta.url), "utf8");

/** The declarations of every rule whose selector list is exactly `selector`, the last winning. */
function rule(selector) {
  // Comments out first; a rule starts at the file's start or after a block's end, never on a
  // later line of a selector list (whatever its indent, inside @media too).
  const bare = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\n/g, "\\s*");
  const found = [...bare.matchAll(new RegExp(`(?<=^|[{}])\\s*${escaped}\\s*\\{([^}]*)\\}`, "g"))];
  assert.ok(found.length > 0, `no rule for ${selector}`);
  const declarations = {};
  for (const [, body] of found) {
    for (const d of body.split(";").map((x) => x.trim()).filter(Boolean)) {
      declarations[d.slice(0, d.indexOf(":")).trim()] = d.slice(d.indexOf(":") + 1).trim();
    }
  }
  return declarations;
}

const CELL = "calc(3 * var(--u))";

test("a crosspoint cell is as tall as it is wide", () => {
  const td = rule(".matrix td");
  assert.equal(td.width, CELL);
  assert.equal(td.height, CELL);
});

test("every channel column is one cell wide, never wider", () => {
  const ch = rule(".matrix th.ch");
  assert.equal(ch.width, CELL);
  assert.equal(ch["min-width"], CELL);
  assert.equal(ch["max-width"], CELL);
});

test("a device's name never widens its columns", () => {
  // Wider than its columns, it is cut short (its header's title says it whole).
  const dh = rule(".matrix th.device .dh");
  assert.equal(dh.width, "0");
  assert.equal(dh["min-width"], "100%");
  assert.equal(dh.overflow, "hidden");
  assert.equal(rule(".matrix th.device .dh .fold-name")["text-overflow"], "ellipsis");
  assert.ok(!/widens them/.test(css), "a comment still says a name widens its columns");
});

test("a folded device's taller row draws its cells one cell square", () => {
  const box = rule(".matrix tr.device > td.sum::before,\n.matrix tr.device > td.na::before");
  assert.equal(box.height, CELL);
  assert.equal(box.bottom, "0");
});
