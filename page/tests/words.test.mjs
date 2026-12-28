// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// What the page says around the matrix is written in words/en.json, as every sentence people see:
// page/index.html names the key of each (data-word), and page.mjs has those it draws itself (WORDS).
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { WORDS } from "../page.mjs";

const read = (path) => readFile(new URL(path, import.meta.url), "utf8");
const [html, en, pirate] = [await read("../index.html"), JSON.parse(await read("../../words/en.json")), JSON.parse(await read("../../words/en-x-pirate.json"))];

test("the page's words around the matrix are those of the language files", () => {
  const drawn = [...html.matchAll(/data-word="(\w+)">([^<]*)</g)].map((m) => [m[1], m[2]]);
  assert.deepEqual(drawn.map((x) => x[0]), ["page_show", "page_plays", "page_not_confirmed", "page_fault", "page_same_device"]);
  assert.equal(drawn.length, html.split("data-word=").length - 1);
  for (const [key, text] of [...drawn, ...Object.entries(WORDS)]) {
    assert.equal(text, en[key], key);
    assert.ok(pirate[key], key);
  }
});
