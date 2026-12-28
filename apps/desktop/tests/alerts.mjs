// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The question whether the app may notify, on Linux with a made-up system that has one (src/asks.rs):
// the app itself in a window, driven over WebDriver. Never asked by itself, never over the window,
// and what came of it is kept.
//
//   APP=target/debug/anyway-desktop node tests/alerts.mjs
import { spawn } from "node:child_process";
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { APP, engines, env, failed, finish, heard, key, ok, question, run, script, shoot, started, tell, title, until, windows } from "./desk.mjs";

let PORT = 4444 + Math.floor(Math.random() * 2000);
const call = async (method, path, body) => {
  const r = await fetch(`http://127.0.0.1:${PORT}${path}`, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(20000) });
  const { value } = await r.json();
  if (!r.ok) throw new Error(`${path}: ${value.error}: ${value.message}`);
  return value;
};
let id = null;
const js = (source, ...args) => call("POST", `/session/${id}/execute/sync`, { script: source, args });
/** The line on alerts: its words and buttons; null for none. */
const line = () => js(`const a = document.getElementById("alerts"); return !a || a.hidden ? null : [document.getElementById("alerts-said").innerText, ...[...a.querySelectorAll("button")].filter((b) => !b.hidden).map((b) => b.innerText)]`);
const press = async (sel) => {
  await sleep(1000); // what has just moved takes no press
  const el = Object.values(await call("POST", `/session/${id}/element`, { using: "css selector", value: sel }))[0];
  await call("POST", `/session/${id}/element/${el}/click`, {});
};
const log = [];
const count = (what) => log.filter((l) => l === `fake system: ${what}`).length;
const file = join(dirname(script), "alerts.txt");
const system = (settings, answer) => writeFileSync(file, `${settings} ${answer}`);
let driver = null;
const start = async () => {
  PORT += 1;
  driver = spawn("WebKitWebDriver", [`--port=${PORT}`], { env, stdio: ["ignore", "pipe", "pipe"] });
  started.push(driver);
  for (const s of [driver.stdout, driver.stderr]) createInterface({ input: s }).on("line", (l) => log.push(l));
  await until("WebKitWebDriver", () => call("GET", "/status"));
  id = (await call("POST", "/session", { capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary: APP, args: [] } } } })).sessionId;
  await until("the window", () => windows().length === 1);
  await until("the list", async () => (await js(`return document.getElementById("heading").innerText`)) === "Choose an engine");
};
/** Ended by the person, and started again. */
const again = async () => {
  await key("ctrl+q");
  await until("it ended", () => windows().length === 0);
  driver.kill("SIGTERM");
  await start();
};
/** To another window and back, as often as the person does. */
const awayAndBack = async (times) => {
  for (let i = 0; i < times; i++) {
    run("xdotool", "windowminimize", "--sync", windows()[0]);
    await sleep(150);
    run("xdotool", "windowmap", "--sync", run("xdotool", "search", "--class", "anyway-desktop").split("\n").find((w) => /Anyway/.test(run("xdotool", "getwindowname", w))));
    await until("the window back", () => windows().length === 1);
    run("xdotool", "windowactivate", "--sync", windows()[0]);
    await sleep(150);
  }
};

async function main() {
  env.ANYWAY_FAKE_ALERTS = file;
  system("open", "error");
  tell({ title: "Anyway", summary: "2 engines, all well", engines, say: ["Choose an engine"] });
  await until("the bus", () => heard.some((h) => h.ready));
  started.push(spawn("openbox", [], { stdio: "ignore" }));
  await start();
  await until("the line", line);
  ok(JSON.stringify((await line()).slice(1)) === '["Turn on alerts","Not now"]' && /not set up/.test((await line())[0]), `the first start: ${JSON.stringify(await line())}`);
  await awayAndBack(5);
  ok(count("asked") === 0 && !question(), "nobody is asked by itself, and nothing stands over the window");
  ok(/alerts are not set up/.test(title()), `the title says it over an engine's page too: "${title()}"`);
  shoot("alerts-open");

  // The owner's Mac on 2026-12-28: an error, and the settings go on saying that nobody was asked.
  await press("#alerts-press");
  await until("the refusal", async () => /without asking you/.test((await line())?.[0]));
  await awayAndBack(8);
  ok(count("asked") === 1 && !question(), `refused with an error: asked ${count("asked")} time, whatever the person does with the window`);
  ok(/alerts do not show/.test(title()), `and the title says so: "${title()}"`);
  shoot("alerts-refused");
  await js(`document.querySelector('#engines button[data-id="b2"]').click()`);
  await until("the list takes a press", () => log.includes("fake core: choose b2"));
  ok(true, "the window goes on working");
  await again();
  await until("the line", line);
  ok(/without asking you/.test((await line())[0]) && count("asked") === 1, "started again: said, not asked");
  system("open", "no");
  await press("#alerts-press");
  await until("the no", async () => /Alerts are off/.test((await line())?.[0]));
  system("off", "no");
  await awayAndBack(2);
  ok(count("asked") === 2 && !/alerts/.test(title()), `the person says no: said in the line alone ("${title()}")`);
  await press("#alerts-press");
  await until("the settings", () => count("settings") === 1);
  system("allowed", "yes");
  await awayAndBack(1);
  await until("they are on", async () => /Alerts are on/.test((await line())?.[0]));
  ok(count("asked") === 2, "allowed in the system's settings: seen on coming back");

  // Not now.
  writeFileSync(join(env.XDG_CONFIG_HOME, "audio.anyway.desktop/alerts.json"), '"nothing"');
  system("open", "yes");
  await again();
  await until("the line", line);
  await press("#alerts-not");
  await until("not now", async () => (await line())?.length === 2);
  await again();
  await until("the line", line);
  ok(/not turned on/.test((await line())[0]) && !/alerts/.test(title()) && count("asked") === 2, `"Not now" holds over a restart: ${JSON.stringify(await line())}`);
  await press("#alerts-press");
  await until("they are on", async () => /Alerts are on/.test((await line())?.[0]));
  ok(count("asked") === 3, "and is changed in the same place");
  await key("ctrl+q");
}

try {
  await main();
} catch (e) {
  failed.push(e.message);
  console.log(`FAIL ${e.message}\n--- ${JSON.stringify(await line().catch(String))} "${title()}"\n--- said: ${log.slice(-8).join(" | ").slice(0, 900)}`);
} finally {
  await finish();
}
console.log(failed.length === 0 ? "alerts: all passed" : `alerts: ${failed.length} failed`);
process.exit(failed.length === 0 ? 0 : 1);
