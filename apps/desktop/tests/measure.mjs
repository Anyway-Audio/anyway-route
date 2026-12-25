// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// What the whole app costs on Linux, the web engine's processes included, beside one real engine
// on loopback: size, start, memory (PSS, so that shared libraries count once), processor.
//
//   APP=target/release/anyway-desktop ANYWAY_ROUTE=../../target/release/anyway-route \
//     node tests/measure.mjs
//
// On a screen of its own (Xvfb) nothing is drawn by a graphics card: say so beside the numbers.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import os, { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

if (!process.env.ANYWAY_MEASURE) {
  const net = "ip link set lo up && ip link set lo multicast on && ip route add 224.0.0.0/4 dev lo";
  const r = spawnSync("unshare", ["-rn", "sh", "-c", `${net} && exec dbus-run-session -- xvfb-run -a -s "-screen 0 1920x1080x24" "$0" "$@"`, process.execPath, fileURLToPath(import.meta.url)], {
    stdio: ["ignore", "inherit", "ignore"],
    env: { ...process.env, ANYWAY_MEASURE: "1", GDK_BACKEND: "x11", WAYLAND_DISPLAY: "", WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS: "1" },
  });
  process.exit(r.status ?? 1);
}

const APP = resolve(process.env.APP ?? "target/release/anyway-desktop");
const ENGINE = resolve(process.env.ANYWAY_ROUTE ?? "../../target/release/anyway-route");
const SECONDS = Number(process.env.SECONDS_IDLE) || 60;
const temp = mkdtempSync(join(tmpdir(), "anyway-measure-"));
const env = { ...process.env, XDG_CONFIG_HOME: join(temp, "c"), XDG_DATA_HOME: join(temp, "d"), XDG_CACHE_HOME: join(temp, "e") };
const run = (cmd, ...args) => spawnSync(cmd, args, { encoding: "utf8" }).stdout.trim();

function tree(pid) {
  const parent = new Map();
  for (const d of readdirSync("/proc")) {
    if (!/^\d+$/.test(d)) continue;
    try {
      const s = readFileSync(`/proc/${d}/stat`, "utf8");
      parent.set(Number(d), Number(s.slice(s.lastIndexOf(")") + 2).split(" ")[1]));
    } catch {
      // gone meanwhile
    }
  }
  const all = [pid];
  for (let i = 0; i < all.length; i++) for (const [p, of] of parent) if (of === all[i]) all.push(p);
  return all;
}
const name = (p) => readFileSync(`/proc/${p}/comm`, "utf8").trim();
const pss = (p) => Number(/^Pss:\s+(\d+)/m.exec(readFileSync(`/proc/${p}/smaps_rollup`, "utf8"))[1]) / 1024;
const ticks = (p) => {
  const s = readFileSync(`/proc/${p}/stat`, "utf8");
  const f = s.slice(s.lastIndexOf(")") + 2).split(" ");
  return Number(f[11]) + Number(f[12]);
};
const pages = () => run("ss", "-Htn", "state", "established", "sport", "=", ":8080").length > 0;
const window_ = () => run("xdotool", "search", "--onlyvisible", "--name", "Anyway$");

async function cost(pid, what) {
  const all = tree(pid);
  const before = new Map(all.map((p) => [p, ticks(p)]));
  const t = performance.now();
  await sleep(SECONDS * 1000);
  const s = (performance.now() - t) / 1000;
  const each = all.map((p) => ({ n: name(p), mb: pss(p), cpu: (100 * (ticks(p) - before.get(p))) / 100 / s }));
  const sum = (k) => each.reduce((a, e) => a + e[k], 0);
  console.log(`${what}: ${sum("mb").toFixed(0)} MB, ${sum("cpu").toFixed(2)} % of one core over ${SECONDS} s`);
  for (const e of each) console.log(`    ${e.n}: ${e.mb.toFixed(0)} MB, ${e.cpu.toFixed(2)} %`);
}

const kill = [];
try {
  console.log(`${os.cpus()[0].model}, ${os.cpus().length} threads, load ${os.loadavg()[0].toFixed(1)}; WebKitGTK ${run("pkg-config", "--modversion", "webkit2gtk-4.1")}`);
  console.log(`program: ${(statSync(APP).size / 1e6).toFixed(1)} MB`);
  const e = spawn(ENGINE, ["run", "--interface", "127.0.0.1", "--patch", join(temp, "patch.toml"), "--name", "Stagebox A", "--device", "alsa:null", "--input-device", "alsa:null", "--send-on-wifi", "--send-own-clock", "--no-announce"], { stdio: "ignore", env });
  kill.push(e, spawn("openbox", [], { stdio: "ignore" }));
  await sleep(3000);
  let app;
  for (let i = 0; i < 5; i++) {
    if (app) {
      app.kill("SIGTERM");
      await sleep(1500);
    }
    const t = performance.now();
    app = spawn(APP, [], { stdio: "ignore", env });
    let shown = 0;
    while (!shown || !pages()) {
      if (!shown && window_()) shown = performance.now() - t;
      if (performance.now() - t > 30000) throw new Error("no page within 30 s");
      await sleep(10);
    }
    console.log(`start ${i + 1}: window after ${shown.toFixed(0)} ms, the engine's page live after ${(performance.now() - t).toFixed(0)} ms`);
  }
  kill.push(app);
  await sleep(10000);
  await cost(app.pid, "window open on the engine's page");
  run("xdotool", "windowminimize", window_().split("\n")[0]);
  await sleep(3000);
  await cost(app.pid, "window minimized");
} catch (e) {
  console.log(`failed: ${e.message}`);
  process.exitCode = 1;
} finally {
  for (const c of kill) c.kill("SIGKILL");
  await sleep(300);
  rmSync(temp, { recursive: true, force: true });
}
process.exit();
