// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// What the page says around the matrix is written in words/en.json, as every sentence people see:
// page/index.html names the key of each (data-word), and page.mjs has those it draws itself (WORDS).
import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import test from "node:test";

import { TONGUES, WORDS, timeIn, tongueOf } from "../page.mjs";
import { flat, namesIn, told } from "../words.mjs";

const read = (path) => readFile(new URL(path, import.meta.url), "utf8");
const [html, en, pirate] = [await read("../index.html"), JSON.parse(await read("../../words/en.json")), JSON.parse(await read("../../words/en-x-pirate.json"))];

test("the page's words around the matrix are those of the language files", () => {
  const drawn = [...html.matchAll(/data-word="(\w+)">([^<]*)</g)].map((m) => [m[1], m[2]]);
  assert.deepEqual(drawn.map((x) => x[0]), ["page_show", "page_plays", "page_not_confirmed", "page_fault", "page_same_device", "page_language"]);
  assert.equal(drawn.length, html.split("data-word=").length - 1);
  for (const [key, text] of [...drawn, ...Object.entries(WORDS)]) {
    assert.equal(text, en[key], key);
    assert.ok(pirate[key], key);
  }
});

test("each language file is offered by its name, and built into the program", async () => {
  const files = (await readdir(new URL("../../words/", import.meta.url))).filter((f) => f.endsWith(".json") && f !== "about.json");
  assert.deepEqual(Object.keys(TONGUES).sort(), files.map((f) => f.slice(0, -5)).sort());
  const [script, program] = [await read("../../scripts/page.sh"), await read("../../tools/anyway-route-cli/src/page.rs")];
  for (const tag of Object.keys(TONGUES).filter((t) => t !== "en")) {
    assert.match(script, new RegExp(`^NAMES=.* words-${tag}\\.json`, "m"), tag);
    assert.ok(program.includes(`"/words-${tag}.json"`), tag);
  }
});

test("the language is the one chosen, else the first the browser asks for that there is, else English", () => {
  assert.equal(tongueOf("en-x-pirate", ["de"]), "en-x-pirate");
  assert.equal(tongueOf("en", ["en-x-pirate"]), "en");
  assert.equal(tongueOf("xx", ["fr-CA", "en-US"]), "en");
  assert.equal(tongueOf(null, ["EN-X-Pirate"]), "en-x-pirate");
  assert.equal(tongueOf(null, ["en-GB", "en-x-pirate"]), "en");
  assert.equal(tongueOf("constructor", []), "en");
  assert.equal(tongueOf(undefined, undefined), "en");
});

test("a time is the browser's own with 24 hours in English, and the language's own in another", () => {
  const at = new Date(2027, 0, 2, 15, 4).getTime();
  const how = { hour: "2-digit", minute: "2-digit" };
  for (const t of ["en", "en-x-pirate"]) assert.equal(timeIn(at, how, true, t), new Date(at).toLocaleTimeString([], { ...how, hour12: false }));
  assert.equal(timeIn(at, how, false, "en"), new Date(at).toLocaleTimeString([], how));
  assert.equal(timeIn(at, how, true, "de", []), "15:04");
  assert.match(timeIn(at, how, true, "ko", []), /^오후/);
  assert.match(timeIn(at, { day: "numeric", month: "long" }, true, "de", ["en", "de-AT"]), /^2\. Jänner$/);
});

test("lines and facts in a row are said one by one, and a measured number with the language's sign", () => {
  const one = (t) => ({ Lost: "Weg", "Lost · Late": "Beides" })[t] ?? t;
  assert.equal(told(one, "Lost\nRack · Lost"), "Weg\nRack · Weg");
  assert.equal(told(one, "Lost · Late"), "Beides");
  assert.equal(told(one, "at 1.5 ms, −0.25 dB, 192.0.2.20, 1.0, 1.5 msx", ","), "at 1,5 ms, −0,25 dB, 192.0.2.20, 1.0, 1.5 msx");
  assert.equal(flat([["a", "b"], ["c", "d"]]), "a\0b\0c\0d");
});

test("every name on the system is known as one", () => {
  const names = namesIn([{ name: "Send", state: "Live", ports: [{ Name: "Lost", label: { Label: "Edit" } }], channelNames: ["Undo", 3] }, new Map([["a", { location: " Foyer " }]])]);
  assert.deepEqual([...names].sort(), ["Edit", "Foyer", "Lost", "Send", "Undo"]);
});
