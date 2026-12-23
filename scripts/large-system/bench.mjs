// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// What run.mjs's measurements share: a network namespace of its own, engines, a reader of an
// engine over the page's own AES70 client, and the figures of a process.
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, readlinkSync, rmSync, statSync } from "node:fs";
import os, { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath, pathToFileURL } from "node:url";

import { Peer, sendsOf, newSendPlan, subscriptionsOf, useCore } from "../../page/page.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
export const BIN = resolve(process.env.ANYWAY_ROUTE ?? join(ROOT, "target/release/anyway-route"));
const PAGE = resolve(process.env.PAGE ?? join(ROOT, "tools/anyway-route-cli/page"));
/** The simulated network: engine n is 10.77.0.n, the simulated devices' packets come from SIM. */
export const engineIp = (n) => `10.77.0.${n}`;
export const SIM = "10.77.1.1";
export { sleep, subscriptionsOf, sendsOf };

/**
 * Runs this script again in a user and network namespace of its own: a bridge, with the simulated
 * devices' address on it, and nothing of this computer's networks. Each engine joins it by a
 * pair of virtual interfaces, from a namespace of its own (startEngine). Never returns outside.
 */
export async function isolate() {
  if (process.env.ANYWAY_LARGE_ISOLATED) return;
  const up = [
    "ip link set lo up",
    "ip link add br0 type bridge mcast_snooping 0",
    `ip addr add ${SIM}/16 dev br0`,
    "ip link set br0 up",
    "ip route add 224.0.0.0/4 dev br0",
  ].join(" && ");
  const child = spawn("unshare", ["--user", "--map-root-user", "--net", "sh", "-c", `${up} && exec "$0" "$@"`, process.execPath, ...process.execArgv, ...process.argv.slice(1)], {
    stdio: "inherit",
    env: { ...process.env, ANYWAY_LARGE_ISOLATED: "1" },
  });
  for (const s of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(s, () => child.kill(s));
  const [code, signal] = await new Promise((res) => child.on("exit", (c, s) => res([c, s])));
  process.exit(code ?? 128 + (os.constants.signals[signal] ?? 0));
}

export const temp = mkdtempSync(join(process.env.LARGE_TEMP ?? tmpdir(), "route-large-"));
const started = [];
/** Stops everything this run started, and removes its folder. */
export function cleanUp() {
  for (const c of started) c.kill("SIGKILL");
  if (!process.env.LARGE_KEEP) rmSync(temp, { recursive: true, force: true });
}
process.on("exit", cleanUp);
for (const s of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(s, () => process.exit(1));
export const track = (child) => (started.push(child), child);

export async function until(what, fn, ms = 60_000, every = 100) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(every);
  }
}

/** Engine `n`, on 10.77.0.n, with its state in a folder of its own. */
export async function startEngine(n, name, extra = []) {
  const dir = join(temp, `engine-${n}`);
  mkdirSync(dir, { recursive: true });
  const args = ["run", "--interface", engineIp(n), "--web", "8080", "--ptp", "never", "--card", "null", "--state-dir", dir, ...(process.env.SERVE ? ["--page", process.env.SERVE] : []), "--log-dir", join(dir, "log"), "--name", name, ...extra];
  // A computer of its own: a network interface, with one address, and a host name.
  const start = [
    "read go",
    "ip link set lo up",
    `ip addr add ${engineIp(n)}/16 dev e${n}`,
    `ip link set e${n} up`,
    `ip route add 224.0.0.0/4 dev e${n}`,
    `exec python3 -c 'import os, socket, sys; socket.sethostname("rack-${n}"); os.execv(sys.argv[1], sys.argv[1:])' "$0" "$@"`,
  ].join(" && ");
  const child = track(spawn("unshare", ["--net", "--uts", "sh", "-c", start, BIN, ...args], { stdio: ["pipe", "pipe", "pipe"] }));
  await until(`a namespace for ${name}`, () => readlinkSync(`/proc/${child.pid}/ns/net`) !== readlinkSync("/proc/self/ns/net"));
  for (const c of [`link add v${n} type veth peer name e${n} netns ${child.pid}`, `link set v${n} master br0 up`]) {
    const r = spawnSync("ip", c.split(" "), { encoding: "utf8" });
    if (r.status !== 0) throw new Error(`ip ${c}: ${r.stderr}`);
  }
  child.stdin.end("go\n");
  const e = { n, name, dir, child, ws: `ws://${engineIp(n)}:8080/`, url: `http://${engineIp(n)}:8080/`, log: "" };
  const keep = (d) => (e.log = (e.log + d).slice(-200_000));
  child.stdout.on("data", keep);
  child.stderr.on("data", keep);
  await until(`${name} serving (${BIN})`, () => {
    if (child.exitCode !== null) throw new Error(`${name} ended: ${e.log}`);
    return e.log.includes(`${engineIp(n)}:8080`);
  });
  return e;
}

/** Waits for an engine to end, asked to. */
export async function stopEngine(e, signal = "SIGTERM") {
  const gone = new Promise((res) => e.child.once("exit", res));
  e.child.kill(signal);
  await gone;
}

let glue = null;
async function loadGlue() {
  if (glue) return glue;
  const g = await import(pathToFileURL(join(PAGE, "anyway_control_web.js")).href);
  const first = await g.default({ module_or_path: readFileSync(join(PAGE, "anyway_control_web_bg.wasm")) });
  const rest = new WebAssembly.Module(readFileSync(join(PAGE, "anyway_control_web_rest.wasm")));
  new WebAssembly.Instance(rest, { [WebAssembly.Module.imports(rest)[0].module]: first });
  useCore(g);
  return (glue = g);
}

/** The page's own client on an engine; `listed` says when each device was first and last in its list. */
export async function reader(engine) {
  const g = await loadGlue();
  const listed = new Map(); // name -> {from, to}; `to` null while it is listed
  const peer = new Peer({
    url: engine.ws,
    glue: g,
    WebSocketImpl: WebSocket,
    now: () => performance.now(),
    onChange: () => {
      if (peer.devicesFound === peer.lastFound) return;
      peer.lastFound = peer.devicesFound;
      const now = performance.now();
      const names = new Set((peer.devicesFound ?? []).map((d) => d.name));
      for (const n of names) if (!listed.has(n) || listed.get(n).to !== null) listed.set(n, { from: now, to: null });
      for (const [n, l] of listed) if (l.to === null && !names.has(n)) l.to = now;
    },
  });
  peer.listed = listed;
  peer.start();
  await until(`a session with ${engine.name}`, () => peer.reachable && peer.endpoints && peer.states && peer.devicesFound);
  return peer;
}

/** Subscribes `peer`'s engine to stream `name`, its channel 1 on output `output`. */
export function subscribe(peer, name, output = 1) {
  const text = `anyway-route-stream 1\nname: ${name}\n`;
  return peer.call("AddEndpoint", [
    {
      IDInternal: 0,
      IDExternal: [],
      Direction: 1,
      UserLabel: "",
      NetworkAssignmentIDs: [],
      StreamModeCapabilityIDs: [],
      ClockONo: 0,
      ChannelMapDynamic: true,
      ChannelMap: [[1, { Direction: 2, Index: output }]],
      AlignmentLevel: 0,
      CurrentStreamMode: { FrameFormat: 0, EncodingType: "", SamplingRate: 0, ChannelCount: 0, PacketTime: 0 },
      SecurityType: 0,
      StreamCastMode: 0,
      AdaptationData: Array.from(new TextEncoder().encode(text)),
      RedundantSetID: 0,
    },
    "Running",
  ]);
}

/** Makes a send of inputs 1 and 2 named `name`. */
export async function addSend(peer, name) {
  const plan = newSendPlan(peer, name, [1, 2]);
  if (plan.error) throw new Error(plan.error);
  for (const op of plan.ops) await peer.call(op.method, op.args);
}

const TICK = 100; // USER_HZ
/** A process's memory (KiB), CPU seconds so far, threads and open files. */
export function figures(pid) {
  const status = readFileSync(`/proc/${pid}/status`, "utf8");
  const field = (k) => Number(status.match(new RegExp(`^${k}:\\s+(\\d+)`, "m"))[1]);
  const stat = readFileSync(`/proc/${pid}/stat`, "utf8").split(") ")[1].split(" ");
  return { rss: field("VmRSS"), anon: field("RssAnon"), peak: field("VmHWM"), cpu: (Number(stat[11]) + Number(stat[12])) / TICK, threads: field("Threads"), files: readdirSync(`/proc/${pid}/fd`).length, at: performance.now() };
}
/** The CPU a process used between two `figures`, in percent of one core. */
export const cpuBetween = (a, b) => (100 * (b.cpu - a.cpu)) / ((b.at - a.at) / 1000);

/** Every file in an engine's folder with its size in bytes. */
export function disk(dir) {
  const out = {};
  const walk = (d, p) => {
    for (const f of existsSync(d) ? readdirSync(d) : []) {
      const s = statSync(join(d, f));
      if (s.isDirectory()) walk(join(d, f), `${p}${f}/`);
      else out[p + f] = s.size;
    }
  };
  walk(dir, "");
  return out;
}

export const quantile = (list, q) => {
  const s = [...list].sort((a, b) => a - b);
  return s.length ? s[Math.min(s.length - 1, Math.floor(q * s.length))] : NaN;
};
/** Median, 95th percentile and most, in seconds, of times in ms. */
export const spread = (ms) => `median ${(quantile(ms, 0.5) / 1000).toFixed(1)} s, 95 % ${(quantile(ms, 0.95) / 1000).toFixed(1)} s, most ${(Math.max(...ms) / 1000).toFixed(1)} s (${ms.length})`;

/** What a subscription counted: lost, late, gaps played, resyncs, and its state. */
export async function audio(peer, id) {
  const m = await fetch(peer.metricsAt).then((r) => r.text());
  const v = (k) => Number(m.match(new RegExp(`^anyway_route_subscription_${k}\\{[^}]*subscription="${id}"[^}]*\\} (\\S+)`, "m"))?.[1] ?? NaN);
  return { received: v("packets_received_total"), lost: v("packets_lost_total"), late: v("packets_late_total"), resyncs: v("resyncs_total"), dropouts: v("dropouts_total"), silence: v("dropout_seconds_total"), missing: v("missing_total") };
}
export const less = (a, b) => Object.fromEntries(Object.keys(b).map((k) => [k, Math.round((b[k] - a[k]) * 1000) / 1000]));
