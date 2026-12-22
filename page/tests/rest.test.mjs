// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The module in two parts (scripts/page.sh, docs/design/page-delivery.md): the first load does
// everything but the screens of REST_EXPORTS, those trap until the rest is instantiated, and the
// page loads it once, on demand (needRest). And the page's check of what the engine serves now
// against what it was loaded from (staleNote).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

import { REST_AFTER_MS, REST_EXPORTS, REST_RETRY_MS, buildView, needRest, restState, staleNote, useCore } from "../page.mjs";

const dir = resolve(process.env.PAGE ?? "tools/anyway-route-cli/page");
const glue = await import(pathToFileURL(join(dir, "anyway_control_web.js")).href);
const first = glue.initSync({ module: readFileSync(join(dir, "anyway_control_web_bg.wasm")) });
const instantiateRest = () => new WebAssembly.Instance(new WebAssembly.Module(readFileSync(join(dir, "anyway_control_web_rest.wasm"))), { first });

test("the names the page holds back are the ones scripts/page.sh moves out", () => {
  const script = readFileSync("scripts/page.sh", "utf8");
  const listed = /^REST_EXPORTS=\(([^)]*)\)$/m.exec(script)[1].split(/\s+/).filter(Boolean);
  assert.deepEqual([...REST_EXPORTS].sort(), listed.sort());
  for (const name of listed) assert.equal(typeof first[name], "function", name);
});

test("the first load draws the page's first view, and the rest's screens trap until it is loaded", async () => {
  let loads = 0;
  let fail = true;
  let t = 1000;
  useCore(
    glue,
    async () => {
      loads += 1;
      if (fail) throw new Error("HTTP 503");
      instantiateRest();
    },
    () => t,
  );
  // The first view: the matrix, the tree's rows, the clocks and the alerts, with no rest.
  const v = buildView([], { now: 0 });
  assert.ok(Array.isArray(v.sends) && Array.isArray(v.alerts));
  assert.equal(typeof v.core.tree("{}"), "string");
  assert.throws(() => v.core.devicePage("x"), WebAssembly.RuntimeError);
  assert.throws(() => glue.locationParse("Rack 1"), WebAssembly.RuntimeError);

  // Asked for: not there yet, loading; told when it ends. A second ask does not load twice.
  assert.equal(restState().state, "idle");
  let told = 0;
  assert.equal(needRest(() => (told += 1)), false);
  assert.equal(needRest(), false);
  assert.equal(restState().state, "loading");
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual([loads, told], [1, 1]);
  assert.deepEqual(restState(), { state: "failed", error: "HTTP 503" });

  // Failed: not tried again at once (each draw asks), then tried again.
  assert.equal(needRest(), false);
  assert.equal(loads, 1);
  t += REST_RETRY_MS;
  fail = false;
  assert.equal(needRest(() => (told += 1)), false);
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual([loads, told], [2, 2]);
  assert.deepEqual(restState(), { state: "ready", error: "" });
  assert.equal(needRest(), true);
  assert.equal(JSON.parse(glue.locationParse(" Rack 1 ")).text, "Rack 1");
  assert.equal(typeof v.core.devicePage("x"), "string");
  assert.equal(typeof v.core.traceView("{}", "{}"), "string");
  v.core.free();
});

test("the rest is fetched soon after the first load, asked for or not", () => {
  // The page outlives the engine that served it (it routes the others): every screen is with
  // it within seconds, not only once one is opened.
  assert.ok(REST_AFTER_MS > 0 && REST_AFTER_MS <= 5000, String(REST_AFTER_MS));
  assert.match(readFileSync("page/page.mjs", "utf8"), /setTimeout\(\(\) => needRest\(\), REST_AFTER_MS\)/);
});

test("without a loader the module is whole (node's tests, a page built unsplit)", () => {
  useCore(glue);
  assert.deepEqual(restState(), { state: "ready", error: "" });
  assert.equal(needRest(), true);
});

test("the page says so when the engine serves another page than the one open", () => {
  const was = { engine: "0.1.0-beta.3", page: "aaaa" };
  assert.equal(staleNote(was, was), "");
  assert.equal(staleNote(was, { engine: "0.1.0-beta.3", page: "aaaa" }), "");
  assert.equal(staleNote(was, { engine: "0.1.0-beta.4", page: "bbbb" }), "The engine serving this page is now 0.1.0-beta.4 (this page is from 0.1.0-beta.3). Reload the page.");
  assert.equal(staleNote(was, { engine: "0.1.0-beta.3", page: "bbbb" }), "The engine serves a newer copy of this page. Reload the page.");
  // The same page from another version of the engine is the same page.
  assert.equal(staleNote(was, { engine: "0.1.0-beta.4", page: "aaaa" }), "");
  // Nothing to compare (an engine that says no version, a static host): nothing said.
  assert.equal(staleNote(null, was), "");
  assert.equal(staleNote(was, null), "");
  assert.equal(staleNote(was, { engine: 7 }), "");
});
