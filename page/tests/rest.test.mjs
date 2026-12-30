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

import {
  PAGE_ID,
  PARTS_NOTE,
  REST_AFTER_MS,
  REST_EXPORTS,
  REST_FETCH_MS,
  REST_RETRY_MAX_MS,
  REST_RETRY_MS,
  buildView,
  glueFault,
  inTime,
  needRest,
  pairFault,
  preloadRest,
  restState,
  restWords,
  waitingTrace,
  stalePage,
  staleNote,
  useCore,
} from "../page.mjs";

const dir = resolve(process.env.PAGE ?? "tools/anyway-route-cli/page");
const glue = await import(pathToFileURL(join(dir, "anyway_control_web.js")).href);
const first = glue.initSync({ module: readFileSync(join(dir, "anyway_control_web_bg.wasm")) });
const restBytes = readFileSync(join(dir, "anyway_control_web_rest.wasm"));
/** The build's ID, as the built page.mjs carries it. */
const id = /^export const PAGE_ID = "([0-9a-f]{16})";$/m.exec(readFileSync(join(dir, "page.mjs"), "utf8"))?.[1] ?? "";
const instantiateRest = (bytes = restBytes, ns = `first-${id}`) => new WebAssembly.Instance(new WebAssembly.Module(bytes), { [ns]: first });
/** The second part as another build would have made it: the same code under another ID. */
const OTHER = "0123456789abcdef";
function ofAnotherBuild() {
  // Without one the search below would never end.
  assert.ok(id, "page.mjs is as scripts/page.sh built it, with its ID");
  const bytes = Buffer.from(restBytes);
  let n = 0;
  for (let at = bytes.indexOf(id); at >= 0; at = bytes.indexOf(id, at + 1)) {
    bytes.write(OTHER, at, "latin1");
    n += 1;
  }
  assert.ok(n > 10, `the ID is in the second part's import names (${n})`);
  return bytes;
}

test("the page and both parts of its module carry the build's ID", () => {
  assert.match(id, /^[0-9a-f]{16}$/, "page.mjs as built");
  assert.equal(PAGE_ID, "", "the source carries none: scripts/page.sh writes it");
  assert.ok(readFileSync(join(dir, "index.html"), "utf8").includes(`<meta name="anyway-page" content="${id}">`));
  const names = Object.keys(first);
  assert.ok(names.filter((n) => n.startsWith(`__rest_${id}_`)).length > 10, "what the first part exports to the second is named by the build");
  assert.deepEqual(names.filter((n) => n.startsWith("__rest_") && !n.startsWith(`__rest_${id}_`)), []);
  const imports = WebAssembly.Module.imports(new WebAssembly.Module(restBytes));
  assert.deepEqual([...new Set(imports.map((i) => i.module))], [`first-${id}`]);
  assert.equal(pairFault(id, names, imports), "");
  assert.equal(pairFault(id, names), "", "the first part alone");
  // A page not built by scripts/page.sh has no ID, and nothing to check.
  assert.equal(pairFault("", names, imports), "");
});

test("a second part of another build is refused before it is linked, and would not link", async () => {
  const other = ofAnotherBuild();
  const imports = WebAssembly.Module.imports(new WebAssembly.Module(other));
  assert.equal(pairFault(id, Object.keys(first), imports), "the module's second part is of another build than the first");
  // A page of the other build with this first part (its page.mjs came later than its module).
  assert.equal(pairFault(OTHER, Object.keys(first)), "the module's first part is of another build than the page");
  // The names are the build's, not positions: given under the name it asks for, it still does
  // not link, and nothing of it has run (no memory written).
  assert.throws(() => instantiateRest(other, `first-${OTHER}`), WebAssembly.LinkError);
  assert.throws(() => instantiateRest(other, `first-${id}`), TypeError);

  // The page: said once, never tried again, and each of its screens says to reload.
  for (const fails of [() => stalePage("the module's second part is of another build than the first"), () => instantiateRest(other, `first-${OTHER}`)]) {
    let loads = 0;
    let t = 0;
    useCore(
      glue,
      async () => {
        loads += 1;
        const r = fails();
        if (r instanceof Error) throw r;
      },
      () => t,
    );
    const timers = [];
    preloadRest((f, ms) => timers.push([f, ms]));
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(restState().state, "stale");
    assert.equal(restWords("view"), PARTS_NOTE);
    assert.equal(restWords("trace"), PARTS_NOTE);
    assert.equal(PARTS_NOTE, "This page's files are from two versions of the engine. Reload the page.");
    t += 10 * REST_RETRY_MAX_MS;
    assert.equal(needRest(), false);
    assert.deepEqual([loads, timers.length], [1, 0], "not tried again");
  }
  // The first part still works after the refusals: nothing was linked into it.
  const v = buildView([], { now: 0 });
  assert.equal(typeof v.core.matrix(), "string");
  for (const screen of [() => v.core.devicePage("x"), () => v.core.tree("{}"), () => v.core.danteOut("x")]) assert.throws(screen, WebAssembly.RuntimeError);
  v.core.free();
});

test("the rest's screens say Loading until it is there, and why when it could not be loaded", async () => {
  let t = 0;
  useCore(
    glue,
    () => new Promise((_, no) => setTimeout(() => no(new Error("HTTP 503")), 5)),
    () => t,
  );
  assert.equal(restWords("trace"), "Loading", "not asked for yet");
  needRest();
  assert.equal(restWords("trace"), "Loading");
  assert.equal(restWords("view"), "Loading");
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(restWords("trace"), "The trace could not be loaded (HTTP 503). Trying again.");
  assert.equal(restWords("view"), "This view could not be loaded (HTTP 503). Trying again.");
  useCore(glue);
  assert.equal(restWords("trace"), "");
  // The trace's place shows these words (the device page's too).
  const src = readFileSync("page/page.mjs", "utf8");
  assert.match(src, /tv = waitingTrace\(restWords\("trace"\)\);/);
  // Every member the trace's drawing reads of a view (traceNodes, drawTrace) is in it, as the
  // core's own view has them.
  const waiting = waitingTrace("Loading");
  for (const [, member] of src.slice(src.indexOf("function traceNodes(tv)"), src.indexOf('$("sheet-close").addEventListener')).matchAll(/\btv\.([a-zA-Z]+)/g)) assert.ok(member in waiting, `tv.${member}`);
  assert.equal(waiting.what, "Loading");
  assert.match(src, /el\("p", "empty", restWords\("view"\)\)/);
});

test("the load of the rest that the page starts itself is tried again, each time later", async () => {
  let loads = 0;
  let fail = true;
  let t = 0;
  let told = 0;
  useCore(
    glue,
    async () => {
      loads += 1;
      if (fail) throw new Error("The operation timed out.");
    },
    () => t,
  );
  const timers = [];
  const later = (f, ms) => timers.push([f, ms]);
  const turn = async () => {
    const [f, ms] = timers.shift();
    t += ms;
    f();
    await new Promise((r) => setTimeout(r, 0));
    return ms;
  };
  preloadRest(later, () => (told += 1));
  await new Promise((r) => setTimeout(r, 0));
  const waits = [];
  for (let i = 0; i < 6; i += 1) waits.push(await turn());
  assert.deepEqual(waits, [5000, 10000, 20000, 40000, 60000, 60000]);
  assert.equal(REST_RETRY_MS, 5000);
  assert.equal(REST_RETRY_MAX_MS, 60000);
  assert.deepEqual([loads, told, timers.length], [7, 7, 1]);
  fail = false;
  await turn();
  assert.deepEqual([loads, told, timers.length, restState().state], [8, 8, 0, "ready"]);

  // A try that comes while a load asked for elsewhere has just failed waits for its turn.
  fail = true;
  useCore(
    glue,
    async () => {
      loads += 1;
      if (fail) throw new Error("HTTP 503");
    },
    () => t,
  );
  needRest();
  await new Promise((r) => setTimeout(r, 0));
  preloadRest(later);
  assert.deepEqual(timers.map(([, ms]) => ms), [REST_RETRY_MS]);
  fail = false;
  await turn();
  assert.deepEqual([timers.length, restState().state], [0, "ready"]);

  // The fetch itself is given up after REST_FETCH_MS, so a load never hangs for good.
  assert.ok(REST_FETCH_MS >= 5000 && REST_FETCH_MS <= 60000);
  const src = readFileSync("page/page.mjs", "utf8");
  assert.match(src, /inTime\(REST_FETCH_MS, async \(signal\) => \{\n\s+const r = await fetch\("anyway_control_web_rest\.wasm", \{ signal \}\);/);
  // Not AbortSignal.timeout: Safari 15 has none, and the second part would never load there.
  assert.ok(!/AbortSignal\.timeout\(/.test(src));
});

test("what has not ended in time is given up, and its signal aborted", async () => {
  assert.equal(await inTime(1000, async () => "done"), "done");
  await assert.rejects(inTime(1000, async () => {
    throw new Error("HTTP 503");
  }), /^Error: HTTP 503$/);
  let aborted = false;
  const slow = (signal) =>
    new Promise((_, no) => {
      signal.addEventListener("abort", () => {
        aborted = true;
        no(new DOMException("aborted", "AbortError"));
      });
    });
  await assert.rejects(inTime(20, slow), /^Error: no answer in 0 s$/);
  assert.equal(aborted, true);
  await assert.rejects(inTime(REST_FETCH_MS, (signal) => (signal.aborted ? "late" : Promise.reject(new Error("x")))), /^Error: x$/);
});

test("the glue and the first part are known as this build's before the module is instantiated", () => {
  // The glue as built ends with the build's ID.
  assert.equal(glue.PAGE_ID, id);
  assert.equal(glueFault(id, glue), "");
  assert.equal(glueFault(OTHER, glue), "the module's glue is of another build than the page");
  assert.equal(glueFault(id, {}), "the module's glue is of another build than the page", "a glue with no ID");
  assert.equal(glueFault("", {}), "", "a page with no ID checks nothing");
  // The first part, compiled and not instantiated: its export names say whose it is.
  const names = WebAssembly.Module.exports(new WebAssembly.Module(readFileSync(join(dir, "anyway_control_web_bg.wasm")))).map((e) => e.name);
  assert.equal(pairFault(id, names), "");
  assert.equal(pairFault(OTHER, names), "the module's first part is of another build than the page");
  // The page asks both before glue.default, which it gives the module it compiled.
  const src = readFileSync("page/page.mjs", "utf8");
  const load = src.slice(src.indexOf('import("./anyway_control_web.js")'));
  const [asksGlue, compiles, asksPart, starts] = ["glueFault(PAGE_ID, glue)", 'WebAssembly.compileStreaming(fetch("anyway_control_web_bg.wasm"))', "pairFault(PAGE_ID, WebAssembly.Module.exports(firstPart)", "glue.default({ module_or_path: firstPart })"].map((t) => load.indexOf(t));
  assert.ok(0 < asksGlue && asksGlue < compiles && compiles < asksPart && asksPart < starts, JSON.stringify([asksGlue, compiles, asksPart, starts]));
  assert.ok(!load.includes("glue.default()"));
});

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
  // The first view: the matrix, the clocks and the alerts, with no rest.
  const v = buildView([], { now: 0 });
  assert.ok(Array.isArray(v.sends) && Array.isArray(v.alerts));
  assert.equal(typeof v.core.matrix(), "string");
  for (const screen of [() => v.core.devicePage("x"), () => v.core.tree("{}"), () => v.core.danteOut("x")]) assert.throws(screen, WebAssembly.RuntimeError);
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
  assert.equal(typeof v.core.tree("{}"), "string");
  assert.equal(JSON.parse(v.core.danteOut("x")).engine, "");
  assert.equal(typeof v.core.traceView("{}", "{}"), "string");
  v.core.free();
});

test("the rest is fetched soon after the first load, asked for or not", () => {
  // The page outlives the engine that served it (it routes the others): every screen is with
  // it within seconds, not only once one is opened.
  assert.ok(REST_AFTER_MS > 0 && REST_AFTER_MS <= 5000, String(REST_AFTER_MS));
  assert.match(readFileSync("page/page.mjs", "utf8"), /setTimeout\(\(\) => preloadRest\(undefined, queueDraw\), REST_AFTER_MS\)/);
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
  // The page knows its own ID but not the engine it came from (the first answer already
  // named another page): said without the versions.
  assert.equal(staleNote({ engine: "", page: "aaaa" }, { engine: "0.1.0-beta.4", page: "bbbb" }), "The engine serves a newer copy of this page. Reload the page.");
  assert.equal(staleNote({ engine: "", page: "aaaa" }, { engine: "0.1.0-beta.4", page: "aaaa" }), "");
  // Nothing to compare (an engine that says no version, a static host): nothing said.
  assert.equal(staleNote(null, was), "");
  assert.equal(staleNote(was, null), "");
  assert.equal(staleNote(was, { engine: 7 }), "");
});
