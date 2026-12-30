// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The clock page of the app itself, on Linux: from the engines to the clocks and back, asked of the
// core only while it is in the window, and drawn as the core says it. The app is built with the
// feature `fake-core`, whose file (src/fake.rs) this test writes; it needs no window manager.
//
//   APP=target/debug/anyway-desktop [SHOTS=<folder>] [GTK_THEME=Adwaita:dark] node tests/clocks.mjs
import { spawn } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { APP, at, env, run, failed, finish, ok, page, serve, started, tell, until } from "./desk.mjs";

const engine = await serve("engine", (q, a) => a.writeHead(200, { "content-type": "text/html" }).end("<!doctype html><title>x</title><h1 id=engine>the engine</h1>"));
at.engine = engine.origin;

const PORT = 4444 + Math.floor(Math.random() * 2000);
async function call(method, path, body, wait = 20000) {
  const r = await fetch(`http://127.0.0.1:${PORT}${path}`, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(wait) });
  const { value } = await r.json();
  if (!r.ok) throw new Error(`${path}: ${value.error}: ${value.message}`);
  return value;
}
const headings = { page: "Clock", leads: "Leads", follow: "Follow it", off: "Off by", alone: "On their own", idle: "Run no clock now", silent: "Do not say" };
const row = (name, state, off = "", problem = false) => ({ id: name, name, state, off, problem });
const leads = (name, said, follow, domain = "") => ({ id: null, name, said, domain, follow });
const well = {
  headings, title: "Everyone is in step", lines: ["All follow Clock 00-00-5E-FF-FE-00-53-01"], ok: true, alone: [], idle: [], note: "",
  clocks: [leads("Clock 00-00-5E-FF-FE-00-53-01", ["Locked to a time reference.", "Says it is right to within 100 ns.", "Best clock here."], [row("Console", "Locked", "41 µs"), row("Desk <b>", "Locked", "12 µs"), row("Stagebox A", "Locked", "8 µs"), row("Stagebox B", "Locked", "10 µs")])],
  silent: [row("Lobby amp", "Dante device: does not report its clock")],
};
const unsure = structuredClone(well);
Object.assign(unsure, { title: "Console is not in step", lines: [], ok: false });
unsure.clocks[0].follow[0] = row("Console", "Hears the clock, but is not locked", "1840 µs", true);
const two = { ...well, title: "2 clocks lead at once", ok: false, lines: ["There must be only one. Most often two devices do not hear each other: look at the network and at firewalls.", "Van is not in step"], alone: [row("Van", "Hears no clock, runs on its own time", "", true)], clocks: [{ ...well.clocks[0], domain: "Domain 0" }, leads("Desk <b>", ["Names no time reference."], [], "Domain 0")] };

async function main() {
  tell(page());
  const log = [];
  const driver = spawn("WebKitWebDriver", [`--port=${PORT}`], { env, stdio: ["ignore", "pipe", "pipe"] });
  started.push(driver);
  for (const s of [driver.stdout, driver.stderr]) createInterface({ input: s }).on("line", (l) => log.push(l));
  const asked = () => log.filter((l) => l.startsWith("fake core: clocks")).map((l) => l.split(" ").at(-1)).join(" ");
  await until("WebKitWebDriver", () => call("GET", "/status"));
  const id = (await call("POST", "/session", { capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary: APP, args: [] } } } })).sessionId;
  const js = (script, ...args) => call("POST", `/session/${id}/execute/sync`, { script, args }, 2000);
  const shown = (sel) => js("const e = document.querySelector(arguments[0]); return e && e.offsetParent !== null ? e.innerText : null", sel);
  const press = (sel) => js("document.querySelector(arguments[0]).click()", sel);
  const shot = async (name) => {
    if (process.env.SHOTS) writeFileSync(join(process.env.SHOTS, `${name}.png`), Buffer.from(await call("GET", `/session/${id}/screenshot`), "base64"));
  };
  // Not to be on an engine's page: the app's own.
  tell({ ...page(), page: null, say: ["Choose an engine"], clocks: well });
  await until("the app's own page", async () => (await shown("#heading")) === "Choose an engine");
  ok((await shown("#clock-title")) === null && asked() === "", "the engines first, and nobody is asked for a clock");
  await press("#tab-clocks");
  await until("the clocks", async () => (await shown("#clock-title")) === "Everyone is in step");
  ok((await shown("#heading")) === null && asked() === "true", `the clocks alone, asked for once (${asked()})`);
  const rows = await js("return [...document.querySelectorAll('#clock-rows li')].map((l) => l.innerText.replace(/\\s*\\n\\s*/g, ' | '))");
  ok(rows.length === 6 && rows[2] === "Desk <b> | Locked | 12 µs", `each row as the core says it, a name as text (${rows[2]})`);
  ok((await js("return document.querySelectorAll('#clock-rows .bad, #clock-title.bad').length")) === 0, "nothing in the colour of a fault");
  await shot("clocks");
  tell({ ...page(), page: null, say: ["Choose an engine"], clocks: unsure });
  await until("the change", async () => (await shown("#clock-title")) === "Console is not in step");
  ok((await js("return [...document.querySelectorAll('.clock.bad strong')].map((e) => e.innerText).join()")) === "Console", "who is not in step, in the colour of a fault");
  await shot("clocks-unsure");
  tell({ ...page(), page: null, say: ["Choose an engine"], clocks: two });
  await until("two leaders", async () => (await shown("#clock-title")) === "2 clocks lead at once");
  await shot("clocks-two");
  await press("#tab-engines");
  await until("the engines again", async () => (await shown("#heading")) === "Choose an engine");
  ok(asked() === "true false", `asked for no more (${asked()})`);
  // From the clocks to an engine: its page is there, and its clock is asked for no more.
  tell({ ...page(), clocks: well });
  await press("#tab-clocks");
  await until("the clocks", async () => (await shown("#clock-title")) !== null);
  await sleep(1000);
  ok((await shown("#clock-title")) !== null, "they stay though an engine is chosen");
  await press("#tab-engines");
  await until("the way back", async () => (await shown("[data-id=a1]")) !== null);
  await press("[data-id=a1]");
  await until("the engine's page", async () => (await shown("#engine")) !== null);
  ok(asked() === "true false true false", `asked for no more (${asked()})`);
  // By the menu's key, over the engine's page, with nothing else new: the core is asked all the same.
  tell({ ...page(), clocks: null });
  for (const w of run("xdotool", "search", "--onlyvisible", "--name", ".").split("\n")) run("xdotool", "windowfocus", "--sync", w);
  run("xdotool", "key", "ctrl+k");
  await until("the clock tab", async () => (await shown("#clocks")) !== null);
  await until("the core is asked", () => asked().endsWith("true false true"));
  // Those of before are not the clocks of now: until the first of those comes, nothing is drawn.
  await until("the clocks of before to go", async () => (await js("return document.querySelector('#clock-title').textContent + document.querySelector('#clock-rows').textContent")) === "");
  ok(true, "the core is asked for the clocks chosen over an engine's page, and nothing of before is drawn");
  tell({ ...page(), clocks: two });
  await until("the clocks", async () => (await shown("#clock-title")) === "2 clocks lead at once");
}
try {
  await main();
} catch (e) {
  failed.push(String(e));
  console.log(`FAIL ${e.stack}`);
}
await finish();
process.exit(failed.length ? 1 : 0);
