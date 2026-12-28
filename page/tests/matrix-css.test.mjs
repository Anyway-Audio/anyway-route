// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The matrix's sizes in page.css: every crosspoint square and the same size in every column
// (the browser test measures them laid out): node --test page/tests/
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { nameOnEnd } from "../page.mjs";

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

test("a device's name stands on end, never widening its columns", () => {
  // On end, one line wide, over its first column; past 120 px cut short (the title says it whole).
  const dh = rule(".matrix th.device .dh");
  assert.equal(dh.width, "calc(2 * var(--u))");
  assert.equal(dh["flex-direction"], "column");
  const name = rule(".matrix th.device .dh .fold-name");
  assert.equal(name["writing-mode"], "vertical-rl");
  assert.equal(name["line-height"], "calc(2 * var(--u))");
  assert.equal(name["max-height"], "calc(15 * var(--u))");
  assert.equal(name["text-overflow"], "ellipsis");
  // 3 px before it and nothing after: 19 px, with the rule, inside a 24 px column.
  assert.equal(rule(".matrix th.device").padding, "4px 0 4px 3px");
  assert.ok(!/widens them/.test(css), "a comment still says a name widens its columns");
});

test("a folded device's taller row draws its cells one cell square", () => {
  const box = rule(".matrix tr.device > td.sum::before,\n.matrix tr.device > td.na::before,\n.matrix tr.loc > td.sum::before,\n.matrix tr.loc > td.na::before");
  assert.equal(box.height, CELL);
  assert.equal(box.bottom, "0");
});

test("the location, device and kind rules are 2, 1 and 1 px", () => {
  assert.match(rule(".matrix .bl-loc")["border-left"], /^2px solid var\(--rule\)/);
  assert.match(rule(".matrix .bl-dev,\n.matrix .bl-grp")["border-left"], /^1px solid var\(--rule\)/);
});

test("a problem inside a folded group is a red dot, nothing else", () => {
  assert.equal(rule(".matrix td.sum.prob::after").background, "var(--red)");
});

test("a location's name is cut within its cell, never widening the columns it spans", () => {
  assert.equal(rule(".matrix .h-loc th").overflow, "hidden");
  const btn = rule(".matrix .h-loc th > .fold");
  assert.equal(btn.width, "0");
  assert.equal(btn["min-width"], "100%");
  for (const sel of [".matrix .h-loc th > .fold .fold-name,\n.matrix tr.loc th.rh .fold-name"]) {
    const name = rule(sel);
    assert.equal(name.overflow, "hidden");
    assert.equal(name["text-overflow"], "ellipsis");
    assert.equal(name["min-width"], "0");
  }
  const end = rule(".matrix th.locname .vb");
  assert.equal(end["max-height"], "calc(15 * var(--u))");
  assert.equal(end["text-overflow"], "ellipsis");
});

test("a location's name stands on end where it does not fit over its few columns", () => {
  assert.ok(nameOnEnd("Dante lines", 2) && nameOnEnd("This device", 2) && nameOnEnd("Stage", 1));
  assert.ok(!nameOnEnd("FOH", 2) && !nameOnEnd("This device", 6), "it fits");
  assert.ok(!nameOnEnd("x".repeat(200), 8), "no more room upwards: cut as before");
  const end = rule("body:not(.phone) .matrix .h-loc th.onend > .fold .fold-name");
  assert.equal(end["writing-mode"], "vertical-rl");
  assert.equal(end["max-height"], "calc(15 * var(--u))");
});

test("both red marks are red over the black of a square that is on, and the key has the ring", () => {
  const on = css.indexOf('\n.x[aria-pressed="true"]::after {');
  for (const kind of ["dropouts", "nosound", "off", "unknown"]) assert.ok(css.indexOf(`\n.x[data-kind="${kind}"]::after`) > on && on > 0, `${kind}: of equal weight, the later rule holds`);
  assert.equal(rule('.x[data-kind="dropouts"]::after,\n.mk[data-kind="dropouts"]').background, "var(--red)");
});
