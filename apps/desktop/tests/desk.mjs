// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// What tests/live.mjs and tests/hostile.mjs share: a screen and a session bus of their own (Xvfb,
// openbox, dbus-run-session), a browser that only writes down what it is to open, web servers, the
// file the app's stand-in core reads (src/fake.rs), and the desktop's side of the bus.
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

export const HERE = dirname(fileURLToPath(import.meta.url));
if (!process.env.ANYWAY_LIVE) {
  // Bounded, so that a page that fills the app's memory fails its test and not the computer.
  const bound = ["systemd-run", "--user", "--scope", "-q", "-p", "MemoryMax=4G", "-p", "MemorySwapMax=0", "--"];
  const bounded = spawnSync(bound[0], [...bound.slice(1), "true"]).status === 0;
  if (!bounded) console.log("no systemd-run here: the memory is not bounded");
  const all = [...(bounded ? bound : []), "dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1400x1000x24", process.execPath, process.argv[1]];
  const r = spawnSync(all[0], all.slice(1), {
    stdio: "inherit",
    env: { ...process.env, ANYWAY_LIVE: "1", GDK_BACKEND: "x11", WAYLAND_DISPLAY: "" },
  });
  process.exit(r.status ?? 1);
}

export const APP = resolve(process.env.APP ?? "target/debug/anyway-desktop");
export const temp = mkdtempSync(join(tmpdir(), "anyway-live-"));
export const started = [];
export const failed = [];
export const ok = (cond, what) => {
  console.log(`${cond ? "ok  " : "FAIL"} ${what}`);
  if (!cond) failed.push(what);
  return cond;
};
export async function until(what, fn, ms = 15000) {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    try {
      last = await fn();
      if (last) return last;
    } catch (e) {
      last = e;
    }
    await sleep(100);
  }
  throw new Error(`timed out: ${what}${last instanceof Error ? ` (${last.message})` : ""}`);
}
export const run = (cmd, ...args) => spawnSync(cmd, args, { encoding: "utf8" }).stdout.trim();

// --- the browser the app opens for outside links: writes them down
export const bin = join(temp, "bin");
mkdirSync(bin);
export const opened = join(temp, "opened.txt");
writeFileSync(opened, "");
writeFileSync(join(bin, "xdg-open"), `#!/bin/sh\necho "$1" >> ${opened}\n`);
chmodSync(join(bin, "xdg-open"), 0o755);
export const browsed = () => readFileSync(opened, "utf8").split("\n").filter(Boolean);

// --- servers: an engine's page, and somebody else's
export const seen = [];
/** Where the engine's page is served. */
export const at = { engine: "" };
export function serve(name, answer) {
  return new Promise((res) => {
    const s = http.createServer((q, a) => {
      seen.push(`${name} ${q.method} ${q.url}`);
      answer(q, a);
    });
    s.listen(0, "127.0.0.1", () => res({ s, origin: `http://127.0.0.1:${s.address().port}` }));
  });
}
// --- the fake core's file
export const script = join(temp, "core.json");
export const tell = (state) => {
  writeFileSync(`${script}.new`, JSON.stringify(state));
  renameSync(`${script}.new`, script);
};
export const engines = [
  { id: "a1", name: "Stagebox A", state: "ok", ok: true, answers: true, chosen: true },
  { id: "b2", name: "Console & <b>FOH</b>", state: "ok", ok: true, answers: true, here: true },
];
export const page = (visit = 1, more = {}) => ({ title: "Stagebox A", summary: "2 engines, all well", engines, page: [`${at.engine}/`, visit], ...more });
export const lost = (more = {}) => ({
  title: "Stagebox A: not reachable",
  summary: "1 of 2 engines not reachable",
  problem: true,
  engines: [{ ...engines[0], state: "not reachable since 14:02", ok: false, answers: false }, engines[1]],
  say: ["Stagebox A is not reachable", "Not reachable since 14:02. Looking for it."],
  gap: "Nothing was watched from 02:10 to 07:55.",
  ...more,
});

// --- the desktop's side of the bus
export const session = spawn("python3", [join(HERE, "session.py")], { stdio: ["pipe", "pipe", "inherit"] });
started.push(session);
export const heard = [];
createInterface({ input: session.stdout }).on("line", (l) => heard.push(JSON.parse(l)));
export const bus = async (line) => {
  const from = heard.length;
  session.stdin.write(`${line}\n`);
  const a = await until(`the bus answers "${line}"`, () => heard.slice(from).find((h) => "done" in h || "menu" in h || "error" in h));
  if (a.error) throw new Error(a.error);
  return a;
};
export const notices = () => heard.filter((h) => h.notice).map((h) => h.notice);

// --- WebDriver
export const env = {
  ...process.env,
  PATH: `${bin}:${process.env.PATH}`,
  XDG_CONFIG_HOME: join(temp, "config"),
  XDG_DATA_HOME: join(temp, "data"),
  XDG_CACHE_HOME: join(temp, "cache"),
  ANYWAY_FAKE_CORE: script,
  TAURI_WEBVIEW_AUTOMATION: "true",
};
const titled = () => run("xdotool", "search", "--class", "anyway-desktop").split("\n").filter((w) => /Anyway/.test(run("xdotool", "getwindowname", w)));
export const windows = () => run("xdotool", "search", "--onlyvisible", "--class", "anyway-desktop").split("\n").filter(Boolean).filter((w) => /Anyway/.test(run("xdotool", "getwindowname", w)));
export const title = () => run("xdotool", "getwindowname", windows()[0]);
export const state = () => {
  return titled().map((w) => run("xprop", "-id", w, "WM_STATE")).join(" ");
};
export async function key(k) {
  run("xdotool", "windowactivate", "--sync", windows()[0]);
  run("xdotool", "key", k);
}


/** A question of the app's own, beside its window. */
export const question = () => run("xdotool", "search", "--onlyvisible", "--class", "anyway-desktop").split("\n").filter(Boolean).filter((w) => !/Anyway/.test(run("xdotool", "getwindowname", w)) && Number(/Width: (\d+)/.exec(run("xwininfo", "-id", w))?.[1]) > 100)[0];
export async function answer(...keys) {
  run("xdotool", "windowactivate", "--sync", question());
  run("xdotool", "key", ...keys);
}
/** Looks at the picture itself, for whoever reads the test's results. */
export const shoot = (name) => {
  if (process.env.SHOTS) run("import", "-window", "root", join(process.env.SHOTS, `${name}.png`));
};
export async function finish() {
  for (const c of started) c.kill("SIGTERM");
  await sleep(500);
  rmSync(temp, { recursive: true, force: true });
}
