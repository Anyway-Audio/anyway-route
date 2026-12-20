// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The matrix's sizes in page.css: every crosspoint square and the same size in every column
// (the browser test measures them laid out): node --test page/tests/
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const css = await readFile(new URL("../page.css", import.meta.url), "utf8");

/** The declarations of the rule whose selector list is exactly `selector`. */
function rule(selector) {
  // A rule starts after a blank line or a comment, never on a later line of a selector list.
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const found = new RegExp(`(?:\\n\\n|\\*/\\n)${escaped} \\{`).exec(css);
  assert.ok(found, `no rule for ${selector}`);
  const at = found.index;
  const body = css.slice(css.indexOf("{", at) + 1, css.indexOf("}", at));
  return Object.fromEntries(
    body
      .split(";")
      .map((d) => d.trim())
      .filter((d) => d && !d.startsWith("/*"))
      .map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim()]),
  );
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
