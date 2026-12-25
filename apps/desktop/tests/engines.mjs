// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The app with its real core and real engines, on Linux, in a network namespace (loopback only), a
// screen and a session bus of its own: found, lost, back, another device at its address, and the
// app killed while the engine goes on.
//
//   APP=target/debug/anyway-desktop ANYWAY_ROUTE=../../target/debug/anyway-route \
//     node tests/engines.mjs
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
if (!process.env.ANYWAY_ENGINES) {
  const net = "ip link set lo up && ip link set lo multicast on && ip route add 224.0.0.0/4 dev lo";
  const r = spawnSync("unshare", ["-rn", "sh", "-c", `${net} && exec dbus-run-session -- xvfb-run -a -s "-screen 0 1400x1000x24" "$0" "$@"`, process.execPath, fileURLToPath(import.meta.url)], {
    stdio: "inherit",
    // In a user namespace of the test's own the web engine's sandbox cannot be set up again.
    env: { ...process.env, ANYWAY_ENGINES: "1", GDK_BACKEND: "x11", WAYLAND_DISPLAY: "", WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS: "1" },
  });
  process.exit(r.status ?? 1);
}

const APP = resolve(process.env.APP ?? "target/debug/anyway-desktop");
const ENGINE = resolve(process.env.ANYWAY_ROUTE ?? "../../target/debug/anyway-route");
const temp = mkdtempSync(join(tmpdir(), "anyway-engines-"));
const started = [];
let failures = 0;
const ok = (cond, what) => {
  console.log(`${cond ? "ok  " : "FAIL"} ${what}`);
  if (!cond) failures += 1;
};
async function until(what, fn, ms = 30000) {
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
const run = (cmd, ...args) => spawnSync(cmd, args, { encoding: "utf8" }).stdout.trim();
const start = (cmd, args, env = {}) => {
  const c = spawn(cmd, args, { env: { ...process.env, ...env }, stdio: ["pipe", "pipe", "pipe"] });
  c.log = [];
  for (const s of [c.stdout, c.stderr]) createInterface({ input: s }).on("line", (l) => c.log.push(l));
  started.push(c);
  return c;
};

function engine(name, folder = name) {
  mkdirSync(join(temp, folder), { recursive: true });
  return start(ENGINE, ["run", "--interface", "127.0.0.1", "--port", "65000", "--web", "8080", "--patch", join(temp, folder, "patch.toml"), "--name", name, "--device", "alsa:null", "--input-device", "alsa:null", "--send-on-wifi", "--send-own-clock", "--no-announce"]);
}

const session = start("python3", [join(HERE, "session.py")]);
const heard = () => session.log.map((l) => JSON.parse(l));
const notices = () => heard().filter((h) => h.notice).map((h) => `${h.notice.title} | ${h.notice.body}`);
const bus = async (line) => {
  const from = session.log.length;
  session.stdin.write(`${line}\n`);
  return until(line, () => heard().slice(from).find((h) => h.done || h.menu || h.error));
};
const window_ = () => run("xdotool", "search", "--onlyvisible", "--class", "anyway-desktop").split("\n").find((w) => w && /Anyway/.test(run("xdotool", "getwindowname", w)));
const title = () => (window_() ? run("xdotool", "getwindowname", window_()) : "");
const shot = (name) => process.env.SHOTS && run("import", "-window", "root", join(process.env.SHOTS, `${name}.png`));
// What the engine's page asked it for says that the page is in the window: its WebSocket.
const pages = () => run("ss", "-Htn", "state", "established", "sport", "=", ":8080").split("\n").filter(Boolean).length;

try {
  await until("the bus", () => heard().some((h) => h.ready));
  start("openbox", []);
  await bus("tray on");
  const env = { XDG_CONFIG_HOME: join(temp, "config"), XDG_DATA_HOME: join(temp, "data"), XDG_CACHE_HOME: join(temp, "cache") };
  let app = start(APP, [], env);
  await until("a window", window_);
  await sleep(1500);
  shot("looking");
  ok(title() === "Anyway", `with no engine: "${title()}"`);

  let a = engine("Stagebox A");
  await until("the engine's page", () => title().startsWith("Stagebox A") && pages() > 0);
  ok(true, `this computer's own engine is found and its page opens by itself: "${title()}"`);
  await sleep(3000);
  shot("page");
  const menu = async () => (await bus("menu")).menu.map((e) => e.label ?? "-");
  console.log(`     tray: ${JSON.stringify(await menu())}`);

  // Killed: the connection breaks at once.
  let t = Date.now();
  a.kill("SIGKILL");
  await until("lost in the window", () => pages() === 0 && title() !== "Stagebox A – Anyway" || (notices().length > 0), 40000).catch(() => {});
  await until("a notification", () => notices().length === 1, 40000);
  ok(true, `the engine is killed: one notification after ${((Date.now() - t) / 1000).toFixed(1)} s: ${notices()[0]}`);
  await sleep(500);
  shot("lost");
  console.log(`     tray: ${JSON.stringify(await menu())}; window: "${title()}"`);
  t = Date.now();
  a = engine("Stagebox A");
  await until("back", () => pages() > 0, 40000);
  console.log(`     its page again after ${((Date.now() - t) / 1000).toFixed(1)} s`);
  await until("the notification", () => notices().length === 2, 60000);
  ok(true, `back: ${notices()[1]}`);

  // Silent, as when a cable is pulled: nothing closes the connection.
  t = Date.now();
  a.kill("SIGSTOP");
  await until("a notification", () => notices().length === 3, 60000);
  ok(Date.now() - t < 15000, `the engine falls silent: said after ${((Date.now() - t) / 1000).toFixed(1)} s: ${notices()[2]}`);
  a.kill("SIGKILL");

  // Another device at the address.
  const b = engine("Console");
  await sleep(6000);
  shot("another");
  ok(!title().startsWith("Console") && pages() === 0, `another device at its address is not taken for it: "${title()}"`);
  console.log(`     tray: ${JSON.stringify(await menu())}`);
  b.kill("SIGKILL");
  a = engine("Stagebox A");
  await until("back", () => title().startsWith("Stagebox A") && pages() > 0, 60000);

  // The app is killed: the engine goes on.
  app.kill("SIGKILL");
  await sleep(1000);
  ok(a.exitCode === null && a.signalCode === null, "the app is killed: the engine goes on");
  app = start(APP, [], env);
  await until("the engine's page", () => title().startsWith("Stagebox A") && pages() > 0);
  ok(true, "the next start goes to the engine remembered");
  await sleep(2000);
  ok(notices().length === 4, `${notices().length} notifications in all: ${JSON.stringify(notices())}`);
} catch (e) {
  failures += 1;
  console.log(`FAIL ${e.message}`);
  shot("failed");
  for (const c of started) console.log(`--- ${c.spawnfile}: ${c.log.slice(-6).join(" | ").slice(0, 700)}`);
} finally {
  for (const c of started) c.kill("SIGKILL");
  await sleep(300);
  rmSync(temp, { recursive: true, force: true });
}
console.log(failures === 0 ? "engines: all passed" : `engines: ${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
