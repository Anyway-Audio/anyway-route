// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The routing page end to end, on this computer's loopback: three engines
// (anyway-route run, sound devices that discard and give silence), the page
// built by scripts/page.sh and served by the first, a headless Chrome
// driven over the DevTools protocol or a headless Firefox over WebDriver
// BiDi, and every route made, moved and removed checked by reading the
// engines' AES70 state over a connection of its own.
//
//   CHROME=<chrome or chrome-headless-shell> | FIREFOX=<firefox> \
//   ANYWAY_ROUTE=target/debug/anyway-route \
//   PAGE=target/page \
//   [DEVICE=alsa:null] [SCREENSHOTS=<dir>] [E2E_PATIENCE=<n>] \
//   node page/tests/e2e.mjs
//
// DEVICE is the output and input device the engines open (`anyway-route
// devices` lists them): one that plays nothing, as ALSA's "null" on Linux.
// Loopback carries no DNS-SD, so the page is given the other two engines in
// its address (`?engine=`), and they are started with `--allow-page` naming
// the serving engine's page (which no DNS-SD finds for them either). Stops
// only what it started.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync, existsSync, readlinkSync } from "node:fs";
import os, { tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import net from "node:net";
import { randomBytes } from "node:crypto";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath, pathToFileURL } from "node:url";

import { PRESS_SETTLE_MS, Peer, enablePlan, newSendPlan, newSubscription, normalUrl, outputColKey, portCountPlan, portsOf, sendNamePlan, sendsOf, subscriptionsOf, useCore } from "../page.mjs";
import { crossings } from "./e2e-crossing.mjs";
import { latency } from "./e2e-latency.mjs";
import { hands } from "./e2e-hands.mjs";
import { clearPictures, danteOut, onDemand } from "./e2e-lines.mjs";
import { danteSource, descriptions } from "./e2e-source.mjs";
import { replaceComputer } from "./e2e-replace.mjs";
import { joinNetworks } from "./e2e-networks.mjs";
import { takePictures, takes, undoes, savedSets } from "./e2e-take.mjs";
import { readyCheck } from "./e2e-ready.mjs";
import { oneReport } from "./e2e-report.mjs";
import { versionsKnown } from "./e2e-updates.mjs";
import { otherLanguages } from "./e2e-words.mjs";

// On Linux the whole test runs in a network namespace of its own (unshare: a user and a network
// namespace, loopback only), so that nothing on this computer's networks, an engine running here
// for real included, reaches the engines or the page: --no-announce keeps multicast DNS out, but
// SAP announcements sent on this computer still reach a socket on loopback. Where unshare is not
// allowed the test stops; E2E_SHARED_NETWORK=1 runs it on the shared network anyway.
if (process.platform === "linux" && !process.env.ANYWAY_E2E_ISOLATED && process.env.E2E_SHARED_NETWORK !== "1") {
  const up = "ip link set lo up && ip link set lo multicast on && ip route add 224.0.0.0/4 dev lo";
  const ns = ["--user", "--map-root-user", "--net", "--mount", "sh", "-c"];
  // Tried first, so that a system that does not allow it is told apart from a test that fails.
  const probe = spawnSync("unshare", [...ns, up], { stdio: ["ignore", "ignore", "pipe"] });
  if (probe.error || probe.status !== 0) {
    const why = probe.error?.message ?? (String(probe.stderr ?? "").trim() || `exit ${probe.status ?? probe.signal}`);
    console.error(`cannot isolate the test in a network namespace (${why}); E2E_SHARED_NETWORK=1 runs it on the shared network`);
    process.exit(2);
  }
  const child = spawn("unshare", [...ns, `${up} && exec "$0" "$@"`, process.execPath, ...process.execArgv, ...process.argv.slice(1)], {
    stdio: "inherit",
    env: { ...process.env, ANYWAY_E2E_ISOLATED: "1" },
  });
  // A stop asked of this one goes to the run inside, which stops what it started.
  for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(sig, () => child.kill(sig));
  const [code, signal] = await new Promise((res) => child.on("exit", (c, sg) => res([c, sg])));
  process.exit(code ?? 128 + (signal ? (os.constants.signals[signal] ?? 0) : 0));
}
const ISOLATED = Boolean(process.env.ANYWAY_E2E_ISOLATED);

const CHROME = process.env.CHROME;
const FIREFOX = process.env.FIREFOX;
// Another program that shows the page: a module whose `start` gives what startChrome does (the
// desktop app's window: apps/desktop/tests/page.sh).
const DRIVER = process.env.DRIVER;
const BIN = resolve(process.env.ANYWAY_ROUTE ?? "target/debug/anyway-route");
const PAGE = resolve(process.env.PAGE ?? "target/page");
const DEVICE = process.env.DEVICE ?? "alsa:null";
const SHOTS = process.env.SCREENSHOTS ?? "";
const SHOT_NAME = FIREFOX ? "routing-page-v2-firefox" : "routing-page-v2";
if ([CHROME, FIREFOX, DRIVER].filter(Boolean).length !== 1) {
  console.error("name one browser to drive: CHROME (Chrome or chrome-headless-shell), FIREFOX or DRIVER");
  process.exit(2);
}
for (const f of [BIN, join(PAGE, "index.html"), join(PAGE, "anyway_control_web_bg.wasm"), join(PAGE, "anyway_control_web_rest.wasm")]) {
  if (!existsSync(f)) {
    console.error(`missing: ${f}`);
    process.exit(2);
  }
}

const started = [];
let current = null; // the Chrome being driven, for a dump when a step fails
const temp = mkdtempSync(join(tmpdir(), "route-page-e2e-"));
let failures = 0;
const ok = (cond, what) => {
  console.log(`${cond ? "ok  " : "FAIL"} ${what}`);
  if (!cond) failures += 1;
  return cond;
};

function freePort(at = "127.0.0.1") {
  return new Promise((res, rej) => {
    const s = net.createServer();
    s.listen(0, at, () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
    s.on("error", rej);
  });
}

// A free loopback port in 49152 to 65535: the range AES70-3-2024 8.4.3.1.1 holds the engine's
// OCP.1 listener to (the system's own pick may be below it).
async function freeDynamicPort() {
  for (let i = 0; i < 200; i++) {
    const want = 49152 + Math.floor(Math.random() * 16384);
    const ok = await new Promise((res) => {
      const s = net.createServer();
      s.once("error", () => res(false));
      s.listen(want, "127.0.0.1", () => s.close(() => res(true)));
    });
    if (ok) return want;
  }
  throw new Error("no free port in 49152 to 65535");
}

// E2E_PATIENCE=<n> waits n times as long for each step: for a machine busy with other work,
// where the engines take longer to play than the waits below allow. What is checked is the same.
const PATIENCE = Math.max(1, Number(process.env.E2E_PATIENCE) || 1);
async function until(what, fn, ms = 15000) {
  const end = Date.now() + ms * PATIENCE;
  let last;
  while (Date.now() < end) {
    try {
      last = await fn();
      if (last) return last;
    } catch (e) {
      last = e;
    }
    await sleep(200);
  }
  throw new Error(`timed out: ${what}${last instanceof Error ? ` (${last.message})` : ""}`);
}

// --- the engines

/** A patch with no outputs and no inputs, and no default send to make: an engine with no sound device, as on a Pi with no sound card. */
const BARE_PATCH = (label) =>
  `version = 3\nname = "Engine ${label}"\noutputs = []\ninputs = []\ndefault_send_decided = true\nlast_id = 0\nsubscription = []\nsend = []\n`;

/** The engines that ended without the test ending them, for the failure's report. */
const gone = [];
async function startEngine(label, extra = [], web = null, { sound = true, name = `Engine ${label}`, at = "127.0.0.1", again = false, host = "", wire = "e2e1" } = {}) {
  const port = await freeDynamicPort();
  mkdirSync(join(temp, label), { recursive: true });
  // No sound device: a device no computer has, and a patch that has none either.
  // `again`: started before, it goes on with the patch it kept.
  if (!sound && !again) writeFileSync(join(temp, label, "patch.toml"), BARE_PATCH(label));
  const device = sound ? DEVICE : "anyway-e2e-no-such-device";
  web = web ?? (await freePort());
  const args = [
    "run",
    "--interface",
    at,
    "--port",
    String(port),
    "--web",
    String(web),
    // A folder each: an engine keeps its device ID beside its patch file.
    "--patch",
    join(temp, label, "patch.toml"),
    "--name",
    name,
    "--device",
    device,
    "--input-device",
    device,
    // Nothing announced to, or found on, the real network: the page sees these three only. (An
    // engine at another address is on a cable of the test's own, and does all that it does.)
    ...(at === "127.0.0.1" ? ["--send-on-wifi", "--send-own-clock", "--no-announce"] : []),
    ...extra,
  ];
  // With `host`, on a computer of its own: a name, and a network at the far end of the test's cable (`wire`).
  const there = `hostname ${host} && ip link set lo up && until ip link set eth0 up 2>/dev/null; do sleep 0.05; done && ip addr add ${at}/24 dev eth0 && ip route add 224.0.0.0/4 dev eth0 && exec "$0" "$@"`;
  const [bin, before] = host ? ["unshare", ["--net", "--uts", "sh", "-c", there, BIN]] : [BIN, []];
  const child = spawn(bin, [...before, ...args], { stdio: ["ignore", "pipe", "pipe"] });
  if (host) {
    const net = (pid) => readlinkSync(`/proc/${pid}/ns/net`);
    await until("a network of its own", () => net(child.pid) !== net("self"));
    spawnSync("ip", ["link", "set", wire, "netns", String(child.pid), "name", "eth0"], { stdio: "inherit" });
  }
  started.push(child);
  let log = "";
  child.stdout.on("data", (d) => (log += d));
  child.stderr.on("data", (d) => (log += d));
  const e = { label, port, web, child, ws: `ws://${at}:${web}/`, log: () => log };
  // An engine that goes by itself (not stopped by the test) is said when a step fails.
  child.on("exit", (code, signal) => {
    if (!child.stoppedByTest) gone.push(`engine ${label} went by itself (${signal ?? `exit ${code}`}): ${log.trim().split("\n").slice(-4).join(" | ").slice(-600)}`);
  });
  // With the page, or (--no-page) with its WebSocket alone.
  await until(`engine ${label} serving`, () => log.includes(`web: http://${at}:${web}/`) || log.includes(`ws://${at}:${web}/ (no routing page here)`), 20000);
  return e;
}

// --- a checker: the page's own Peer over its own WebSocket

const glue = await import(pathToFileURL(join(PAGE, "anyway_control_web.js")).href);
// Both parts of the module at once (the page under test loads the second on demand).
const firstPart = await glue.default({ module_or_path: readFileSync(join(PAGE, "anyway_control_web_bg.wasm")) });
{
  const part = new WebAssembly.Module(readFileSync(join(PAGE, "anyway_control_web_rest.wasm")));
  new WebAssembly.Instance(part, { [WebAssembly.Module.imports(part)[0].module]: firstPart });
}
useCore(glue);

async function checker(engine) {
  const peer = new Peer({
    url: engine.ws,
    glue,
    WebSocketImpl: WebSocket,
    now: () => performance.now(),
    onChange: () => {},
  });
  peer.start();
  await until(`checker on ${engine.label}`, () => peer.reachable && peer.endpoints && peer.states !== null && !peer.snapshot().endpointsStale).catch((e) => {
    const { reachable, link, endpoints, states } = peer.snapshot();
    throw new Error(`${e.message}: ${JSON.stringify({ reachable, link, endpoints: Boolean(endpoints), states: Boolean(states), unread: [...peer.unread] })}; ${engine.log().trim().split("\n").slice(-6).join(" | ")}`);
  });
  return peer;
}

/**
 * A send named `name` of inputs 1 and 2, made as the page's device view makes one, on an engine
 * with no endpoint yet: its ID is 1. An engine on a sound device makes no default send of the
 * device's inputs (on a laptop, its microphone), so a test that wants one makes it.
 */
async function firstSend(peer, name) {
  const plan = newSendPlan(peer, name, [1, 2]);
  if (plan.error) throw new Error(`${name}: ${plan.error}`);
  for (const op of plan.ops) await peer.call(op.method, op.args);
  await until(`the send ${name}`, () => sendsOf(peer.snapshot()).find((x) => x.id === 1)?.name === name);
}

const MARKUP = 'Not on <b>air</b> <img src=x onerror="alert(1)">';

/** A new subscription to `name` on the given outputs. */
function subscription(name, map) {
  return {
    IDInternal: 0,
    IDExternal: [],
    Direction: 1,
    UserLabel: "",
    NetworkAssignmentIDs: [],
    StreamModeCapabilityIDs: [],
    ClockONo: 0,
    ChannelMapDynamic: true,
    ChannelMap: map,
    AlignmentLevel: 0,
    CurrentStreamMode: { FrameFormat: 0, EncodingType: "", SamplingRate: 0, ChannelCount: 0, PacketTime: 0 },
    SecurityType: 0,
    StreamCastMode: 0,
    AdaptationData: Array.from(new TextEncoder().encode(`anyway-route-stream 1\nname: ${name}\n`)),
    RedundantSetID: 0,
  };
}

// --- Chrome over the DevTools protocol

/**
 * The browser's connection closed: what still waits for an answer is told so, with the code and the
 * reason, or the run would wait for good.
 */
function tellClosed(ws, waiting, who) {
  const opened = Date.now();
  ws.onerror = (ev) => ws.closing || console.log(`--- the connection to ${who}, ${Math.round((Date.now() - opened) / 1000)} s after it opened: ${ev.message ?? ""} ${ev.error?.cause ?? ev.error ?? ""}`);
  ws.onclose = (ev) => {
    const why = `the connection to ${who} closed (${ev.code}${ev.reason ? `: ${ev.reason}` : ""})`;
    if (!ws.closing) console.log(`--- ${why}, ${Math.round((Date.now() - opened) / 1000)} s after it opened, ${waiting.size} unanswered: ${[...waiting.values()].map((w) => w.asked ?? "").join(" | ")}`);
    for (const w of waiting.values()) w.rej(new Error(why));
    waiting.clear();
  };
}
/**
 * A WebSocket to Firefox, as much of one as BiDi needs (RFC 6455). Not Node's own: that one
 * (undici 6.29.1, Node 22.23.4) runs out of random masks at the 4,098th message its process sends
 * and masks with 0 from then on, and Firefox closes a connection at such a frame. Chrome and the
 * engines take it.
 */
class Wire {
  readyState = WebSocket.CONNECTING;
  constructor(port, path) {
    let read = Buffer.alloc(0);
    let parts = [];
    const s = (this.socket = net.connect(port, "127.0.0.1", () =>
      s.write(`GET ${path} HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: ${randomBytes(16).toString("base64")}\r\nSec-WebSocket-Version: 13\r\n\r\n`),
    ));
    s.on("error", (e) => this.onerror?.(e));
    s.on("close", () => {
      this.readyState = WebSocket.CLOSED;
      this.onclose?.({ code: 1006, reason: "" });
    });
    s.on("data", (d) => {
      read = Buffer.concat([read, d]);
      if (this.readyState === WebSocket.CONNECTING) {
        const end = read.indexOf("\r\n\r\n");
        if (end < 0) return;
        if (!read.toString("latin1", 0, 12).endsWith("101")) return s.destroy(new Error("no WebSocket there"));
        read = read.subarray(end + 4);
        this.readyState = WebSocket.OPEN;
        this.onopen?.();
      }
      for (;;) {
        if (read.length < 2) return;
        const short = read[1] & 127;
        const head = short === 126 ? 4 : short === 127 ? 10 : 2;
        if (read.length < head) return;
        const size = short === 126 ? read.readUInt16BE(2) : short === 127 ? Number(read.readBigUInt64BE(2)) : short;
        if (read.length < head + size) return;
        const [first, body] = [read[0], read.subarray(head, head + size)];
        read = read.subarray(head + size);
        const kind = first & 15;
        if (kind === 8) return s.end();
        if (kind === 9) this.frame(10, body);
        if (kind > 2) continue;
        parts.push(body);
        if (!(first & 128)) continue;
        const data = Buffer.concat(parts).toString();
        parts = [];
        this.onmessage?.({ data });
      }
    });
  }
  frame(kind, body) {
    const size = body.length;
    const head = Buffer.alloc(size < 126 ? 2 : size < 65536 ? 4 : 10);
    head[0] = 128 | kind;
    head[1] = 128 | (size < 126 ? size : size < 65536 ? 126 : 127);
    if (head.length === 4) head.writeUInt16BE(size, 2);
    if (head.length === 10) head.writeBigUInt64BE(BigInt(size), 2);
    // Never 0: Firefox takes that for no mask.
    const mask = randomBytes(4).map((b) => b || 1);
    this.socket.write(Buffer.concat([head, mask, body.map((b, i) => b ^ mask[i & 3])]));
  }
  send(text) {
    this.frame(1, Buffer.from(text));
  }
  close() {
    this.socket.end();
  }
}
/** Sends on a connection that is open, or says that it is not. */
function sendOpen(ws, message, rej) {
  if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(message));
  else rej(new Error("the connection to the browser is closed"));
}

/** The keys the steps hold down: their code, their number and what they write. */
const KEY_CODES = { Enter: ["Enter", 13, "\r"], " ": ["Space", 32, " "], s: ["KeyS", 83, "s"], Escape: ["Escape", 27], ArrowDown: ["ArrowDown", 40], Control: ["ControlLeft", 17] };

async function startChrome(folder = "chrome") {
  const profile = join(temp, folder);
  const child = spawn(
    CHROME,
    [
      "--headless",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-gpu",
      // Root in the test's own user namespace, where Chrome's sandbox cannot be set up.
      ...(ISOLATED ? ["--no-sandbox"] : []),
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  started.push(child);
  const file = join(profile, "DevToolsActivePort");
  const port = await until("Chrome's DevTools port", () => existsSync(file) && readFileSync(file, "utf8").split("\n")[0]);
  const version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
  const ws = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((res, rej) => {
    ws.onopen = res;
    ws.onerror = rej;
  });
  let next = 1;
  const waiting = new Map();
  tellClosed(ws, waiting, "Chrome");
  const listeners = [];
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.id && waiting.has(m.id)) {
      const w = waiting.get(m.id);
      waiting.delete(m.id);
      if (m.error) w.rej(new Error(`${m.error.message}`));
      else w.res(m.result);
    } else if (m.method) {
      for (const l of listeners) l(m);
    }
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((res, rej) => {
      const id = next++;
      waiting.set(id, { res, rej });
      sendOpen(ws, { id, method, params, sessionId }, rej);
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const page = (method, params) => send(method, params, sessionId);
  const pressed = new Set();
  const errors = [];
  listeners.push((m) => {
    if (m.method === "Runtime.exceptionThrown") errors.push(`${m.params.exceptionDetails.text} ${m.params.exceptionDetails.exception?.description ?? ""}`.trim());
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") {
      errors.push(m.params.args.map((a) => a.value ?? a.description).join(" "));
    }
  });
  await page("Page.enable");
  await page("Runtime.enable");
  const evaluate = async (expression) => {
    const r = await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  return {
    child,
    page,
    evaluate,
    errors,
    close: () => ((ws.closing = true), ws.close()),
    navigate: (url) => page("Page.navigate", { url }),
    /** Runs `source` in each page opened from now on, before its own scripts; answers how to stop. */
    async before(source) {
      const { identifier } = await page("Page.addScriptToEvaluateOnNewDocument", { source });
      return () => page("Page.removeScriptToEvaluateOnNewDocument", { identifier });
    },
    async click({ x, y }) {
      await page("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await page("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
      await page("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
    },
    async drag(a, b) {
      await page("Input.dispatchMouseEvent", { type: "mouseMoved", x: a.x, y: a.y });
      await page("Input.dispatchMouseEvent", { type: "mousePressed", x: a.x, y: a.y, button: "left", clickCount: 1 });
      for (let i = 1; i <= 10; i++) {
        const x = a.x + ((b.x - a.x) * i) / 10;
        const y = a.y + ((b.y - a.y) * i) / 10;
        await page("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "left", buttons: 1 });
      }
      await page("Input.dispatchMouseEvent", { type: "mouseReleased", x: b.x, y: b.y, button: "left", clickCount: 1 });
    },
    move: ({ x, y }) => page("Input.dispatchMouseEvent", { type: "mouseMoved", x, y }),
    // The button down and up apart, for what happens between them.
    mouseDown: ({ x, y }) => page("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 }),
    wheel: ({ x, y }, dy) => page("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: dy }),
    mouseUp: ({ x, y }) => page("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 }),
    async tap({ x, y }) {
      await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
      await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    },
    // A finger held down and let go again (the long press).
    async touchDown({ x, y }) {
      await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    },
    async touchMove({ x, y }) {
      await page("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y }] });
    },
    async touchUp() {
      await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    },
    async key(k, code, keyCode) {
      const base = { key: k, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode };
      await page("Input.dispatchKeyEvent", { type: "rawKeyDown", ...base });
      if (k === "Enter") await page("Input.dispatchKeyEvent", { type: "char", text: "\r", ...base });
      await page("Input.dispatchKeyEvent", { type: "keyUp", ...base });
    },
    /** A key down, and up; down again before it is up, it repeats, as a keyboard's held key does. */
    async keyDown(k) {
      const [code, n, text] = KEY_CODES[k];
      const autoRepeat = pressed.has(k);
      pressed.add(k);
      await page("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, code, windowsVirtualKeyCode: n, nativeVirtualKeyCode: n, autoRepeat, modifiers: pressed.has("Control") ? 2 : 0, ...(text ? { text, unmodifiedText: text } : {}) });
    },
    async keyUp(k) {
      const [code, n] = KEY_CODES[k];
      pressed.delete(k);
      await page("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: n, nativeVirtualKeyCode: n, modifiers: pressed.has("Control") ? 2 : 0 });
    },
    /** The mouse moved with its button down. */
    dragTo: ({ x, y }) => page("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "left", buttons: 1 }),
    async viewport(phone, width = 1280, height = 1000) {
      if (phone) {
        await page("Emulation.setDeviceMetricsOverride", { width: width === 1280 ? 390 : width, height: height === 1000 ? 844 : height, deviceScaleFactor: 2, mobile: true });
        await page("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      } else {
        await page("Emulation.setTouchEmulationEnabled", { enabled: false });
        await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
      }
    },
    /** A part of the window as it is painted now: equal text, equal picture. */
    async clip(r) {
      // Its clip counts from the document's corner, not the window's.
      const { cssVisualViewport: v } = await page("Page.getLayoutMetrics");
      return (await page("Page.captureScreenshot", { format: "png", clip: { ...r, x: r.x + v.pageX, y: r.y + v.pageY, scale: 1 } })).data;
    },
    async screenshot() {
      const { data } = await page("Page.captureScreenshot", { format: "png", captureBeyondViewport: true });
      return data;
    },
    // The system's dark appearance (prefers-color-scheme), or the light one again.
    dark: (on) => page("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: on ? "dark" : "light" }] }),
  };
}

// --- Firefox over WebDriver BiDi

/** A BiDi RemoteValue as a plain value (what the steps read: text, numbers, arrays, objects). */
function fromRemote(v) {
  switch (v.type) {
    case "undefined":
    case "null":
      return v.type === "null" ? null : undefined;
    case "string":
    case "boolean":
      return v.value;
    case "number":
      return typeof v.value === "number" ? v.value : Number(v.value);
    case "array":
      return (v.value ?? []).map(fromRemote);
    case "object":
      return Object.fromEntries((v.value ?? []).map(([k, x]) => [typeof k === "string" ? k : fromRemote(k), fromRemote(x)]));
    default:
      return v.type; // a node or a function: its kind is enough for the steps
  }
}

async function startFirefox() {
  const port = await freePort();
  const profile = join(temp, "firefox");
  mkdirSync(profile);
  // A blank start, and nothing fetched from the internet on the way.
  writeFileSync(
    join(profile, "user.js"),
    [
      'user_pref("browser.startup.page", 0);',
      'user_pref("browser.startup.homepage", "about:blank");',
      'user_pref("browser.newtabpage.enabled", false);',
      'user_pref("app.normandy.enabled", false);',
      'user_pref("datareporting.policy.dataSubmissionEnabled", false);',
      'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);',
      'user_pref("browser.shell.checkDefaultBrowser", false);',
      "",
    ].join("\n"),
  );
  const child = spawn(FIREFOX, ["--headless", "--no-remote", "--profile", profile, "--remote-debugging-port", String(port)], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  started.push(child);
  // A browser that ends by itself is said, with its last words.
  let last = "";
  child.stderr.on("data", (d) => (last = (last + d).slice(-1500)));
  child.on("exit", (code, signal) => child.stoppedByTest || console.log(`--- Firefox went by itself (${signal ?? `exit ${code}`}): ${last.trim()}`));
  const ws = await until("Firefox's BiDi port", async () => {
    const w = new Wire(port, "/session");
    await new Promise((res, rej) => {
      w.onopen = res;
      w.onerror = rej;
    });
    return w;
  });
  let next = 1;
  const waiting = new Map();
  tellClosed(ws, waiting, "Firefox");
  const errors = [];
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.id && waiting.has(m.id)) {
      const w = waiting.get(m.id);
      waiting.delete(m.id);
      if (m.type === "error") w.rej(new Error(`${m.error}: ${m.message}`));
      else w.res(m.result);
    } else if (m.method === "log.entryAdded" && m.params.level === "error") {
      // Firefox's own note when an engine the test stops drops its WebSocket: not the page's.
      if (/^The connection to ws:\S+ was interrupted while the page was loading\.$/.test(m.params.text)) return;
      errors.push(m.params.text);
    }
  };
  const send = (method, params = {}) =>
    new Promise((res, rej) => {
      const id = next++;
      waiting.set(id, { res, rej, asked: `${id} ${method} ${JSON.stringify(params).slice(0, 300)}` });
      sendOpen(ws, { id, method, params }, rej);
    });
  await send("session.new", { capabilities: {} });
  await send("session.subscribe", { events: ["log.entryAdded"] });
  // A tab of its own, in the foreground: a window without focus takes key events but does not
  // act on them (Enter on a button clicks nothing).
  const { context } = await send("browsingContext.create", { type: "tab", background: false });
  const pageIn = (context, close) => {
    const evaluate = async (expression) => {
      const r = await send("script.evaluate", { expression, target: { context }, awaitPromise: true, resultOwnership: "none" });
      if (r.type === "exception") throw new Error(r.exceptionDetails.text);
      return fromRemote(r.result);
    };
    const pointer = (type, steps) =>
      send("input.performActions", {
        context,
        actions: [{ type: "pointer", id: type, parameters: { pointerType: type }, actions: steps }],
      });
    const at = ({ x, y }) => ({ x: Math.round(x), y: Math.round(y) });
    const KEYS = { Enter: "\uE007", Tab: "\uE004", Escape: "\uE00C", ArrowDown: "\uE015", Control: "\uE009" };
    const keyboard = (type, k) => send("input.performActions", { context, actions: [{ type: "key", id: "keyboard", actions: [{ type, value: KEYS[k] ?? k }] }] });
    return {
      child,
      evaluate,
      errors,
      close,
      async before(source) {
        const { script } = await send("script.addPreloadScript", { functionDeclaration: `() => { ${source} }`, contexts: [context] });
        return () => send("script.removePreloadScript", { script });
      },
      navigate: (url) => {
        errors.length = 0; // only the page's own count
        return send("browsingContext.navigate", { context, url, wait: "complete" });
      },
      click: (p) => pointer("mouse", [{ type: "pointerMove", ...at(p) }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }]),
      drag: (a, b) =>
        pointer("mouse", [
          { type: "pointerMove", ...at(a) },
          { type: "pointerDown", button: 0 },
          ...Array.from({ length: 10 }, (_, i) => ({
            type: "pointerMove",
            duration: 20,
            ...at({ x: a.x + ((b.x - a.x) * (i + 1)) / 10, y: a.y + ((b.y - a.y) * (i + 1)) / 10 }),
          })),
          { type: "pointerUp", button: 0 },
        ]),
      move: (p) => pointer("mouse", [{ type: "pointerMove", ...at(p) }]),
      mouseDown: (p) => pointer("mouse", [{ type: "pointerMove", ...at(p) }, { type: "pointerDown", button: 0 }]),
      wheel: (p, dy) => send("input.performActions", { context, actions: [{ type: "wheel", id: "wheel", actions: [{ type: "scroll", ...at(p), deltaX: 0, deltaY: Math.round(dy) }] }] }),
      mouseUp: () => pointer("mouse", [{ type: "pointerUp", button: 0 }]),
      tap: (p) => pointer("touch", [{ type: "pointerMove", ...at(p) }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }]),
      // A finger held down and let go again.
      touchDown: (p) => pointer("touch", [{ type: "pointerMove", ...at(p) }, { type: "pointerDown", button: 0 }]),
      touchMove: (p) => pointer("touch", [{ type: "pointerMove", ...at(p) }]),
      touchUp: () => pointer("touch", [{ type: "pointerUp", button: 0 }]),
      key: (k) =>
        send("input.performActions", {
          context,
          actions: [{ type: "key", id: "keyboard", actions: [{ type: "keyDown", value: KEYS[k] ?? k }, { type: "keyUp", value: KEYS[k] ?? k }] }],
        }),
      // Down again before it is up, it repeats (WebDriver's own rule).
      keyDown: (k) => keyboard("keyDown", k),
      keyUp: (k) => keyboard("keyUp", k),
      dragTo: (p) => pointer("mouse", [{ type: "pointerMove", ...at(p) }]),
      viewport: (phone, width = 1280, height = 1000) =>
        send("browsingContext.setViewport", {
          context,
          viewport: phone ? { width: width === 1280 ? 390 : width, height: height === 1000 ? 844 : height } : { width, height },
          devicePixelRatio: phone ? 2 : 1,
        }),
      async clip(r) {
        return (await send("browsingContext.captureScreenshot", { context, origin: "viewport", clip: { type: "box", ...r } })).data;
      },
      async screenshot() {
        const { data } = await send("browsingContext.captureScreenshot", { context, origin: "document" });
        return data;
      },
    };
  };
  const own = pageIn(context, () => ((ws.closing = true), ws.close()));
  /**
   * A second person's page: a window with a storage of its own.
   */
  own.second = async () => {
    const { userContext } = await send("browser.createUserContext", {});
    const other = await send("browsingContext.create", { type: "window", userContext });
    return pageIn(other.context, () => void send("browser.removeUserContext", { userContext }).catch(() => {}));
  };
  return own;
}

async function startBrowser() {
  if (!DRIVER) return FIREFOX ? startFirefox() : startChrome();
  const b = await (await import(pathToFileURL(resolve(DRIVER)).href)).start({ freePort, until });
  started.push(b.child);
  return b;
}

/** One scene; what the browser says it cannot do (an error's `notHere`) ends it with no failure. */
async function played(scene, browser) {
  try {
    return await scene(browser);
  } catch (e) {
    if (!e?.notHere) throw e;
    console.log(`   (${scene.name}: the rest is not for this browser: ${e.message})`);
  }
}

const HELPERS = `
  window.__cell = (rowPrefix, col) =>
    [...document.querySelectorAll('#matrix button.x')].find(
      (b) => b.dataset.col === col && (b.dataset.row === rowPrefix || b.getAttribute('aria-label').startsWith(rowPrefix + ' → ')),
    ) || null;
  window.__center = (el) => {
    document.dispatchEvent(new WheelEvent('wheel')); el.scrollIntoView({ block: 'center', inline: 'center' });
    const r = el.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  };
`;

/**
 * Every cell of the matrix's body square and the same size, in every column (a folded device's
 * taller row draws its square at its foot), and every channel header as wide: what a page
 * evaluates to `{ ok, sizes, bad }`.
 */
const SQUARES = `(() => {
  const r1 = (x) => Math.round(x * 2) / 2;
  const sizes = new Set();
  const bad = [];
  for (const td of document.querySelectorAll('#matrix tbody td:not(.rule)')) {
    const r = td.getBoundingClientRect();
    const device = td.parentElement.classList.contains('device') || td.parentElement.classList.contains('loc');
    const h = device ? parseFloat(getComputedStyle(td, '::before').height) : r.height;
    sizes.add(r1(r.width));
    if (Math.abs(r.width - h) > 1 || r.height < h - 1) bad.push([td.parentElement.className, td.dataset.col, r1(r.width), r1(h)]);
  }
  for (const th of document.querySelectorAll('#matrix th.ch')) sizes.add(r1(th.getBoundingClientRect().width));
  return { ok: sizes.size === 1 && bad.length === 0, sizes: [...sizes], bad: bad.slice(0, 5) };
})()`;

/**
 * Waits until the page has read its `n` engines, after a page is opened and before a crosspoint
 * is measured or an engine edited. Until then the matrix is built again as each answer comes (an
 * engine's columns, a location, a row): a crosspoint may not be there yet though its row is, and
 * one measured may have moved by the click. A column's title is the page's own word for it.
 */
const pageRead = async (browser, n) => {
  await until(`the page has read ${n} engines`, async () => {
    const said = await browser.evaluate(`[...document.querySelectorAll('#matrix th.device')].map((t) => t.title.split('\\n'))`);
    if (said.length === n && said.every((f) => f[0] !== "" && !f.includes("being read") && !f.includes("not reachable"))) return true;
    throw new Error(`its columns say ${JSON.stringify(said)}`);
  });
  // Every page opens locked. The desktop's steps below press what acts at once.
  if (await browser.evaluate(`innerWidth >= 700`)) await lockTo(browser, "direct");
  return true;
};

/** The lock's mode as the page draws it: "locked", "edit", "take" (edits wait) or "direct". */
const lockMode = (browser) => browser.evaluate(`(document.getElementById('lock').className.match(/locked|edit|take|direct/) ?? [''])[0]`);
/** The lock brought to `want` as a script or a screen reader presses it ("direct" by the word beside the line). */
const lockTo = (browser, want) =>
  until(`the lock at ${want}`, async () => {
    const at = await lockMode(browser);
    if (at === want) return true;
    const by = at === "take" ? "cancel" : at === "edit" && want === "direct" ? "direct" : "lock";
    await browser.evaluate(`document.getElementById('${by}').click()`);
    await sleep(50);
    return (await lockMode(browser)) === want;
  });

/** The middle of the crosspoint of row `row` (a stream's "name channel", or a row key) and column `col`. */
async function cellAt(browser, row, col) {
  await browser.evaluate(HELPERS);
  const c = await browser.evaluate(
    `(() => { const b = __cell(${JSON.stringify(row)}, ${JSON.stringify(col)}); return b ? __center(b) : null; })()`,
  );
  if (!c) throw new Error(`no crosspoint ${row} × ${col}`);
  return c;
}

const cellState = (browser, row, col) =>
  browser.evaluate(
    `(() => { ${HELPERS}; const b = __cell(${JSON.stringify(row)}, ${JSON.stringify(col)}); return b ? { pressed: b.getAttribute('aria-pressed'), kind: b.dataset.kind || '', label: b.getAttribute('aria-label'), disabled: b.getAttribute('aria-disabled') } : null; })()`,
  );

/**
 * A press acts only on what has been where it is for the page's PRESS_SETTLE_MS: the page
 * says so (`data-settling` on its root) while anything moved, and a person's press waits too.
 */
const settled = (b) => until("the page at rest", () => b.evaluate(`!document.documentElement.dataset.settling`));
const click = async (b, p) => {
  await settled(b);
  await b.click(p);
};
const tap = async (b, p) => {
  await settled(b);
  await b.tap(p);
};
/** A press on what `selector` finds, where it stands once the page is at rest (a place taken before may be another's then). */
const pressOn = async (b, selector) => {
  await settled(b);
  const p = await b.evaluate(`(() => { const n = document.querySelector(${JSON.stringify(selector)}); if (!n) return null; n.scrollIntoView({ block: "nearest", behavior: "instant" }); const r = n.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (!p) throw new Error(`nothing to press: ${selector}`);
  await b.click(p);
};
const key = (b, k, code = k, keyCode = 0) => b.key(k, code, keyCode);

async function viewport(browser, phone, width = 1280, height = 1000) {
  await browser.viewport(phone, width, height);
  await sleep(400);
}

/**
 * The phone's short header looks the same wherever the grid is scrolled to, lines and all: over
 * the rows once the tall one, which goes with them, has 48 px left. (Lines of the rows passing
 * below showed at the edges of a header that stuck, in pieces, and its own were gone.)
 */
async function headerStands(browser) {
  const at = (top, left) =>
    browser.evaluate(`(async () => {
      document.activeElement?.blur();
      const g = document.querySelector('.phone-grid'); document.dispatchEvent(new WheelEvent('wheel'));
      g.scrollIntoView({ block: 'start' }); g.scrollTop = ${top}; g.scrollLeft = ${left};
      await new Promise((r) => setTimeout(r, 1200));
      // Less a px: the grid may stand at half a one, and the row below begins there.
      const box = g.getBoundingClientRect(), s = g.querySelector('.strip .in').getBoundingClientRect();
      return JSON.stringify({ top: g.scrollTop, left: g.scrollLeft, on: g.querySelector('.strip').classList.contains('on'), tall: g.querySelector('thead').offsetHeight, farTop: g.scrollHeight - g.clientHeight, farLeft: g.scrollWidth - g.clientWidth,
        head: { x: Math.ceil(box.left), y: Math.ceil(box.top), width: Math.floor(Math.min(box.right, innerWidth) - 14 - box.left), height: Math.round(s.height) - 1 } });
    })()`).then(JSON.parse);
  // A smaller grid, so that it scrolls both ways.
  await browser.evaluate(`(() => { const g = document.querySelector('.phone-grid'); g.style.maxHeight = '260px'; g.style.width = Math.round(g.querySelector('th.corner').getBoundingClientRect().width + 90) + 'px'; })()`);
  const { farTop, farLeft, tall } = await at(0, 0);
  const seen = [];
  for (const left of [0, Math.min(farLeft, 40)]) {
    // A few px on: just at 48 the tall header's own line still shows under the short one's.
    const rest = await at(tall - 44, left);
    const was = await browser.clip(rest.head);
    for (const top of [tall - 35, tall + 12, Math.floor(farTop) - 4]) {
      const now = await at(top, left);
      seen.push([now.top, now.left, now.on && rest.on && (await browser.clip(now.head)) === was]);
    }
  }
  ok(farTop > tall && seen.every(([, , same]) => same), `phone: the short header's lines stand still while the rows pass below, at each place scrolled to (${JSON.stringify([tall, farTop, seen])})`);
  await browser.evaluate(`document.querySelector('.phone-grid').style.cssText = ''`);
  await at(0, 0);
}

/** The whole page, or the part `clip` of the window. */
async function screenshot(browser, file, clip = null) {
  const data = clip ? await browser.clip(clip) : await browser.screenshot();
  writeFileSync(file, Buffer.from(data, "base64"));
  console.log(`     screenshot: ${file}`);
}

/** Engine `peer`'s subscriptions as "name: ch>out ch>out", sorted. */
function routesOf(peer) {
  return subscriptionsOf(peer.snapshot())
    .map((s) => `${s.name}: ${s.map.map(([ch, p]) => `${ch}>${p.Index}`).sort().join(" ")}`)
    .sort();
}

/** Engine `peer`'s send `id` as the inputs its channels carry. */
function sendOf(peer, id) {
  const s = sendsOf(peer.snapshot()).find((x) => x.id === id);
  return s ? s.inputs.join(",") : "";
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// --- the run

async function main() {
  const aWeb = await freePort();
  const allow = ["--allow-page", `http://127.0.0.1:${aWeb}`];
  const metrics = await freePort();
  const A = await startEngine("A", ["--page", PAGE, "--metrics", String(metrics)], aWeb);
  const B = await startEngine("B", allow);
  // C serves no page (--no-page): its WebSocket alone, opened by A's page as any engine's is.
  const C = await startEngine("C", [...allow, "--no-page"]);
  const bare = await fetch(`http://127.0.0.1:${C.web}/`).then((r) => r.status);
  ok(bare === 404 && C.log().includes("page: none (--no-page)"), `an engine started with --no-page serves no file (GET / is ${bare}) and says so`);
  const ca = await checker(A);
  const cb = await checker(B);
  const cc = await checker(C);
  // Each engine sends its inputs 1 and 2 under a name of its own.
  await firstSend(ca, "Studio desk");
  await firstSend(cb, "Kitchen line");
  await firstSend(cc, "Lounge record");
  // C already plays a stream nobody sends, on its output 1: connected, no sound arriving.
  await cc.call("AddEndpoint", [subscription(MARKUP, [[1, { Direction: 2, Index: 1 }]]), "Running"]);
  await until("C's subscription", () => routesOf(cc).length === 1);

  const keyA = normalUrl(`ws://127.0.0.1:${A.web}/`);
  const keyB = normalUrl(B.ws);
  const keyC = normalUrl(C.ws);
  const outA = (i) => outputColKey(keyA, i);

  const browser = await startBrowser();
  current = browser;
  await viewport(browser, false);
  const url = `http://127.0.0.1:${A.web}/?engine=${encodeURIComponent(B.ws)}&engine=${encodeURIComponent(C.ws)}`;
  await browser.navigate(url);

  await until("the matrix with three engines and their streams", () =>
    browser.evaluate(`(() => {
      const engines = [...document.querySelectorAll('#matrix th.device .fold-name')].map((e) => e.textContent);
      const rows = [...document.querySelectorAll('#matrix tr.group .fold-name')].map((e) => e.textContent);
      return engines.length === 3 && ['Studio desk', 'Kitchen line', 'Lounge record', ${JSON.stringify(MARKUP)}].every((n) => rows.includes(n));
    })()`),
  );
  await pageRead(browser, 3);
  ok(true, "the matrix shows three engines' columns and every stream's rows");
  // The first view is drawn from the module's first load alone: its second part (the device
  // page, the trace) is fetched after it, when one of those is opened or a few seconds on.
  const fetched = () => browser.evaluate(`performance.getEntriesByType('resource').map((e) => e.name.split('/').pop().split('?')[0])`);
  const atFirst = await fetched();
  const parts = await until("the module's second part", () =>
    browser.evaluate(`(() => {
      const of = (n) => performance.getEntriesByType('resource').find((e) => e.name.endsWith('/' + n));
      const [first, rest] = [of('anyway_control_web_bg.wasm'), of('anyway_control_web_rest.wasm')];
      return first && rest && rest.responseEnd > 0 ? { firstEnd: Math.round(first.responseEnd), restStart: Math.round(rest.startTime) } : null;
    })()`),
  );
  ok(parts.restStart >= parts.firstEnd, `the module's second part is fetched after the first load (${JSON.stringify(parts)})`);
  const says = await browser.evaluate(`fetch('version.json', { cache: 'no-store' }).then((r) => r.json())`);
  ok(
    atFirst.includes("version.json") &&
      typeof says.engine === "string" &&
      /^[0-9a-f]{16}$/.test(says.page) &&
      says.page === (await browser.evaluate(`document.querySelector('meta[name="anyway-page"]').content`)) &&
      (await browser.evaluate(`import('./page.mjs').then((m) => m.PAGE_ID)`)) === says.page &&
      (await browser.evaluate(`document.getElementById('stale').hidden`)),
    `the page read what the engine serves (${JSON.stringify(says)}), and says nothing of it while it is the same`,
  );
  // The header: the logo "anyway. route" drawn, its name said in words; the Corner mark as icon.
  const head = await browser.evaluate(`(() => {
    const h1 = document.querySelector('header.top h1');
    const logo = h1 && h1.querySelector('svg.logo');
    const box = logo ? logo.getBoundingClientRect() : null;
    const icon = document.querySelector('link[rel="icon"]');
    return {
      name: h1 ? h1.textContent.trim() : '',
      hidden: logo ? logo.getAttribute('aria-hidden') : null,
      h: box ? Math.round(box.height) : 0,
      icon: icon ? icon.getAttribute('href') === 'favicon.svg' : false,
    };
  })()`);
  // The icon is a file the engine serves (the page's CSP, default-src 'self', allows no data: image).
  const iconFetched = await browser.evaluate(`fetch('favicon.svg').then(async (r) => ({ ok: r.ok, type: r.headers.get('content-type'), svg: (await r.text()).startsWith('<svg') }))`);
  ok(
    iconFetched.ok && iconFetched.type === "image/svg+xml" && iconFetched.svg,
    `the icon is served by the engine as image/svg+xml: ${JSON.stringify(iconFetched)}`,
  );
  ok(
    head.name === "Anyway Route" && head.hidden === "true" && head.h === 30 && head.icon,
    `the header shows the logo (30 px), named "Anyway Route", and the Corner mark is the icon: ${JSON.stringify(head)}`,
  );
  // At 1400 px no Send header is cut off (an ellipsis): a name and its note fit their cell.
  await viewport(browser, false, 1400);
  const cut = await browser.evaluate(`[...document.querySelectorAll('#matrix tbody th.rh')]
    .filter((th) => th.scrollWidth > th.clientWidth + 1)
    .map((th) => th.textContent.trim())`);
  ok(cut.length === 0, `at 1400 px no Send header ellipsizes${cut.length ? ": " + JSON.stringify(cut) : ""}`);
  await viewport(browser, false);
  ok(
    await browser.evaluate(`document.querySelector('#matrix b, #matrix img') === null`),
    "a name holding markup is shown as text, not made into elements",
  );
  const words = await browser.evaluate(`document.querySelector('main').innerText`);
  ok(!/unknown|cannot play|stereo/i.test(words), "the main view says no \"unknown\", no stereo, no refusal");
  ok(
    !(await browser.evaluate(`document.body.innerText`)).includes("Player") && !words.includes("Source"),
    'no "Player" or "Source" on the page',
  );
  const missing = await until("C's route drawn, no sound arriving", async () => {
    const s = await cellState(browser, `${MARKUP} 1`, outputColKey(keyC, 1));
    return s && s.pressed === "true" && s.kind === "nosound" ? s : null;
  });
  ok(missing, `a route to a stream no engine sees: ${missing.label}`);

  // 1. One channel to one output.
  await click(browser, await cellAt(browser, "Kitchen line 1", outA(1)));
  ok(
    await until("A plays Kitchen line 1 on output 1", () => same(routesOf(ca), ["Kitchen line: 1>1"])),
    "click: Engine A plays Kitchen line channel 1 on output 1 only (AES70)",
  );
  // 2. Another channel of it joins the same subscription.
  await click(browser, await cellAt(browser, "Kitchen line 2", outA(2)));
  ok(
    await until("A plays Kitchen line 1 and 2", () => same(routesOf(ca), ["Kitchen line: 1>1 2>2"])),
    "click: channel 2 on output 2 joins the same subscription (AES70)",
  );
  // 3. Another stream's channel on output 1 takes it.
  await click(browser, await cellAt(browser, "Studio desk 2", outA(1)));
  ok(
    await until("Studio desk 2 on output 1", () => same(routesOf(ca), ["Kitchen line: 2>2", "Studio desk: 2>1"])),
    "click: Studio desk channel 2 takes output 1; Kitchen line keeps output 2 (AES70)",
  );
  // 4. A route clicked again goes off; a subscription left on no output is removed.
  await click(browser, await cellAt(browser, "Kitchen line 2", outA(2)));
  ok(
    await until("Kitchen line gone from A", () => same(routesOf(ca), ["Studio desk: 2>1"])),
    "click again: the route goes off and Kitchen line's emptied subscription is removed (AES70)",
  );
  const shown = await until("the page shows it", async () => {
    const on = await cellState(browser, "Studio desk 2", outA(1));
    const off = await cellState(browser, "Kitchen line 2", outA(2));
    return on && off && on.pressed === "true" && off.pressed === "false" ? on : null;
  });
  ok(shown, `the page shows the route on: ${shown.label}`);

  // Levels: the devices here give silence, so what is sent is silent, in its row's header; what
  // an output receives stands over its number, upright. A mark moves nothing and draws nothing.
  const lit = await until("levels on the page", async () => {
    const m = await browser.evaluate(`(() => {
      const all = (q) => [...document.querySelectorAll(q)];
      return {
        rows: all('#matrix th.rh[data-row]').map((th) => th.querySelector('.lv')?.dataset.l),
        cols: all('#matrix th.ch[data-col]').every((th) => th.querySelectorAll('.lv.up').length === 1),
        sizes: [...new Set(all('#matrix th.rh .lv').map((m) => m.getBoundingClientRect().width + 'x' + m.getBoundingClientRect().height))],
        key: document.querySelector('#matrix th.corner .sent').textContent.replace(/\\s+/g, ' ').trim(),
      };
    })()`);
    return m.rows.includes("silent") && m;
  });
  ok(lit.cols && lit.rows.every(Boolean) && lit.sizes.length === 1 && lit.key === "Level sent", `each send channel's row has a mark of one size, each output has one upright, and "Level sent" stands over them (${JSON.stringify(lit)})`);
  // Who does not see the marks hears them: a send channel's name says its level as the focus
  // comes to it (and every 10 s), and its header's title as the pointer does. An output's says what it receives.
  const named = await browser.evaluate(`(() => {
    const over = (b) => b.dispatchEvent(new PointerEvent('pointerover', { bubbles: true }));
    const say = (x) => { x.focus(); const l = x.getAttribute('aria-label') ?? x.textContent; x.blur(); over(x); return [l, x.closest('th').title]; };
    const was = document.activeElement;
    const out = { row: [...document.querySelectorAll('#matrix th.rh[data-row] button.name')].map(say), col: [...document.querySelectorAll('#matrix th.ch[data-col] button.name')].map(say) };
    was && was.focus && was.focus();
    return out;
  })()`);
  ok(
    named.row.some(([l, t]) => /^1 .*, sends: silent$/.test(l) && t.endsWith("\nSends: silent")) && named.row.every(([l]) => /, sends: /.test(l)) &&
      named.col.length > 0 && named.col.every(([l]) => /, receives: /.test(l) && !/sends/.test(l)),
    `a send channel's accessible name and its title say its level, an output's name what it receives (${JSON.stringify(named)})`,
  );
  const still = await browser.evaluate(`(async () => {
    const m = document.getElementById('matrix');
    const places = () => JSON.stringify([...m.querySelectorAll('button.x')].map((b) => { const r = b.getBoundingClientRect(); return [r.left, r.top]; }));
    let built = 0;
    const watch = new MutationObserver((l) => { built += l.filter((r) => r.type === 'childList').length; });
    watch.observe(m, { childList: true, subtree: true });
    const was = places();
    const before = [...m.querySelectorAll('.lv')].map((t) => [t, t.dataset.l]);
    for (const [t] of before) t.dataset.l = 'clip';
    const loud = places();
    for (const [t, l] of before) t.dataset.l = l;
    await new Promise((r) => setTimeout(r, 2000));
    watch.disconnect();
    return { built, same: was === loud && was === places() };
  })()`);
  ok(still.built === 0 && still.same, `two seconds of levels rebuild nothing, and the loudest move no crosspoint (${JSON.stringify(still)})`);

  // The key under the matrix: every square there is, always; the shaded one looks as the cells do.
  const under = await browser.evaluate(`(() => { const k = document.getElementById('grid-key'); return {
    text: k.innerText.replace(/\\s+/g, ' ').trim(), shown: k.getClientRects().length > 0,
    marks: [...k.querySelectorAll('.mk')].map((m) => m.dataset.kind),
    seen: [...k.querySelectorAll('.mk')].every((m) => { const s = getComputedStyle(m); return m.getBoundingClientRect().width === 12 && (s.backgroundColor !== 'rgba(0, 0, 0, 0)' || s.boxShadow !== 'none'); }),
    shade: [getComputedStyle(k.querySelector('[data-kind="own"]')).backgroundColor, getComputedStyle(document.querySelector('#matrix td.own')).backgroundColor],
  }; })()`);
  ok(under.shown && under.text === "plays not confirmed fault same device" && same(under.marks, ["playing", "unknown", "nosound", "dropouts", "own"]) && under.seen && under.shade[0] === under.shade[1], `the key under the matrix names every square (${JSON.stringify(under)})`);
  // "1" over the column, its whole name for a screen reader and in the title.
  const outs = await browser.evaluate(`[...document.querySelectorAll('#matrix th.ch[data-col] button.name')].slice(0, 2).map((b) => [b.textContent, b.getAttribute('aria-label'), b.closest('th').title])`);
  const whole = outs.map(([n, l, t]) => [n, l.split(", receives: ")[0], t.split("\n")[0]]);
  ok(same(whole, [["1", "Out 1", "Engine A · Out 1"], ["2", "Out 2", "Engine A · Out 2"]]), `an output nobody named is its number, and in words its name (${JSON.stringify(outs)})`);

  // 4b. A device's own send on its own receive (the core's Crossing.own): dimmed, still a button
  // that patches (a loopback), its label the crossing's.
  const own = await browser.evaluate(`(() => { ${HELPERS};
    const b = __cell('Studio desk 1', ${JSON.stringify(outA(2))});
    const o = __cell('Kitchen line 1', ${JSON.stringify(outA(2))});
    return { own: b.parentElement.classList.contains('own'), other: o.parentElement.classList.contains('own'), label: b.getAttribute('aria-label'), dim: getComputedStyle(b.parentElement).backgroundColor };
  })()`);
  ok(
    own.own && !own.other && own.label === "Studio desk 1 → Engine A Out 2: off" && own.dim !== "rgba(0, 0, 0, 0)",
    `Engine A's own send on its own output is dimmed (td.own, shaded), another's is not (${JSON.stringify(own)})`,
  );
  await click(browser, await cellAt(browser, "Studio desk 1", outA(2)));
  ok(
    await until("A plays Studio desk 1 on its own output 2", () => same(routesOf(ca), ["Studio desk: 1>2 2>1"])),
    "click: a dimmed own crosspoint still patches Studio desk 1 to Engine A output 2 (AES70)",
  );
  const ownOn = await until("the page shows the own route on", async () => {
    const st = await cellState(browser, "Studio desk 1", outA(2));
    return st && st.pressed === "true" ? st : null;
  });
  ok(ownOn, `the page shows the own route on: ${ownOn.label}`);
  await click(browser, await cellAt(browser, "Studio desk 1", outA(2)));
  ok(
    await until("Studio desk 1 off A's output 2", () => same(routesOf(ca), ["Studio desk: 2>1"])),
    "click again: the own route goes off (AES70)",
  );

  // 5. The matrix's columns are outputs only: no send's channels, no "+", no input rows.
  const axes = await browser.evaluate(`(() => ({
    plus: [...document.querySelectorAll('#matrix th.ch')].filter((t) => t.textContent.trim() === '+').length,
    notOutputs: [...document.querySelectorAll('#matrix th.ch')].filter((t) => !(t.dataset.col || '').startsWith('o')).length,
    inputRows: [...document.querySelectorAll('#matrix tr.group .fold-name')].filter((e) => e.textContent === 'Inputs').length,
  }))()`);
  ok(axes.plus === 0 && axes.notOutputs === 0 && axes.inputRows === 0, `the matrix: outputs as columns only, no "+", no inputs as rows (${JSON.stringify(axes)})`);

  // 6. The keyboard: a crosspoint is a button.
  await browser.evaluate(`(() => { ${HELPERS}; __cell('Lounge record 1', ${JSON.stringify(outputColKey(keyB, 2))}).focus(); })()`);
  await key(browser, "Enter", "Enter", 13);
  ok(
    await until("B plays Lounge record 1 on output 2", () => same(routesOf(cb), ["Lounge record: 1>2"])),
    "keyboard: Enter on a crosspoint routes Lounge record 1 to Engine B output 2 (AES70)",
  );

  // 7. Folding: a device's rows fold to one, a dot where any route inside is on.
  const fold = await browser.evaluate(`(() => {
    const b = () => [...document.querySelectorAll('#matrix tr.device button.fold')].find((x) => x.getAttribute('aria-label').endsWith(' Engine A'));
    b().click();
    const rows = [...document.querySelectorAll('#matrix tr.group .fold-name')].map((e) => e.textContent);
    const dots = document.querySelectorAll('#matrix tr.device td.sum.on').length;
    const squares = ${SQUARES};
    b().click();
    const again = [...document.querySelectorAll('#matrix tr.group .fold-name')].map((e) => e.textContent);
    return { hidden: !rows.includes('Studio desk'), dots, back: again.includes('Studio desk'), squares };
  })()`);
  ok(fold.hidden && fold.dots >= 1 && fold.back, `a folded device hides its streams, shows a dot per column with a route (${fold.dots}), and unfolds`);
  ok(fold.squares.ok, `folded, every cell is square and the same size (${JSON.stringify(fold.squares)})`);

  // 7b. Grouped by location: four header rows, the location's fold in the columns and in the rows
  // (no engine here has a location: "This device", the engine that served the page, first and in
  // that place only, then "No location"), cells square when folded.
  const place = await browser.evaluate(`(() => {
    const m = document.getElementById('matrix');
    const heads = [...m.tHead.rows].map((r) => r.className);
    const corners = [...m.querySelectorAll('th.corner')].map((t) => [...t.querySelectorAll('.axis')].map((x) => x.textContent).join(' | '));
    const kinds = [...m.querySelectorAll('th.blk .vb')].map((e) => e.textContent);
    const col = () => m.querySelector('tr.h-loc button.fold');
    const row = () => m.querySelector('tr.loc button.fold');
    const open = [col().getAttribute('aria-expanded'), col().textContent, row().getAttribute('aria-expanded')];
    col().click();
    const colFolded = { loc: m.querySelectorAll('tr.h-loc button.fold[aria-expanded="false"]').length, name: m.querySelectorAll('th.locname .vb').length, ch: m.querySelectorAll('th.ch').length, folded: m.querySelectorAll('th.ch.folded').length, squares: ${SQUARES} };
    col().click();
    row().click();
    const rowFolded = { rows: m.querySelectorAll('tbody tr').length, loc: m.querySelectorAll('tr.loc.folded').length, squares: ${SQUARES} };
    row().click();
    const first = { cols: [...m.querySelectorAll('tr.h-loc th:not(.corner)')].map((t) => t.title), rows: [...m.querySelectorAll('tr.loc th.rh')].map((t) => t.title), engines: [...m.querySelectorAll('tr.h-device th[data-engine]')].map((t) => t.dataset.engine), device: [...m.querySelectorAll('tbody tr')][1].querySelector('.fold-name')?.textContent };
    return { heads, corners, kinds, open, colFolded, rowFolded, first, back: m.querySelectorAll('tr.group').length > 0 && m.querySelectorAll('th.device').length === 3 };
  })()`);
  ok(
    same(place.heads, ["h-loc", "h-device", "h-block", "h-channel"]) && same(place.corners, ["", "", "", "Receive → | Send ↓"]) && place.kinds.length === 0,
    `four header rows, the corner's Receive → and Send ↓ together, no tag over ordinary outputs (${JSON.stringify([place.heads, place.corners, place.kinds])})`,
  );
  ok(
    place.open[0] === "true" && place.open[1].includes("▾") && place.open[2] === "true" && place.colFolded.loc === 1 && place.colFolded.name === 1 && place.colFolded.folded === 1 && place.colFolded.ch > 1 && place.colFolded.squares.ok,
    `a location folded in the columns is one column, named on end, its cells square (${JSON.stringify([place.open, place.colFolded])})`,
  );
  ok(place.rowFolded.rows > 1 && place.rowFolded.loc === 1 && place.rowFolded.squares.ok && place.back, `a location folded in the rows is one row of summaries, and unfolds (${JSON.stringify(place.rowFolded)})`);
  ok(
    same(place.first.cols, ["This device", "No location"]) && same(place.first.rows, place.first.cols) && place.first.engines[0] === keyA && place.first.engines.filter((k) => k === keyA).length === 1 && place.first.device === "Engine A",
    `the device the page is connected to is the first column and the first rows, and is nowhere else (${JSON.stringify(place.first)})`,
  );

  // 7c. A long location name (120 two-byte characters and a place) is cut, whole in its title,
  // and widens nothing: the cells stay square. Engine B's, set over AES70 (SetDeviceRole).
  const LONG_7C = "\u00e9".repeat(120) + " / Rack B";
  const LONG_7C_TOP = "\u00e9".repeat(120);
  await cb.setRole(LONG_7C);
  const longName = await until("Engine B's long location in the matrix", () =>
    browser.evaluate(`(() => {
      const m = document.getElementById('matrix');
      const heads = [...m.querySelectorAll('tr.h-loc th:not(.corner), tr.loc th.rh')].filter((t) => t.title.startsWith(${JSON.stringify(LONG_7C_TOP)}));
      if (heads.length < 2) return null;
      const widths = [...m.querySelectorAll('th.ch')].map((t) => Math.round(t.getBoundingClientRect().width));
      const cut = heads.map((t) => t.querySelector('.fold-name')).map((e) => Boolean(e) && (e.scrollWidth > e.clientWidth || (e.closest('th.onend') && e.scrollHeight > e.clientHeight)) && getComputedStyle(e).textOverflow === 'ellipsis');
      const squares = ${SQUARES};
      const titles = heads.map((t) => t.title);
      return { cut, squares, titles, same: new Set(widths).size === 1 };
    })()`),
  );
  ok(longName && longName.cut.length === 2 && longName.cut.every(Boolean) && longName.squares.ok && longName.same && longName.titles.every((t) => t !== ''), `a long location name is cut with an ellipsis, has its title, and widens nothing (${JSON.stringify(longName)})`);
  // A location's fold button, focused from the keyboard (Tab from a stand-in button put just
  // before it, so that the focus is drawn: :focus-visible): its ring is drawn inside the
  // clipped heading (-2px).
  await browser.evaluate(`(() => {
    const b = [...document.querySelectorAll('#matrix tr.h-loc th > .fold')].find((x) => x.closest('th').title.startsWith(${JSON.stringify(LONG_7C_TOP)}));
    if (!b) return;
    const before = document.createElement('button');
    before.id = 'e2e-before';
    b.before(before);
    before.focus();
  })()`);
  await key(browser, "Tab", "Tab", 9);
  const locRing = await browser.evaluate(`(() => {
    document.getElementById('e2e-before')?.remove();
    const b = document.activeElement;
    if (!b || !b.matches('#matrix tr.h-loc th > .fold')) return null;
    return { visible: b.matches(':focus-visible'), offset: getComputedStyle(b).outlineOffset };
  })()`);
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-location-focus.png`));
  ok(locRing && locRing.visible && locRing.offset === "-2px", `a focused location fold button's ring is drawn inside its heading (${JSON.stringify(locRing)})`);
  await browser.evaluate(`document.activeElement && document.activeElement.blur()`);
  await cb.setRole("");
  await until("Engine B's location cleared", () =>
    browser.evaluate(`![...document.querySelectorAll('#matrix tr.h-loc th, #matrix tr.loc th.rh')].some((x) => x.title.startsWith(${JSON.stringify(LONG_7C_TOP)}))`),
  );
  await browser.evaluate(`document.querySelector('#matrix tr.loc button.fold').click(); document.querySelector('#matrix tr.loc button.fold').click();`);

  // 7d. Locked, a crosspoint opens its trace and changes nothing; in Direct it patches (steps 1 to 4).
  const routesBefore = [routesOf(ca), routesOf(cb)];
  await lockTo(browser, "locked");
  await lockTo(browser, "locked");
  ok(await browser.evaluate(`document.getElementById('focus').disabled`), "Locked, the focus select is disabled");
  ok(await browser.evaluate(`document.getElementById('trace').hidden`), "no trace is open before a crosspoint is tapped");
  await click(browser, await cellAt(browser, "Studio desk 2", outA(1)));
  const traced = await until("the trace shown", () => browser.evaluate(`!document.getElementById('trace').hidden && document.getElementById('matrix-block').classList.contains('with-trace')`));
  await new Promise((r) => setTimeout(r, 400));
  ok(traced && same(routesOf(ca), routesBefore[0]) && same(routesOf(cb), routesBefore[1]), `locked, a crosspoint opens its trace and changes nothing (${JSON.stringify([routesOf(ca), routesOf(cb)])})`);
  const names = await browser.evaluate(`(() => ({ row: document.querySelectorAll('#matrix th.rh button.name').length, col: document.querySelectorAll('#matrix th.ch button.name').length, label: document.querySelector('#matrix button.x').getAttribute('aria-label') === document.querySelector('#matrix button.x').title }))()`);
  ok(names.row > 0 && names.col > 0 && names.label, `channel names are buttons; a cell's title is its aria-label (${JSON.stringify(names)})`);
  await browser.evaluate(`document.getElementById('trace-close').click()`);
  ok(await browser.evaluate(`document.getElementById('trace').hidden && !document.getElementById('matrix-block').classList.contains('with-trace')`), "Close shuts the trace");
  await browser.evaluate(`document.querySelector('#matrix th.rh button.name').click()`);
  ok(await browser.evaluate(`!document.getElementById('trace').hidden`), "a row's channel name opens its trace while Locked");
  await browser.evaluate(`document.getElementById('trace-close').click()`);
  await lockTo(browser, "direct");
  await click(browser, await cellAt(browser, "Kitchen line 2", outA(2)));
  ok(await until("in Direct a crosspoint patches at once", () => same(routesOf(ca), ["Kitchen line: 2>2", "Studio desk: 2>1"])), "in Direct, a crosspoint patches at once");
  await until("the page shows it", async () => (await cellState(browser, "Kitchen line 2", outA(2)))?.pressed === "true");
  await click(browser, await cellAt(browser, "Kitchen line 2", outA(2)));
  await until("back", () => same(routesOf(ca), routesBefore[0]));

  // A send that nobody sees: one red heading, and nothing beside its name.
  const lost = await browser.evaluate(`(() => { const th = [...document.querySelectorAll('#matrix tr.device th.rh')].find((t) => t.textContent.includes('Not found')); const g = th?.parentElement.nextElementSibling; const red = getComputedStyle(document.documentElement).getPropertyValue('--red').trim(); const p = document.createElement('i'); p.style.color = red; document.body.append(p); const want = getComputedStyle(p).color; p.remove(); return th && { red: getComputedStyle(th.querySelector('.fold-name')).color === want, others: [...document.querySelectorAll('#matrix tr.device th.rh .fold-name')].filter((n) => getComputedStyle(n).color === want).length, group: g.querySelector('.flag') === null, title: g.querySelector('button.fold').title }; })()`);
  ok(lost && lost.red && lost.others === 1 && lost.group && lost.title.includes("not found on the network"), `a send that nobody sees is under one red heading, Not found, said once (${JSON.stringify(lost)})`);

  // 7e. The focus narrows to a device and what it is connected to.
  const allRows = await browser.evaluate(`[...document.querySelectorAll('#matrix tr.device th.rh .fold-name')].map((e) => e.textContent)`);
  await browser.evaluate(`(() => { const f = document.getElementById('focus'); f.value = [...f.options].find((o) => o.textContent === 'Engine B').value; f.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  const focused = await until("the matrix focused on Engine B", async () => {
    const rowsNow = await browser.evaluate(`[...document.querySelectorAll('#matrix tr.device th.rh .fold-name')].map((e) => e.textContent)`);
    return rowsNow.length < allRows.length ? rowsNow : null;
  });
  const kept = await browser.evaluate(`localStorage.getItem('anyway-route-focus')`);
  ok(
    focused && same(focused, ["Engine B", "Engine C"]) && ["Engine A", "Not found"].every((n) => allRows.includes(n) && !focused.includes(n)) && kept && kept !== "",
    `focus on Engine B narrows the rows to its own and its feeds (${JSON.stringify([allRows, focused])}), and is kept`,
  );
  await browser.evaluate(`(() => { const f = document.getElementById('focus'); f.value = ''; f.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  ok(await until("all devices again", async () => same(await browser.evaluate(`[...document.querySelectorAll('#matrix tr.device th.rh .fold-name')].map((e) => e.textContent)`), allRows)), "All devices draws the whole matrix again");

  // 8a. The trace: a panel at 1280 px, a sheet below 1200 px.
  const traceText = (sel) => browser.evaluate(`(() => { const t = document.querySelector(${JSON.stringify(sel)}); return t && !t.hidden ? { what: (t.querySelector('p.what') || {}).textContent || '', h3: [...t.querySelectorAll('h3')].map((h) => h.textContent), quiet: (t.querySelector('p.quiet') || {}).textContent || '' } : null; })()`);
  const litCount = () => browser.evaluate(`document.querySelectorAll('#matrix td.lit').length`);
  await browser.evaluate(HELPERS);
  const deskRow = await browser.evaluate(`__cell("Studio desk 2", ${JSON.stringify(outA(1))}).dataset.row`);
  const nameOfRow = (r) => `[...document.querySelectorAll('#matrix th.rh[data-row]')].find((t) => t.dataset.row === ${JSON.stringify(r)}).querySelector('button.name')`;
  await browser.evaluate(`${nameOfRow(deskRow)}.click()`);
  const rowTrace = await traceText('#trace');
  ok(
    rowTrace && rowTrace.what.trim() !== '' && rowTrace.h3[0] === 'Starts' && /^1 · /.test(rowTrace.h3[1] ?? '') && (await litCount()) > 0 &&
      (await browser.evaluate(`document.querySelectorAll('#matrix th.rh.hl[data-trace]').length === 1 && [...document.querySelectorAll('#matrix td.lit')].some((td) => td.closest('tr').querySelector('th.rh').dataset.row === ${JSON.stringify(deskRow)})`)),
    `a trace from a row name: the core's what, Starts then 1 · …, the row's cells lit (${JSON.stringify(rowTrace)})`,
  );
  // Each step of the trace says its own level: what the card gives is silent here, and so is what
  // the sound device, opened directly, plays of it.
  const stepLevels = await until("the trace's levels", async () => {
    const l = await browser.evaluate(`[...document.querySelectorAll('#trace [data-level-of]')].map((n) => [n.dataset.levelOf[0], n.textContent])`);
    return l.some(([k, t]) => k === "s" && t === "level silent") && l.some(([k, t]) => k === "i" && t === "level silent") && l.some(([k]) => k === "p") && l;
  });
  ok(
    stepLevels.filter(([k]) => k === "p").every(([, t]) => t === "level silent") && stepLevels.some(([k]) => k === "p") && stepLevels.some(([k, t]) => k === "o" && t === "level silent"),
    `each step of a trace says its level, live (${JSON.stringify(stepLevels)})`,
  );
  await browser.evaluate(`document.getElementById('trace-close').click()`);
  ok((await litCount()) === 0, "closing the trace lights nothing");

  // A trace kept open while its route goes.
  const colOn = outA(1);
  await browser.evaluate(`[...document.querySelectorAll('#matrix th.ch[data-col]')].find((t) => t.dataset.col === ${JSON.stringify(colOn)}).querySelector('button.name').click()`);
  ok(await until("a receive's trace", async () => (await traceText('#trace'))?.what), "a receive's name opens its trace");
  await click(browser, await cellAt(browser, "Studio desk 2", colOn));
  const kept2 = await until("the trace after its route went", async () => {
    const t = await traceText('#trace');
    return t && t.quiet.includes('nothing connected') && (await browser.evaluate(`[...document.querySelectorAll('#matrix td.lit')].filter((td) => td.dataset.col !== ${JSON.stringify(colOn)}).length`)) === 0 ? t : null;
  });
  ok(kept2, `a trace kept open while its route goes: the core note, the lit path follows (only the receive's own column stays lit; the row that fed it is not) (${JSON.stringify(kept2)})`);
  await click(browser, await cellAt(browser, "Studio desk 2", colOn));
  await until("the route back", () => same(routesOf(ca), routesBefore[0]));
  await browser.evaluate(`document.getElementById('trace-close').click()`);

  // The trace moves from panel to sheet and back, the same trace.
  await browser.evaluate(`${nameOfRow(deskRow)}.click()`);
  const panelWhat = (await traceText('#trace'))?.what;
  await viewport(browser, false, 760);
  const sheet = await until("the sheet", async () => {
    const t = await traceText('#sheet');
    return t && (await browser.evaluate(`document.getElementById('trace').hidden && document.activeElement === document.getElementById('sheet-close') && document.getElementById('sheet').getAttribute('aria-modal') === 'true' && document.getElementById('sheet').getAttribute('role') === 'dialog'`)) ? t : null;
  });
  ok(sheet && sheet.what === panelWhat, `crossing 1200 px moves the trace from the panel to the sheet, the same trace, focus on Close (${JSON.stringify([panelWhat, sheet])})`);
  const inertNow = () => browser.evaluate(`['header.top', 'nav.tabs', 'main', 'footer.foot'].map((q) => document.querySelector(q).inert)`);
  ok(same(await inertNow(), [true, true, true, true]), "the page behind the open sheet is inert");
  await key(browser, 'Escape');
  ok(await browser.evaluate(`document.activeElement === ${nameOfRow(deskRow)}`) && same(await inertNow(), [false, false, false, false]), "Escape on the sheet gives focus back to the opener and the page is not inert");
  ok(await until("the sheet closed", () => browser.evaluate(`document.getElementById('sheet').hidden && document.getElementById('scrim').hidden`)), "Escape closes the sheet");
  await browser.evaluate(`${nameOfRow(deskRow)}.click()`);
  await until("the sheet again", () => browser.evaluate(`!document.getElementById('sheet').hidden`));
  await browser.evaluate(`document.getElementById('scrim').click()`);
  ok(await until("the scrim closed it", () => browser.evaluate(`document.getElementById('sheet').hidden`)) && same(await inertNow(), [false, false, false, false]), "a click on the scrim closes the sheet and the page is not inert");
  await browser.evaluate(`${nameOfRow(deskRow)}.click()`);
  await until("the sheet before the resize", () => browser.evaluate(`document.activeElement === document.getElementById('sheet-close')`));
  await viewport(browser, false, 1280);
  ok(await until("back to the panel", async () => (await traceText('#trace'))?.what === panelWhat && (await browser.evaluate(`document.getElementById('sheet').hidden`))) && same(await inertNow(), [false, false, false, false]) && (await browser.evaluate(`document.activeElement === document.getElementById('trace-close')`)), "back above 1200 px the same trace is the panel, focus on its Close, the page not inert");
  await browser.evaluate(`document.getElementById('trace-close').click()`);

  // Locked, a value opens what it comes from.
  await lockTo(browser, "locked");
  await browser.evaluate(`${nameOfRow(deskRow)}.click()`);
  const ctx = await browser.evaluate(`[...document.querySelectorAll('#trace a.ctx')].map((a) => a.textContent)`);
  const clockLink = await browser.evaluate(`(() => { const a = [...document.querySelectorAll('#trace a.ctx')].find((x) => x.previousSibling && /clock $/.test(x.previousSibling.textContent)); if (!a) return false; a.click(); return true; })()`);
  ok(clockLink && (await until("the clock's device view", () => browser.evaluate(`!document.getElementById('device').hidden`))), `in Locked mode the clock's value opens the clock's device view (${JSON.stringify(ctx)})`);
  await browser.evaluate(`location.hash = ''`);
  await until("the page again", () => browser.evaluate(`!document.getElementById('overview').hidden`));
  await browser.evaluate(`document.getElementById('trace-close') && !document.getElementById('trace').hidden && document.getElementById('trace-close').click()`);
  await lockTo(browser, "direct");

  // 7f. A long location is cut, whole in its title: B's, set by another controller (SetDeviceRole).
  const LONG = "Upstage left wing behind the second fly rail";
  await cb.setRole(LONG);
  const longLoc = await until("B's long location in the matrix", () =>
    browser.evaluate(`(() => {
      const th = [...document.querySelectorAll('#matrix tr.h-loc th')].find((x) => x.title === ${JSON.stringify(LONG)});
      const n = th && th.querySelector('.fold-name');
      return n ? { cut: n.scrollWidth > n.clientWidth || (th.classList.contains('onend') && n.scrollHeight > n.clientHeight), ellipsis: getComputedStyle(n).textOverflow, text: n.textContent } : null;
    })()`),
  );
  ok(
    longLoc && longLoc.cut && longLoc.ellipsis === "ellipsis" && longLoc.text === LONG,
    `a long location is cut with an ellipsis, whole in its title (${JSON.stringify(longLoc)})`,
  );
  await cb.setRole("");
  await until("B's location cleared", () =>
    browser.evaluate(`![...document.querySelectorAll('#matrix tr.h-loc th')].some((x) => x.title === ${JSON.stringify(LONG)})`),
  );

  // 8. Clocks: one row each.
  const clocks = await browser.evaluate(`document.querySelectorAll('#clocks tbody tr.clock').length`);
  ok(clocks >= 3, `one clock row per engine (${clocks})`);
  // No "+": five columns, no button, no row of details; the name opens the clock in full.
  const clockRow = await browser.evaluate(`(() => {
    const t = document.getElementById('clocks');
    return { head: t.tHead.rows[0].cells.length, cells: [...t.tBodies[0].rows].map((r) => r.cells.length), buttons: t.querySelectorAll('button').length, details: t.querySelectorAll('tr.details').length, plus: [...t.querySelectorAll('td, th')].filter((c) => /^[+−]$/.test(c.textContent.trim())).length };
  })()`);
  ok(clockRow.head === 5 && clockRow.cells.every((n) => n === 5) && clockRow.buttons === 0 && clockRow.details === 0 && clockRow.plus === 0, `the clocks: five columns, no "+" and no details row (${JSON.stringify(clockRow)})`);
  await browser.evaluate(`[...document.querySelectorAll('#clocks th.name a.dev')].find((a) => a.textContent === 'Engine A').click()`);
  await until("Engine A's clock in its view", () =>
    browser.evaluate(`(() => { const dt = [...document.querySelectorAll('#device dl.facts dt')].map((x) => x.textContent); return !document.getElementById('device').hidden && ['Rank', 'Quality', 'Path delay', 'Leader changes'].every((f) => dt.includes(f)); })()`),
  );
  ok(true, "a clock's name opens its view, with every detail (rank, quality, path delay, leader changes)");
  await browser.evaluate(`location.hash = ''`);
  await until("the page again", () => browser.evaluate(`!document.getElementById('overview').hidden`));

  // Let the state settle (on loopback two engines on their own clocks resync often), then the
  // pictures.
  await sleep(2500);
  const squares = await browser.evaluate(SQUARES);
  ok(squares.ok, `every crosspoint is square and the same size in every column (${JSON.stringify(squares)})`);
  // Each column device's name stands on end over its columns, in full, a link a pointer can hit
  // (as is its fold). The tall header scrolls away with the rows: the short one stands for it.
  const colHeads = await browser.evaluate(`(() => {
    const h1 = document.querySelector('#matrix tr.h-device').getBoundingClientRect().height;
    const stuck = ['blk', 'ch'].filter((c) => getComputedStyle(document.querySelector('#matrix th.' + c)).position === 'sticky');
    const names = [...document.querySelectorAll('#matrix th.device')].map((th) => {
      const n = th.querySelector('.fold-name');
      const r = n.getBoundingClientRect();
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      const fold = th.querySelector('button.fold');
      const f = fold?.getBoundingClientRect();
      const foldHit = f ? fold.contains(document.elementFromPoint(f.left + f.width / 2, f.top + f.height / 2)) : null;
      return [n.textContent, r.height > r.width, n.scrollHeight <= n.clientHeight + 1, n.contains(hit), foldHit];
    });
    return { names, h1: Math.round(h1), stuck };
  })()`);
  ok(
    colHeads.names.length === 3 && colHeads.names.every(([, onEnd, whole, hit, fold]) => onEnd && whole && hit && fold !== false),
    `every column device's name is on end, whole, and a link to click; its fold too (${JSON.stringify(colHeads.names)})`,
  );
  ok(
    colHeads.h1 > 48 && colHeads.stuck.length === 0,
    `the tall header scrolls with the rows (${JSON.stringify(colHeads)})`,
  );
  // Only the test's own engines: nothing of this computer's networks is on the page.
  const devices = await browser.evaluate(`[...document.querySelectorAll('#matrix tr.device th.rh .fold-name')].map((e) => e.textContent)`);
  ok(same(devices, ["Engine A", "Engine B", "Engine C", "Not found"]), `only the test's engines send (${JSON.stringify(devices)})`);
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-desktop.png`));
  if (SHOTS) await screenshot(browser, join(SHOTS, `square-desktop.png`));

  // 8a. A device opened: its name in the matrix's header opens it in place of the page.
  await browser.evaluate(`[...document.querySelectorAll('#matrix th.device a.dev')].find((a) => a.textContent === 'Engine A').click()`);
  await until("Engine A's device view", () =>
    browser.evaluate(`!document.getElementById('device').hidden && document.getElementById('overview').hidden && document.querySelector('#device input[data-edit="name"]')?.value === 'Engine A'`),
  );
  ok(true, "clicking an engine's name opens its device view");
  const rests = (await fetched()).filter((n) => n === "anyway_control_web_rest.wasm").length;
  ok(rests === 1, `the module's second part was fetched once (${rests})`);
  const facts = await browser.evaluate(`[...document.querySelectorAll('#device dl.facts dt')].map((x) => x.textContent)`);
  ok(["Version", "Address", "Uptime", "Access"].every((f) => facts.includes(f)), `the device view says its facts (${facts.join(", ")})`);
  // Read when the page opens, so a moment after the rest.
  const delay = await until("the input's delay", () => browser.evaluate(`[...document.querySelectorAll('#device dl.facts dt')].find((x) => x.textContent === 'Input delay')?.nextElementSibling?.textContent ?? ''`));
  ok(/^(12|25) ms$/.test(delay), `the device view says how long the input's audio waits (${delay})`);
  ok(same(facts.slice(0, 4), ["Name", "Location", "Model", "Card"]), `Location is the fact after Name, Card after Model (${facts.slice(0, 4).join(", ")})`);
  const splits = await browser.evaluate(`[...document.querySelectorAll('#device section.block')].filter((b) => ['Inputs', 'Outputs'].includes(b.querySelector('h2').textContent)).map((b) => [b.querySelector('h2').textContent, [...b.querySelectorAll('.split > div > h3')].map((h) => h.textContent)])`);
  ok(same(splits, [["Inputs", ["Jack"]], ["Outputs", ["Jack"]]]), `Inputs and Outputs are drawn by kind, one column for a device of one kind (${JSON.stringify(splits)})`);
  const setField = (sel, value) =>
    browser.evaluate(`(() => { const i = document.querySelector(${JSON.stringify(sel)}); i.value = ${JSON.stringify(value)}; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
  const confirmYes = () =>
    until("the question", () => browser.evaluate(`document.getElementById('confirm').open ? (document.getElementById('confirm-yes').click(), true) : false`));

  // The engine's name.
  await setField('#device input[data-edit="name"]', "Engine A1");
  ok(await until("A renamed", () => ca.snapshot().identity.name === "Engine A1"), "the engine's name is set (SetDeviceName), and another controller is told");

  // The Location: what is in use is suggested while typing; a near duplicate is asked about
  // before anything is written; locking drops an edit under way. B is at FOH Booth.
  await cb.setRole("FOH Booth");
  const LOC = '#device input[data-edit="location"]';
  const typeLoc = (value) =>
    browser.evaluate(`(() => { const i = document.querySelector(${JSON.stringify(LOC)}); i.focus(); i.value = ${JSON.stringify(value)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  // A key pressed where the focus is (the field, or a button of the question).
  const keyAt = (k) =>
    browser.evaluate(`(() => { (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(k)}, bubbles: true, cancelable: true })); return true; })()`);
  const enterLoc = () =>
    browser.evaluate(`(() => { document.querySelector(${JSON.stringify(LOC)}).dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); return true; })()`);
  const onDevice = () => browser.evaluate(`!document.getElementById('device').hidden`);
  await until("the Location field", () => browser.evaluate(`Boolean(document.querySelector(${JSON.stringify(LOC)}))`));
  const offered = await until("B's location suggested", async () => {
    await typeLoc("FO");
    const li = await browser.evaluate(`[...document.querySelectorAll('#device ul.suggest li')].map((li) => [li.querySelector('button').firstChild.textContent, li.querySelector('.in-use').textContent])`);
    return li.length ? li : null;
  });
  ok(same(offered, [["FOH Booth", "1 device"]]), `the Location field suggests what is in use (${JSON.stringify(offered)})`);
  const combo = await browser.evaluate(`(() => { const i = document.querySelector(${JSON.stringify(LOC)}); const ul = document.querySelector('#device ul.suggest'); return [i.getAttribute('role'), i.getAttribute('aria-expanded'), ul.getAttribute('role'), [...ul.children].map((li) => li.getAttribute('role'))]; })()`);
  ok(same(combo, ["combobox", "true", "listbox", ["option"]]), `the field is a combobox over a listbox of options (${JSON.stringify(combo)})`);
  // Escape closes the list, and the page stays open.
  await keyAt("Escape");
  const closed = await browser.evaluate(`[document.querySelector('#device ul.suggest').hidden, document.querySelector(${JSON.stringify(LOC)}).getAttribute('aria-expanded'), !document.getElementById('device').hidden]`);
  ok(same(closed, [true, "false", true]), `Escape closes the suggestions, the device page stays (${JSON.stringify(closed)})`);
  // Down, then Enter: the suggestion is written.
  await typeLoc("FO");
  await keyAt("ArrowDown");
  const marked = await browser.evaluate(`[...document.querySelectorAll('#device ul.suggest li')].map((li) => li.getAttribute('aria-selected'))`);
  await enterLoc();
  ok(
    same(marked, ["true"]) && (await until("A at FOH Booth by the suggestion", () => ca.role === "FOH Booth")),
    `Down marks the suggestion and Enter writes it (SetDeviceRole ${JSON.stringify(ca.role)}; marked ${JSON.stringify(marked)})`,
  );
  await ca.setRole("");
  await until("A's field empty again", () => browser.evaluate(`document.querySelector(${JSON.stringify(LOC)})?.value === ''`));
  // A near duplicate: asked first; Escape on the question closes it, nothing written, the page stays.
  const question = () => browser.evaluate(`(() => { const p = document.querySelector('#device .dup p'); return p ? p.textContent : null; })()`);
  await typeLoc("fohbooth");
  await enterLoc();
  const asked = await until("the near-duplicate question", question);
  await sleep(500);
  ok(asked === "Use FOH Booth?" && ca.role === "", `a near duplicate is asked about before saving (${asked}; A's DeviceRole ${JSON.stringify(ca.role)})`);
  const onTake = await browser.evaluate(`document.activeElement?.dataset?.edit ?? ''`);
  await keyAt("Escape");
  await sleep(500);
  const dropped = { question: await question(), device: await onDevice(), role: ca.role, focus: await browser.evaluate(`document.activeElement?.dataset?.edit ?? ''`) };
  ok(
    onTake === "loc-take" && dropped.question === null && dropped.device && dropped.role === "" && dropped.focus === "location",
    `Escape on the question closes it as Keep: nothing written, the page stays, the focus on the field (${onTake}; ${JSON.stringify(dropped)})`,
  );
  await typeLoc("fohbooth");
  await enterLoc();
  await until("the question again", question);
  await browser.evaluate(`document.querySelector('#device button[data-edit="loc-take"]').click()`);
  ok(await until("A at FOH Booth", () => ca.role === "FOH Booth"), "taking the location in use writes it (SetDeviceRole)");
  const answeredFocus = await until("the focus back on the field", () =>
    browser.evaluate(`document.activeElement === document.querySelector(${JSON.stringify(LOC)})`),
  );
  ok(answeredFocus, "once answered, the focus is on the Location field, not the page's body");
  // Locked while it is typed: the engine's value is back, and nothing is written.
  await until("the field drawn anew", () => browser.evaluate(`document.querySelector(${JSON.stringify(LOC)})?.value === 'FOH Booth'`));
  await typeLoc("Stage");
  await lockTo(browser, "locked");
  await sleep(500);
  const lockedField = await browser.evaluate(`(() => { const i = document.querySelector(${JSON.stringify(LOC)}); return { value: i.value, disabled: i.disabled, title: i.title }; })()`);
  ok(
    lockedField.value === "FOH Booth" && ca.role === "FOH Booth",
    `locking drops an edit under way (${JSON.stringify(lockedField)}; A's DeviceRole ${JSON.stringify(ca.role)})`,
  );
  const held = await browser.evaluate(`[...document.querySelectorAll('#device input, #device select, #device button[data-edit]')].filter((c) => !c.disabled || c.title !== 'Locked: unlock to edit').map((c) => c.dataset.edit || c.tagName)`);
  ok(held.length === 0, `Locked: every control that writes is disabled, titled "Locked: unlock to edit" (${JSON.stringify(held)})`);
  await lockTo(browser, "direct");
  // A blank text clears it: A is under No location again.
  await until("the field enabled", () => browser.evaluate(`document.querySelector(${JSON.stringify(LOC)})?.disabled === false`));
  await typeLoc("  ");
  await enterLoc();
  ok(await until("A's location cleared", () => ca.role === ""), "a blank Location clears it (SetDeviceRole \"\")");
  // The matrix (drawn behind the device page) has A's columns under "This device", as before.
  const locOfA = () =>
    browser.evaluate(`(() => {
      const spans = (tr, pick) => { let at = 0; const out = []; for (const th of tr.cells) { if (!th.classList.contains('corner')) out.push([at, at + th.colSpan, pick(th)]); if (!th.classList.contains('corner')) at += th.colSpan; } return out; };
      const locs = spans(document.querySelector('#matrix tr.h-loc'), (th) => th.title);
      const dev = spans(document.querySelector('#matrix tr.h-device'), (th) => th.dataset.engine || '').find((d) => d[2] === ${JSON.stringify(keyA)});
      const loc = dev && locs.find((l) => l[0] <= dev[0] && dev[1] <= l[1]);
      return loc ? loc[2] : null;
    })()`);
  const aUnder = await until("A in the matrix", locOfA);
  ok(aUnder === "This device", `the matrix keeps A under "This device", whatever its location (${aUnder})`);
  await cb.setRole("");
  await until("B's location cleared", () => cb.role === "");
  // A send's name, typed and Entered: the question it raises stays open (the same Enter pressed
  // its first button, Keep, and nothing was renamed: 12-28). Escape first puts it back.
  const NAME = '#device input[data-edit="send-name"][data-id="1"]';
  // Its last letter typed by a key (a value set by a script raises no change when the field is left).
  const typeName = async (v) => {
    await browser.evaluate(`(() => { const i = document.querySelector(${JSON.stringify(NAME)}); i.focus(); i.value = ${JSON.stringify(v.slice(0, -1))}; i.setSelectionRange(i.value.length, i.value.length); return true; })()`);
    await browser.keyDown(v.at(-1));
    await browser.keyUp(v.at(-1));
  };
  await typeName("Not thiss");
  await key(browser, "Escape", "Escape", 27);
  const back = await browser.evaluate(`[document.querySelector(${JSON.stringify(NAME)}).value, document.getElementById('confirm').open]`);
  await typeName("Studio mics");
  await key(browser, "Enter", "Enter", 13);
  await sleep(300);
  const nameAsked = await browser.evaluate(`document.getElementById('confirm').open`);
  ok(back[1] === false && back[0] !== "Not thiss" && nameAsked, `a send's name: Escape puts it back, Enter asks and the question stays (${JSON.stringify([back, nameAsked])})`);
  await confirmYes();
  ok(await until("A's send renamed", () => sendsOf(ca.snapshot()).find((x) => x.id === 1)?.name === "Studio mics"), "a send is renamed, once asked (SetEndpointUserLabel)");
  // A send's pick of inputs, in the device view: channel 1 carries input 2, then a third channel.
  await until("the send's pick drawn", () => browser.evaluate(`Boolean(document.querySelector('#device select[data-edit="send-pick"][data-id="1"][data-k="1"]'))`));
  await setField('#device select[data-edit="send-pick"][data-id="1"][data-k="1"]', "2");
  ok(await until("A's send carries input 2 twice", () => sendOf(ca, 1) === "2,2"), "the device view: Studio mics' channel 1 now carries input 2 (SetEndpointChannelMap)");
  await until("the pick drawn anew", () => browser.evaluate(`document.querySelector('#device select[data-edit="send-pick"][data-id="1"][data-k="1"]')?.value === '2'`));
  await setField('#device select[data-edit="send-ch"][data-id="1"]', "3");
  await confirmYes();
  ok(await until("A's send has three channels", () => sendOf(ca, 1) === "2,2,1"), "more channels, once asked: the third carries the input after the last (SetEndpointChannelMap)");
  // A subscription's label.
  const subId = subscriptionsOf(ca.snapshot())[0].id;
  await setField(`#device input[data-edit="sub-label"][data-id="${subId}"]`, "Monitor");
  ok(
    await until("A's subscription labelled", () => (ca.snapshot().endpoints ?? []).find((e) => e.IDInternal === subId)?.UserLabel === "Monitor"),
    "a subscription's label is set (SetEndpointUserLabel)",
  );
  // Its delay, in milliseconds: chosen, refused outside 1 to 250, and automatic again.
  const DELAY = `#device input[data-edit="sub-delay"][data-id="${subId}"]`;
  const delayIs = (v) => browser.evaluate(`document.querySelector(${JSON.stringify(DELAY)})?.dataset.was === ${JSON.stringify(v)}`);
  await until("the delay automatic", () => delayIs(""));
  await setField(DELAY, "40,5 ms");
  ok(await until("the delay chosen", () => delayIs("40.5")), "a delay is chosen for a subscription (SetLinkOffset), and read back");
  await setField(DELAY, "400");
  ok(await browser.evaluate(`document.querySelector(${JSON.stringify(DELAY)}).value === "40.5"`), "one out of range is not taken");
  await setField(DELAY, "");
  ok(await until("the delay automatic again", () => delayIs("")), "an empty field makes it automatic again");
  // A new channel count asks first: what receives the send joins it again.
  await until("the send's row drawn anew", () => browser.evaluate(`document.querySelector('#device select[data-edit="send-ch"][data-id="1"]')?.value === '3'`));
  await setField('#device select[data-edit="send-ch"][data-id="1"]', "2");
  await confirmYes();
  ok(await until("A's send has two channels", () => sendOf(ca, 1) === "2,2"), "fewer channels, once asked: the send carries two (SetEndpointChannelMap)");
  // Channel 1 without an input, and with one again: channel 2 stays channel 2.
  const PICK1 = '#device select[data-edit="send-pick"][data-id="1"][data-k="1"]';
  await until("the row drawn", () => browser.evaluate(`document.querySelector(${JSON.stringify(PICK1)})?.options[0]?.textContent === "No input"`));
  await setField(PICK1, "0");
  ok(await until("channel 1 without an input", () => sendOf(ca, 1) === "0,2"), `No input: the send's channel 1 is left out, 2 keeps its number (${sendOf(ca, 1)})`);
  await until("it is said", () => browser.evaluate(`document.querySelector('#device .picks-inline .dup')?.textContent === "No input: silent, channel numbers stay"`));
  ok(await browser.evaluate(`!document.querySelector(${JSON.stringify(PICK1)}).classList.contains("problem") && ![...document.querySelector('#device select[data-edit="send-pick"][data-id="1"][data-k="2"]').options].some((o) => o.value === "0")`), "it is no fault, and the only channel with an input cannot lose it");
  if (SHOTS) await screenshot(browser, join(SHOTS, "no-input-device.png"));
  await viewport(browser, true, 390, 844);
  await sleep(600);
  ok(await browser.evaluate(`document.documentElement.scrollWidth <= document.documentElement.clientWidth`), "No input: nothing stands out at the side on a phone");
  if (SHOTS) await screenshot(browser, join(SHOTS, "no-input-device-phone.png"));
  await viewport(browser, false);
  await browser.evaluate(`location.hash = '#'`);
  await until("the matrix says it", () => browser.evaluate(`[...document.querySelectorAll('#matrix th.rh')].some((h) => /No input/.test(h.innerText))`));
  ok(true, "the matrix: the send's channel is \"No input\"");
  if (SHOTS) await screenshot(browser, join(SHOTS, "no-input-matrix.png"));
  await browser.evaluate("history.back()");
  await until("the pick again", () => browser.evaluate(`Boolean(document.querySelector(${JSON.stringify(PICK1)}))`));
  await setField(PICK1, "2");
  ok(await until("channel 1 has an input again", () => sendOf(ca, 1) === "2,2"), "and it is put back");
  await until("the count drawn", () => browser.evaluate(`document.querySelector('#device select[data-edit="send-ch"][data-id="1"]')?.value === '2'`));
  await setField('#device select[data-edit="send-ch"][data-id="1"]', "4");
  await confirmYes();
  ok(await until("A's send has four channels", () => sendOf(ca, 1).split(",").length === 4), `more channels, once asked: ${sendOf(ca, 1)}`);
  // A new address, once asked.
  const before = sendsOf(ca.snapshot()).find((x) => x.id === 1).destination;
  await browser.evaluate(`document.querySelector('#device button[data-edit="repick"][data-id="1"]').click()`);
  await confirmYes();
  const moved = await until("A's send moved", () => {
    const d = sendsOf(ca.snapshot()).find((x) => x.id === 1).destination;
    return d && d !== before ? d : null;
  });
  ok(moved, "a send is given a new address, once asked (RepickSendGroup)");
  // One of a person's choice; what is no address changes nothing.
  const addressField = '#device input[data-edit="send-address"][data-id="1"]';
  await until("the address drawn", () => browser.evaluate(`document.querySelector('${addressField}')?.value === ${JSON.stringify(moved)}`));
  await setField(addressField, "239.69.77.7");
  ok(await until("the field as it was", () => browser.evaluate(`document.querySelector('${addressField}')?.value === ${JSON.stringify(moved)}`)), "an address with no port is not taken");
  await setField(addressField, "239.69.77.7:5010");
  await confirmYes();
  ok(await until("A's send at the address given", () => sendsOf(ca.snapshot()).find((x) => x.id === 1).destination === "239.69.77.7:5010"), "a send goes to the address given, once asked");
  // Identify: the page that A serves shows A's name, and no longer than 10 s.
  await browser.evaluate(`document.querySelector('#device button[data-edit="identify"]').click()`);
  ok(await until("the name over the page", () => browser.evaluate(`(document.getElementById("identify")?.textContent ?? "") !== ""`)), "Identify shows the computer's name on the page it serves");
  await sleep(10_500);
  ok(await until("the name gone", () => browser.evaluate(`document.getElementById("identify") === null`)), "and ends by itself");
  // Off, once asked; on again without a question.
  await until("the switch drawn", () => browser.evaluate(`document.querySelector('#device input[data-edit="send-on"][data-id="1"]')?.checked === true`));
  await browser.evaluate(`document.querySelector('#device input[data-edit="send-on"][data-id="1"]').click()`);
  await confirmYes();
  ok(await until("A's send off", () => sendsOf(ca.snapshot()).find((x) => x.id === 1)?.fine === 0), "a send is turned off, once asked (ApplyEndpointCommand)");
  await until("the switch drawn off", () => browser.evaluate(`document.querySelector('#device input[data-edit="send-on"][data-id="1"]')?.checked === false`));
  await browser.evaluate(`document.querySelector('#device input[data-edit="send-on"][data-id="1"]').click()`);
  ok(await until("A's send on", () => (sendsOf(ca.snapshot()).find((x) => x.id === 1)?.fine ?? 0) !== 0), "and on again");
  const history = await until("the history lists the changes", () =>
    browser.evaluate(`(() => { const t = document.getElementById('device').innerText; return /History/.test(t) && document.querySelectorAll('#device ul.events li').length > 0; })()`),
  );
  ok(history, "the device view lists the engine's history (GetHistory, HistoryAdded)");
  // Channel labels: an output's and an input's name (SetPortName), kept in the patch, shown in
  // the matrix's headers.
  await setField('#device input[data-edit="port-name"][data-dir="out"][data-id="1"]', "Speakers L");
  ok(
    await until("A's output 1 named", () => portsOf(ca.snapshot()).outputs.find((o) => o.index === 1)?.name === "Speakers L"),
    "an output is named (SetPortName), and another controller is told",
  );
  await setField('#device input[data-edit="port-name"][data-dir="in"][data-id="1"]', "Mic");
  ok(
    await until("A's input 1 named", () => portsOf(ca.snapshot()).inputs.find((o) => o.index === 1)?.name === "Mic"),
    "an input is named (SetPortName)",
  );
  ok(
    readFileSync(join(temp, "A", "patch.toml"), "utf8").includes('"Speakers L"'),
    "the name is kept in the engine's patch file",
  );
  // The metrics link: the engine's MetricsURL.
  const metricsHref = await until("the metrics link", () =>
    browser.evaluate(`(() => { const a = [...document.querySelectorAll('#device dl.facts a')].find((x) => x.textContent.includes('/metrics')); return a ? a.href : null; })()`),
  );
  ok(metricsHref === `http://127.0.0.1:${metrics}/metrics`, `the device view links the engine's metrics (${metricsHref})`);
  // A second path (ST 2022-7) for the subscription the page made (in a set of its own), then removed.
  const pathSub = subscriptionsOf(ca.snapshot())[0];
  await until("the path field drawn", () => browser.evaluate(`Boolean(document.querySelector('#device input[data-edit="path2"][data-id="${pathSub.id}"]'))`));
  await setField(`#device input[data-edit="path2"][data-id="${pathSub.id}"]`, "239.69.250.1:5006");
  await confirmYes();
  const second = await until("A's subscription has a second path", () => subscriptionsOf(ca.snapshot()).find((x) => x.id === pathSub.id)?.second);
  ok(second && second.destination === "239.69.250.1:5006", `a second path is added in the subscription's set (AddEndpoint): ${second && second.destination}`);
  ok(
    await until("the path drawn", () => browser.evaluate(`document.getElementById('device').innerText.includes('239.69.250.1:5006')`)),
    "the device view shows the second path's address",
  );
  await browser.evaluate(`document.querySelector('#device button[data-edit="path2-remove"][data-id="${pathSub.id}"]').click()`);
  await confirmYes();
  ok(
    await until("the second path gone", () => {
      const x = subscriptionsOf(ca.snapshot()).find((y) => y.id === pathSub.id);
      return x && x.second === null;
    }),
    "the second path is removed by its own ID (DeleteEndpoint); the subscription stays",
  );
  const deviceWords = await browser.evaluate(`document.getElementById("device").innerText`);
  ok(!/unknown/i.test(deviceWords), "the device view says no \"unknown\"");
  await sleep(1500);
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-device.png`));
  // Back: the crumb.
  await browser.evaluate(`document.querySelector('#device .crumb a').click()`);
  await until("the page again", () => browser.evaluate(`!document.getElementById('overview').hidden && document.getElementById('device').hidden`));
  ok(true, "the crumb goes back to the page");
  ok(
    await until("the matrix header renamed", () =>
      browser.evaluate(`[...document.querySelectorAll('#matrix th.ch')].some((t) => t.dataset.col === ${JSON.stringify(outA(1))} && t.textContent.includes('Speakers L'))`),
    ),
    "the output's name is the matrix's column header",
  );
  ok(
    await browser.evaluate(`![...document.querySelectorAll('#matrix th.rh .label')].some((t) => t.textContent === 'Mic')`),
    "an input is no matrix row (a send's pick is made in the device view)",
  );

  // 8b. Clear: alerts are acknowledged, not dropped; events are cut off, not deleted.
  await until("an alert (C's stream is missing: silence)", () => browser.evaluate(`document.querySelectorAll('#alerts li').length > 0`), 30000);
  await browser.evaluate(`document.getElementById('alerts-clear').click()`);
  const acked = await until("acknowledged", () =>
    browser.evaluate(`(() => { const n = document.querySelectorAll('#alerts li').length; const a = document.getElementById('alerts-acked'); return n === 0 && !a.hidden ? a.textContent : null; })()`),
  );
  ok(acked, `Clear acknowledges the alerts standing; they stay listed as "${acked}"`);
  ok(
    await until("acknowledged on the engine", () => [ca, cb, cc].some((c) => (c.snapshot().acknowledgedAlerts ?? []).length > 0)),
    "the acknowledgement is kept by the engine (AcknowledgeAlert): another controller reads it",
  );

  await browser.evaluate(`document.getElementById('alerts-acked').click()`);
  ok(
    await browser.evaluate(`!document.getElementById('alerts-acked-list').hidden && document.querySelectorAll('#alerts-acked-list li').length > 0`),
    "the acknowledged alerts open on a click",
  );
  await browser.evaluate(`document.querySelector('details.events-block').open = true`);
  await until("events", () => browser.evaluate(`document.querySelectorAll('#events li').length > 0`));
  await browser.evaluate(`document.getElementById('events-clear').click()`);
  ok(await until("events cleared", () => browser.evaluate(`document.querySelectorAll('#events li').length === 0`)), "Clear empties the events shown");
  ok(
    await until("the cutoff on the engines", () => [ca, cb, cc].every((c) => Number(c.snapshot().eventsCleared?.seq ?? 0) > 0)),
    "the events' cutoff is kept by each engine (ClearEvents): another controller reads it",
  );
  // Pressed again where the page says so: a row that came at that moment had moved the cell.
  for (let n = 0; n < 5; n++) {
    await click(browser, await cellAt(browser, "Kitchen line 2", outA(2)));
    await sleep(500);
    if (!(await browser.evaluate(`document.body.innerText.includes("The matrix moved as you pressed")`))) break;
  }
  ok(
    await until("a newer event shows", () => browser.evaluate(`document.querySelectorAll('#events li').length > 0`)),
    "an event after the clear is shown",
  );
  // This browser forgets what it kept: the engines still say it, as to any other browser.
  await browser.evaluate(`localStorage.clear()`);
  await browser.navigate(url);
  await pageRead(browser, 3);
  ok(
    await until("still acknowledged after a reload", async () => {
      // Alerts raised since the clear stand; those the engines keep acknowledged are listed so.
      const kept = [ca, cb, cc].map((c) => (c.snapshot().acknowledgedAlerts ?? []).length).reduce((x, y) => x + y, 0);
      const shown = await browser.evaluate(
        `(() => { const a = document.getElementById('alerts-acked'); return a.hidden ? 0 : parseInt(a.textContent, 10); })()`,
      );
      return kept > 0 && shown === kept;
    }),
    "acknowledged alerts stay acknowledged with this browser's storage cleared (kept by the engines)",
  );
  await browser.evaluate(`document.querySelector('details.events-block').open = true`);
  ok(
    await until("the cleared events stay hidden", async () => {
      const after = [ca, cb, cc]
        .map((c) => (c.snapshot().events ?? []).filter((e) => Number(e.seq) > Number(c.snapshot().eventsCleared?.seq ?? 0)).length)
        .reduce((a, b) => a + b, 0);
      const shown = await browser.evaluate(`document.querySelectorAll('#events li').length`);
      return shown === Math.min(after, 10);
    }),
    "events cleared stay hidden with this browser's storage cleared (the engines' cutoff)",
  );

  // A subscription another controller made in no redundant set: a second path makes it again in one.
  await browser.evaluate(`location.hash = ${JSON.stringify(`#device=${encodeURIComponent(`engine:${keyC}`)}`)}`);
  const cSub = subscriptionsOf(cc.snapshot())[0];
  await until("C's path field", () => browser.evaluate(`Boolean(document.querySelector('#device input[data-edit="path2"][data-id="${cSub.id}"]'))`));
  await setField(`#device input[data-edit="path2"][data-id="${cSub.id}"]`, "239.69.250.2:5004");
  await confirmYes();
  const remade = await until("C's subscription made again with a second path", () => {
    const subs = subscriptionsOf(cc.snapshot());
    return subs.length === 1 && subs[0].id !== cSub.id && subs[0].second ? subs[0] : null;
  });
  ok(
    remade && remade.second.destination === "239.69.250.2:5004" && same(routesOf(cc), [`${MARKUP}: 1>1`]),
    "a subscription in no set is made again in one, its route kept, with the second path",
  );
  await browser.evaluate(`location.hash = ''`);
  await until("the page again", () => browser.evaluate(`!document.getElementById('overview').hidden`));

  // 9. The phone: the matrix, drawn in place of the picker list; a tap acts, a long press says first.
  await viewport(browser, true);
  const phoneGrid = await until("the matrix on a phone", () =>
    browser.evaluate(`(() => {
      const m = document.querySelector('.phone-grid table.matrix');
      return m && !m.hidden && m.getBoundingClientRect().height > 0 ? { lists: Boolean(document.getElementById('lists')), squares: ${SQUARES} } : null;
    })()`),
  );
  ok(!phoneGrid.lists && phoneGrid.squares.ok, `on a phone the matrix is drawn, no list, every crosspoint square (${JSON.stringify(phoneGrid.squares)})`);
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-phone.png`));
  if (SHOTS) await screenshot(browser, join(SHOTS, `square-phone.png`));
  // A phone on its side, or a small tablet: the matrix again, its cells square.
  await viewport(browser, false, 760);
  await until("the matrix at 760 px", () => browser.evaluate(`!document.getElementById('matrix').hidden`));
  const narrowSquares = await browser.evaluate(SQUARES);
  ok(narrowSquares.ok, `at 760 px every crosspoint is square and the same size (${JSON.stringify(narrowSquares)})`);
  if (SHOTS) await screenshot(browser, join(SHOTS, `square-narrow.png`));
  await viewport(browser, true);
  await until("the phone grid again", () => browser.evaluate(`Boolean(document.querySelector('.phone-grid table.matrix'))`));
  await browser.evaluate(`location.hash = ${JSON.stringify(`#device=${encodeURIComponent(`engine:${keyB}`)}`)}`);
  await until("B's device view on a phone", () => browser.evaluate(`!document.getElementById('device').hidden`));
  await sleep(800);
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-device-phone.png`));
  await browser.evaluate(`location.hash = ''`);
  await until("the phone grid again", () => browser.evaluate(`!document.getElementById('overview').hidden`));
  await headerStands(browser);
  await lockTo(browser, "direct");
  await lockTo(browser, "direct");
  const kitchenC2 = outputColKey(keyC, 2);
  {
    const at = await cellAt(browser, "Kitchen line 1", kitchenC2);
    await settled(browser);
  await browser.touchDown(at);
    await sleep(600);
    const said = await until("the callout", () => browser.evaluate(`(() => { const c = document.querySelector('.callout[role=tooltip]'); return c ? { from: c.querySelector('.from')?.textContent ?? '', lines: c.querySelectorAll('p').length, tapped: document.querySelectorAll('td.tapped').length } : null; })()`));
    // The core's words for this cell: its crossing, whose label is the cell's aria-label.
    const words = await browser.evaluate(`(() => { ${HELPERS}; const c = document.querySelector('.callout'); const b = __cell("Kitchen line 1", ${JSON.stringify(kitchenC2)}); return { to: c.querySelectorAll('p')[1].textContent, then: c.querySelector('.then').textContent, label: b.getAttribute('aria-label') }; })()`);
    ok(
      said.lines === 3 &&
        said.tapped === 1 &&
        said.from === "Engine B · Kitchen line · 1 In 1" &&
        words.to.startsWith("→ Engine C ") &&
        words.label.includes(words.to.slice(2)) &&
        words.label.startsWith("Kitchen line 1 → ") &&
        words.then === "let go to connect",
      `a long press says the crossing before acting (${JSON.stringify({ said, words })})`,
    );
    await sleep(500);
    ok(!routesOf(cc).includes("Kitchen line: 1>2"), "a long press routes nothing while the finger is down");
    await browser.touchUp();
    ok(
      await until("C plays Kitchen line 1 on output 2", () => routesOf(cc).includes("Kitchen line: 1>2")),
      "phone: letting go after a long press makes the route (AES70)",
    );
    ok(await until("the callout gone", () => browser.evaluate(`!document.querySelector('.callout') && !document.querySelector('td.tapped')`)), "the callout goes when the finger does");
    // Off again, then a long press moved away from its cell does nothing.
    await tap(browser, await cellAt(browser, "Kitchen line 1", kitchenC2));
    await until("off", () => !routesOf(cc).includes("Kitchen line: 1>2"));
    const from = await cellAt(browser, "Kitchen line 1", kitchenC2);
    await settled(browser);
  await browser.touchDown(from);
    await sleep(600);
    await browser.touchMove({ x: from.x, y: from.y + 120 });
    await browser.touchUp();
    await sleep(500);
    ok(!routesOf(cc).includes("Kitchen line: 1>2") && (await browser.evaluate(`!document.querySelector('.callout')`)), "a press moved past its cell is cancelled, nothing done");
    // The grid scrolled, a press on a sticky channel header or name is that control's, never a hidden cell's.
    await browser.evaluate(`(() => { document.dispatchEvent(new WheelEvent('wheel')); const w = document.querySelector('.phone-grid'); w.scrollLeft = 60; w.scrollTop = 60; })()`);
    await sleep(200);
    const stuck = await browser.evaluate(`(() => {
      const hs = [...document.querySelectorAll('#matrix thead tr.h-channel th.ch')].map((t) => t.getBoundingClientRect()).filter((r) => r.left > 150 && r.right < innerWidth);
      const nm = document.querySelector('#matrix tbody th.rh');
      const r = hs[0];
      const n = nm.getBoundingClientRect();
      return { head: r ? { x: r.left + r.width / 2, y: r.top + 4 } : null, name: { x: n.left + 4, y: Math.max(n.top, 0) + 4 } };
    })()`);
    const before = JSON.stringify([routesOf(ca), routesOf(cb), routesOf(cc)]);
    if (stuck.head) {
      await settled(browser);
  await browser.touchDown(stuck.head);
      await sleep(600);
      const shown = await browser.evaluate(`Boolean(document.querySelector('.callout'))`);
      await browser.touchUp();
      await sleep(400);
      ok(!shown && JSON.stringify([routesOf(ca), routesOf(cb), routesOf(cc)]) === before, "a press on a sticky header in a scrolled phone grid shows no callout and routes nothing");
    }
    await settled(browser);
  await browser.touchDown(stuck.name);
    await sleep(600);
    const shownName = await browser.evaluate(`Boolean(document.querySelector('.callout'))`);
    await browser.touchUp();
    await sleep(400);
    ok(!shownName && JSON.stringify([routesOf(ca), routesOf(cb), routesOf(cc)]) === before, "a press on a sticky name in a scrolled phone grid shows no callout and routes nothing");
    await browser.evaluate(`(() => { const t = [...document.querySelectorAll('[role=dialog] button')].find((x) => x.textContent === 'Close'); if (t) t.click(); const w = document.querySelector('.phone-grid'); w.scrollLeft = 0; w.scrollTop = 0; })()`);
  }
  // A tap on a cell acts, on the nearest of them.
  await tap(browser, await cellAt(browser, "Kitchen line 1", kitchenC2));
  ok(
    await until("C plays Kitchen line 1 on output 2", () => routesOf(cc).includes("Kitchen line: 1>2")),
    "phone: a tap on Kitchen line 1 for Engine C output 2 routes it (AES70)",
  );
  await viewport(browser, false);

  // 10. An engine that goes away: its routes are drawn unknown, its crosspoints not usable.
  cc.close();
  C.child.stoppedByTest = true;
  C.child.kill("SIGINT");
  const gone = await until(
    "C's column lost",
    async () => {
      const s = await cellState(browser, "Kitchen line 1", outputColKey(keyC, 2));
      return s && s.kind === "unknown" && s.disabled === "true" ? s : null;
    },
    20000,
  );
  ok(gone, `an engine gone: ${gone.label}`);

  ok(browser.errors.length === 0, `no script errors in the page${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  ca.close();
  cb.close();
  return browser;
}

// --- the signal tree

/**
 * The tree: every send a root under its location, the engines that play it branches, the outputs
 * leaves. Two engines of their own: TA sends "Tree desk", TB plays it.
 */
async function signalTree(browser) {
  const aWeb = await freePort();
  const allow = ["--allow-page", `http://127.0.0.1:${aWeb}`];
  const A = await startEngine("TA", ["--page", PAGE], aWeb);
  const B = await startEngine("TB", allow);
  const ca = await checker(A);
  const cb = await checker(B);
  await firstSend(ca, "Tree desk");
  const keyA = normalUrl(`ws://127.0.0.1:${A.web}/`);
  const keyB = normalUrl(B.ws);
  await viewport(browser, false);
  await browser.evaluate(`localStorage.clear()`).catch(() => {});
  await browser.navigate(`http://127.0.0.1:${A.web}/?engine=${encodeURIComponent(B.ws)}`);
  await until("the matrix with Tree desk", () => browser.evaluate(`[...document.querySelectorAll('#matrix tr.group .fold-name')].some((e) => e.textContent === 'Tree desk')`));
  await pageRead(browser, 2);
  await click(browser, await cellAt(browser, "Tree desk 1", outputColKey(keyB, 1)));
  ok(await until("B plays Tree desk 1", () => same(routesOf(cb), ["Tree desk: 1>1"])), "tree: Engine TB plays Tree desk channel 1");
  const tree = (js) => browser.evaluate(`(() => { const t = document.getElementById('tree'); if (!t || document.getElementById('view-tree').hidden) return null; return ${js}; })()`);
  await browser.evaluate(`location.hash = '#tree'`);
  const roots = await until("the tree's roots", () =>
    tree(`(() => { const rows = [...t.querySelectorAll('tbody tr')]; const root = rows.find((r) => r.classList.contains('root')); if (!root || !rows.some((r) => r.classList.contains('branch'))) return null; return { first: rows[0].className, loc: rows[0].textContent, roots: rows.filter((r) => r.classList.contains('root')).map((r) => r.querySelector('td').textContent), head: t.querySelector('thead').textContent }; })()`),
  );
  ok(
    roots.first === "loc" && roots.roots.some((r) => r.includes("Engine TA") && r.includes("Tree desk")) && roots.head.includes("Send → receive → where it goes") && roots.head.includes("Late"),
    `tree: the roots are sends, under a location (${JSON.stringify(roots)})`,
  );
  // The trace as drawn: its heading line and the kinds of its steps.
  const traceText = () =>
    browser.evaluate(`(() => { const t = [document.getElementById('trace'), document.getElementById('sheet')].find((x) => !x.hidden); if (!t) return null; return { what: t.querySelector('.what')?.textContent ?? '', kinds: [...t.querySelectorAll('ol.steps > li > .k')].map((k) => k.textContent) }; })()`);
  const closeTrace = () => browser.evaluate(`[document.getElementById('trace-close'), document.getElementById('sheet-close')].find((b) => b.offsetParent !== null).click()`);
  // A branch opens its trace on the receive.
  await browser.evaluate(`document.querySelector('#tree tr.branch button').click()`);
  const rx = await until("the receive trace", async () => {
    const t = await traceText();
    return t && t.what.includes('Engine TB') ? t : null;
  });
  ok(rx.what === "Tree desk 1 → Engine TB Out 1", `tree: a branch opens a Receive trace (${JSON.stringify(rx)})`);
  await closeTrace();
  // A root opens a Send trace, on its first channel.
  await browser.evaluate(`document.querySelector('#tree tr.root button.open').click()`);
  const tx = await until("the send trace", async () => {
    const t = await traceText();
    return t && t.what.startsWith('Tree desk ·') ? t : null;
  });
  ok(tx.what === "Tree desk · 1 In 1" && tx.kinds.includes("Send"), `tree: a root opens a Send trace on its first channel (${JSON.stringify(tx)})`);
  ok(tx.what !== rx.what, "tree: the root's trace is not the branch's");
  await closeTrace();
  // A fold hides a root's branches and shows them again.
  const branches = () => browser.evaluate(`document.querySelectorAll('#tree tr.branch').length`);
  ok((await branches()) >= 1, "tree: the root has its branch");
  await browser.evaluate(`document.querySelector('#tree tr.root button.fold').click()`);
  ok(await until("the root folded", async () => (await branches()) === 0), "tree: folding a root hides its branches");
  await browser.evaluate(`document.querySelector('#tree tr.root button.fold').click()`);
  ok(await until("the root unfolded", async () => (await branches()) >= 1), "tree: unfolding shows them again");
  // Engine TA's send off, once asked; TB still plays it.
  await browser.evaluate(`location.hash = ${JSON.stringify(`#device=${encodeURIComponent(`engine:${keyA}`)}`)}`);
  await until("the switch drawn", () => browser.evaluate(`document.querySelector('#device input[data-edit="send-on"][data-id="1"]')?.checked === true`));
  await browser.evaluate(`document.querySelector('#device input[data-edit="send-on"][data-id="1"]').click()`);
  await until("the question", () => browser.evaluate(`document.getElementById('confirm').open ? (document.getElementById('confirm-yes').click(), true) : false`));
  await until("TA's send off", () => sendsOf(ca.snapshot()).find((x) => x.id === 1)?.fine === 0);
  await browser.evaluate(`location.hash = '#tree'`);
  await browser.evaluate(`document.querySelector('#view-tree input[type=checkbox]').click()`);
  const bad = await until("problems only", () =>
    tree(`(() => { const rows = [...t.querySelectorAll('tbody tr')]; const b = rows.find((r) => r.classList.contains('branch')); const leaf = rows.find((r) => r.classList.contains('leaf')); const root = rows.find((r) => r.classList.contains('root')); if (!b || !root || !root.querySelector('td.problem') || !leaf) return null; return { branch: b.textContent, roots: rows.filter((r) => r.classList.contains('root')).length, branches: rows.filter((r) => r.classList.contains('branch')).length, leaf: leaf.textContent }; })()`),
    20000,
  );
  // The send turned off is the first bad step (red, on the root); the receive after it is "after a problem", not red again.
  ok(bad.roots === 1 && bad.branches === 1 && bad.branch.includes("after a problem") && bad.leaf.includes("after a problem"), `tree: problems only keeps the bad path (${JSON.stringify(bad)})`);
  await browser.evaluate(`document.querySelector('#view-tree input[type=checkbox]').click()`);
  // An alert about a receive opens its trace: TB's alert (Tree desk gone silent), its text
  // clicked in the Alerts tab, shows the Matrix tab with the trace on TB's receive.
  await browser.evaluate(`location.hash = '#alerts'`);
  // A focused alert link keeps the focus across the redraws (every 5 s): TB's no-sound alert,
  // which stands while TA's send is off (a resync alert may end and come again meanwhile).
  await until("TB's alert link, focused", () =>
    browser.evaluate(`(() => {
      const li = [...document.querySelectorAll('#alerts li')].find((l) => (l.querySelector('.who')?.textContent ?? '').startsWith('Engine TB · ') && !/resync/.test(l.querySelector('a.ctx')?.textContent ?? ''));
      const a = li && li.querySelector('a.ctx');
      if (!a) return null;
      a.focus();
      window.__focused = a;
      return document.activeElement === a;
    })()`),
    30000,
  );
  await new Promise((r) => setTimeout(r, 6000));
  const alertKept = await browser.evaluate(`(() => { const a = document.activeElement; const f = window.__focused; return { kept: Boolean(a && a.matches('#alerts a.ctx') && a.dataset.alert === f.dataset.alert), same: a === f, active: a ? a.tagName + '.' + a.className + ' ' + (a.textContent || '').slice(0, 60) : null, was: f.textContent.slice(0, 60) }; })()`);
  ok(alertKept.kept, `a focused alert link keeps the focus across redraws (${JSON.stringify(alertKept)})`);
  // The same for a clock's name link in the Clocks tab.
  await browser.evaluate(`location.hash = '#clocks'`);
  const clockName = await until("a clock's name link, focused", () =>
    browser.evaluate(`(() => { const a = document.querySelector('#view-clocks a[data-clock]'); if (!a) return null; a.focus(); return document.activeElement === a ? a.dataset.clock : null; })()`),
  );
  await new Promise((r) => setTimeout(r, 6000));
  const clockKept = await browser.evaluate(`(() => { const a = document.activeElement; return Boolean(a && a.isConnected && a.dataset.clock === ${JSON.stringify(clockName)}); })()`);
  ok(clockKept, `a focused clock name link keeps the focus across redraws (${clockKept})`);
  await browser.evaluate(`location.hash = '#alerts'`);
  const alertText = await until(
    "TB's alert, its text a link",
    () =>
      browser.evaluate(`(() => {
        const li = [...document.querySelectorAll('#alerts li')].find((l) => (l.querySelector('.who')?.textContent ?? '').startsWith('Engine TB · '));
        const a = li && li.querySelector('a.ctx');
        if (!a) return null;
        a.click();
        return a.textContent;
      })()`),
    30000,
  );
  const fromAlert = await until("the trace the alert opens", async () => {
    const t = await traceText();
    const matrix = await browser.evaluate(`!document.getElementById('view-matrix').hidden && document.getElementById('view-alerts').hidden`);
    return matrix && t && t.what === "Tree desk 1 → Engine TB Out 1" ? t : null;
  });
  ok(fromAlert, `an alert about a receive opens its trace: the Matrix tab, the trace on Engine TB's receive ("${alertText}", ${JSON.stringify(fromAlert)})`);
  await closeTrace();
  // Locked, the same: a value opens what it comes from in either mode.
  await lockTo(browser, "locked");
  await browser.evaluate(`location.hash = '#alerts'`);
  await until(
    "TB's alert, Locked",
    () =>
      browser.evaluate(`(() => {
        if (!document.body.classList.contains('locked')) return null;
        const li = [...document.querySelectorAll('#alerts li')].find((l) => (l.querySelector('.who')?.textContent ?? '').startsWith('Engine TB · '));
        const a = li && li.querySelector('a.ctx');
        if (!a) return null;
        a.click();
        return true;
      })()`),
    30000,
  );
  const lockedAlert = await until("the trace the alert opens, Locked", async () => {
    const t = await traceText();
    const matrix = await browser.evaluate(`!document.getElementById('view-matrix').hidden`);
    return matrix && t && t.what === "Tree desk 1 → Engine TB Out 1" ? t : null;
  });
  ok(lockedAlert, `Locked, the alert's text opens its trace too (${JSON.stringify(lockedAlert)})`);
  await closeTrace();
  await lockTo(browser, "edit");
  await browser.evaluate(`location.hash = '#tree'`);
  // From here: Engine TB, what feeds it and what it feeds.
  await browser.evaluate(`(() => { const c = [...document.querySelectorAll('#view-tree input[type=checkbox]')][1]; c.click(); })()`);
  await browser.evaluate(`(() => { const s = document.querySelector('#view-tree select'); s.value = [...s.options].find((o) => o.textContent === 'Engine TB').value; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  const here = await until("from here", () =>
    tree(`(() => { const rows = [...t.querySelectorAll('tbody tr')]; const h = rows.find((r) => r.classList.contains('here')); if (!h || !h.textContent.includes('Engine TB')) return null; const at = rows.indexOf(h); const locs = rows.filter((r) => r.classList.contains('loc')).map((r) => [rows.indexOf(r), r.textContent.trim()]); return { here: h.textContent, head: t.querySelector('thead').textContent, locs, at }; })()`),
  );
  const feeds = here.locs.find(([, w]) => w === "Feeds it");
  const feeding = here.locs.find(([, w]) => w === "It feeds");
  ok(
    here.here.includes("Engine TB") && here.head.includes("From here · Engine TB") && feeds && feeds[0] < here.at && feeding && feeding[0] > here.at,
    `tree: from here roots the tree at Engine TB (${JSON.stringify(here)})`,
  );
  // The phone: the tools, the select of devices, and a list a finger can press.
  await viewport(browser, true);
  const small = await until("the phone's tree", () =>
    browser.evaluate(`(() => { const u = document.getElementById('ptree'); if (u.hidden || !u.querySelector('li.branch button')) return null; return { tools: [...document.querySelectorAll('#tree-tools button')].map((b) => b.textContent), pick: !document.getElementById('tree-pick').hidden, table: document.getElementById('tree').hidden, h: Math.round(u.querySelector('li.branch button').getBoundingClientRect().height), first: u.querySelector('li.branch').textContent }; })()`),
  );
  ok(same(small.tools, ["Problems only", "From here"]) && small.pick && small.table && small.h >= 44, `tree: the phone lists it with its tools and a select (${JSON.stringify(small)})`);
  await viewport(browser, false);
  await browser.evaluate(`location.hash = ''`);
  ok(browser.errors.length === 0, `no script errors in the tree${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  ca.close();
  cb.close();
}

// --- engines with no sound device

/**
 * Two engines with no sound device (no outputs, no inputs, no sends: a Pi with no sound card)
 * and one with a send: both layouts list every engine on both sides, the sender, and each
 * name opens its device view. The fixtures above always had outputs and streams; these have
 * none, which is what the owner's bench has.
 */
async function bareEngines(browser) {
  const dWeb = await freePort();
  const allow = ["--allow-page", `http://127.0.0.1:${dWeb}`];
  const D = await startEngine("D", ["--page", PAGE], dWeb, { sound: false });
  const E = await startEngine("E", allow, null, { sound: false });
  const F = await startEngine("F", allow);
  const cf = await checker(F);
  await firstSend(cf, "Garage feed");
  const keyD = normalUrl(`ws://127.0.0.1:${D.web}/`);
  const keyE = normalUrl(E.ws);
  const keyF = normalUrl(F.ws);
  const href = (k) => `#device=${encodeURIComponent(`engine:${k}`)}`;
  await viewport(browser, false);
  await browser.navigate(`http://127.0.0.1:${D.web}/?engine=${encodeURIComponent(E.ws)}&engine=${encodeURIComponent(F.ws)}`);

  // The desktop: a Receive column for each engine, a Send row for each, and the sender's stream.
  const desk = await until("the matrix with the bare engines", () =>
    browser.evaluate(`(() => {
      const cols = [...document.querySelectorAll('#matrix th.device a.dev')].map((a) => [a.textContent, a.getAttribute('href')]);
      const rows = [...document.querySelectorAll('#matrix tr.device th.rh')].map((th) => [th.querySelector('.fold-name').textContent, th.querySelector('a.dev')?.getAttribute('href') ?? '', th.querySelector(':scope > .detail')?.textContent ?? '']);
      const groups = [...document.querySelectorAll('#matrix tr.group .fold-name')].map((e) => e.textContent);
      // A bare engine's Send row says a dash until the page has read its ports: wait past it.
      const bareRead = ['Engine D', 'Engine E'].every((n) => rows.some(([name, , detail]) => name === n && detail !== '—'));
      // Until its outputs are read an engine has one column, whatever it has: its title says so.
      const allRead = [...document.querySelectorAll('#matrix th.device')].every((t) => t.title && !t.title.includes('being read'));
      return cols.length === 3 && rows.length >= 3 && groups.includes('Garage feed') && bareRead && allRead ? { cols, rows, groups } : null;
    })()`),
  );
  const colNames = desk.cols.map(([n]) => n).sort();
  ok(same(colNames, ["Engine D", "Engine E", "Engine F"]), `desktop: a Receive column for every engine, sound device or not (${colNames.join(", ")})`);
  ok(
    same(
      desk.cols.map(([n, h]) => [n, h]).sort(),
      [
        ["Engine D", href(keyD)],
        ["Engine E", href(keyE)],
        ["Engine F", href(keyF)],
      ],
    ),
    "desktop: each Receive name is a link to its device view",
  );
  const bareRows = desk.rows.filter(([n]) => n === "Engine D" || n === "Engine E");
  ok(
    bareRows.length === 2 && bareRows.every(([, h, d]) => h.startsWith("#device=engine") && d === "no sends"),
    `desktop: the engines with no sound device are Send devices, linked, saying "no sends" (${JSON.stringify(bareRows)})`,
  );
  ok(desk.rows.some(([n, h]) => n === "Engine F" && h === href(keyF)) && desk.groups.includes("Garage feed"), "desktop: the sender and its stream are listed");
  ok(
    await browser.evaluate(
      `[...document.querySelectorAll('#matrix th.device')].filter((th) => !th.querySelector('button.fold')).length === 2`,
    ),
    "desktop: an engine with nothing to route to has one column and no fold",
  );
  // Its column routes nothing: no crosspoint under it.
  ok(
    await browser.evaluate(`document.querySelectorAll('#matrix button.x[data-col^="e:"]').length === 0`),
    "desktop: no crosspoint under an engine with no outputs and no sends",
  );
  // Each Receive name stays inside its own header, short of the next device's rule.
  const heads = await browser.evaluate(`(() => {
    const ths = [...document.querySelectorAll('#matrix th.device')];
    return ths.map((th, i) => {
      const n = th.querySelector('.fold-name').getBoundingClientRect();
      const t = th.getBoundingClientRect();
      const next = ths[i + 1] ? ths[i + 1].querySelector('.fold-name').getBoundingClientRect().left : Infinity;
      return [th.querySelector('.fold-name').textContent, Math.round(t.right - n.right), n.right < next];
    });
  })()`);
  // Over one column, what shows of the name is still a link a pointer can hit.
  const oneCol = await browser.evaluate(`[...document.querySelectorAll('#matrix th.device a.dev')].filter((a) => a.closest('th').colSpan === 1).map((a) => {
    const r = a.getBoundingClientRect();
    const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return [a.textContent, Math.round(r.width), Math.round(r.height), a.contains(hit)];
  })`);
  ok(
    oneCol.length === 2 && oneCol.every(([, w, h, hit]) => w >= 12 && h >= 12 && hit),
    `desktop: a one-column header's name is a link with room to click (${JSON.stringify(oneCol)})`,
  );
  ok(
    heads.length === 3 && heads.every(([, room, apart]) => room >= 3 && apart),
    `desktop: every Receive name fits its column, with room before the next rule (${JSON.stringify(heads)})`,
  );
  await until("both bare clocks idle", () =>
    browser.evaluate(`(() => {
      const rows = [...document.querySelectorAll('#clocks tr.clock')].map((tr) => [tr.querySelector('th').textContent, tr.querySelector('td.state').textContent]);
      return ['Engine D', 'Engine E'].every((n) => rows.some(([m, s]) => m === n && s === 'Idle'));
    })()`),
  );
  ok(true, 'desktop: an engine running no PTP clock says "Idle", not a dash');
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-bare.png`));
  // A click on a name opens the device.
  const eName = await browser.evaluate(
    `(() => { ${HELPERS}; const a = [...document.querySelectorAll('#matrix th.device a.dev')].find((x) => x.textContent === 'Engine E'); return a ? __center(a) : null; })()`,
  );
  await click(browser, eName);
  ok(
    await until("E's device view", () =>
      browser.evaluate(`!document.getElementById('device').hidden && document.querySelector('#device .crumb').textContent.includes('Engine E')`),
    ),
    "desktop: a click on an engine's name with no sound device opens its device view",
  );
  await browser.evaluate(`location.hash = ''`);
  await until("the matrix again", () => browser.evaluate(`!document.getElementById('overview').hidden`));

  // The phone: the matrix draws every engine, its name a link a finger can hit, and the sender's stream.
  await viewport(browser, true);
  const phone = await until("the phone's matrix with the bare engines", () =>
    browser.evaluate(`(() => {
      const links = (q) => [...document.querySelectorAll(q)].map((a) => [a.textContent, a.getAttribute('href') ?? '', Math.round(a.getBoundingClientRect().height)]);
      const cols = links('.phone-grid #matrix th.device a.dev');
      const rows = [...document.querySelectorAll('.phone-grid #matrix tr.device th.rh')].map((th) => [th.querySelector('.fold-name')?.textContent ?? '', th.querySelector('a.dev')?.getAttribute('href') ?? '', th.querySelector(':scope > .detail')?.textContent ?? '']);
      const groups = [...document.querySelectorAll('.phone-grid #matrix tr.group .fold-name')].map((e) => e.textContent);
      const bareRead = ['Engine D', 'Engine E'].every((n) => rows.some(([name, , detail]) => name === n && detail !== '—'));
      return cols.length === 3 && groups.includes('Garage feed') && bareRead ? { cols, rows, groups } : null;
    })()`),
  );
  ok(same(phone.cols.map(([n]) => n).sort(), ["Engine D", "Engine E", "Engine F"]) && phone.cols.every(([, h]) => h.startsWith("#device=engine")), `phone: every engine's name in the matrix is a link to its device view (${JSON.stringify(phone.cols)})`);
  ok(phone.cols.every(([, , h]) => h >= 44), `phone: each engine's name link is at least 44 px tall (${phone.cols.map((r) => r[2]).join(", ")})`);
  const bare = phone.rows.filter(([n]) => n === "Engine D" || n === "Engine E");
  ok(bare.length === 2 && bare.every(([, h, d]) => h.startsWith("#device=engine") && d === "no sends"), `phone: the engines with no sound device are Send devices, linked, saying "no sends" (${JSON.stringify(bare)})`);
  ok(phone.rows.some(([n]) => n === "Engine F") && phone.groups.includes("Garage feed"), "phone: the sender's stream is listed under its engine");
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-bare-phone.png`));
  const dLink = await browser.evaluate(
    `(() => { ${HELPERS}; const a = [...document.querySelectorAll('.phone-grid #matrix th.device a.dev')].find((x) => x.textContent === 'Engine D'); return a ? __center(a) : null; })()`,
  );
  await tap(browser, dLink);
  ok(
    await until("D's device view on a phone", () =>
      browser.evaluate(`!document.getElementById('device').hidden && document.querySelector('#device .crumb').textContent.includes('Engine D')`),
    ),
    "phone: a tap on an engine's name opens its device view",
  );
  await browser.evaluate(`location.hash = ''`);
  await viewport(browser, false);
  ok(browser.errors.length === 0, `no script errors in the page${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  cf.close();
}

// --- an engine with a virtual sound card

/**
 * An engine with the null virtual card (`--card null`: what a Pi with no sound card runs) and
 * an engine with a sound device that sends, as an AVIO would: the card's counts are set in its
 * device view (4 in, 4 out), an output is named, the sender is routed to it, a send is made of
 * inputs 1 and 2, and the outputs are lowered past the route, which is kept, missing.
 */
async function virtualCard(browser) {
  const gWeb = await freePort();
  const allow = ["--allow-page", `http://127.0.0.1:${gWeb}`];
  const G = await startEngine("G", ["--page", PAGE, "--card", "null"], gWeb, { sound: false });
  const H = await startEngine("H", allow);
  const cg = await checker(G);
  const ch = await checker(H);
  await firstSend(ch, "AVIO test");
  const keyG = normalUrl(`ws://127.0.0.1:${G.web}/`);
  const keyH = normalUrl(H.ws);
  const outG = (i) => outputColKey(keyG, i);
  const href = (k) => `#device=${encodeURIComponent(`engine:${k}`)}`;
  const setField = (sel, value) =>
    browser.evaluate(`(() => { const i = document.querySelector(${JSON.stringify(sel)}); i.value = ${JSON.stringify(value)}; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
  const confirmYes = () =>
    until("the question", () => browser.evaluate(`document.getElementById('confirm').open ? (document.getElementById('confirm-yes').click(), true) : false`));
  const counts = (c) => {
    const p = portsOf(c.snapshot());
    return `${p.inputs.length} in, ${p.outputs.length} out`;
  };
  await viewport(browser, false);
  await browser.navigate(`http://127.0.0.1:${G.web}/?engine=${encodeURIComponent(H.ws)}${href(keyG)}`);
  // The card's counts are drawn before its ports are read, and an edit made in between refused.
  await pageRead(browser, 2);
  ok(await until("G starts 2 in, 2 out", () => counts(cg) === "2 in, 2 out"), `a virtual card starts with 2 inputs and 2 outputs (${counts(cg)})`);

  // The counts: a select each, in the device view; the hardware engine's are fixed.
  await until("G's count selects", () =>
    browser.evaluate(`Boolean(document.querySelector('#device select[data-edit="port-count"][data-dir="out"]')) && Boolean(document.querySelector('#device select[data-edit="port-count"][data-dir="in"]'))`),
  );
  await setField('#device select[data-edit="port-count"][data-dir="out"]', "4");
  ok(await until("G has 4 outputs", () => portsOf(cg.snapshot()).outputs.length === 4), "4 outputs set in the device view (AddPort)");
  await until("the outputs drawn", () => browser.evaluate(`document.querySelector('#device select[data-edit="port-count"][data-dir="out"]')?.value === '4'`));
  await setField('#device select[data-edit="port-count"][data-dir="in"]', "4");
  ok(await until("G has 4 in, 4 out", () => counts(cg) === "4 in, 4 out"), `4 inputs too (${counts(cg)})`);
  const patchG = () => readFileSync(join(temp, "G", "patch.toml"), "utf8");
  ok(/^version = 4$/m.test(patchG()) && /\[card\]\s*kind = "null"\s*outputs = 4\s*inputs = 4/.test(patchG()), "the counts are kept in the patch file ([card], version 4)");
  // A name.
  await until("output 3's name field", () => browser.evaluate(`Boolean(document.querySelector('#device input[data-edit="port-name"][data-dir="out"][data-id="3"]'))`));
  await setField('#device input[data-edit="port-name"][data-dir="out"][data-id="3"]', "Monitor 3");
  ok(await until("G's output 3 named", () => portsOf(cg.snapshot()).outputs.find((o) => o.index === 3)?.name === "Monitor 3"), "output 3 is named Monitor 3 (SetPortName)");

  // The sender to output 3, on the matrix.
  await browser.evaluate(`location.hash = ''`);
  await until("the matrix", () => browser.evaluate(`!document.getElementById('overview').hidden`));
  await until("the sender's row", () => browser.evaluate(`[...document.querySelectorAll('#matrix tr.group .fold-name')].some((e) => e.textContent === 'AVIO test')`), 20000);
  await click(browser, await cellAt(browser, "AVIO test 1", outG(3)));
  ok(await until("G plays AVIO test 1 on output 3", () => same(routesOf(cg), ["AVIO test: 1>3"])), "the AVIO-like sender is routed to Monitor 3 (AddEndpoint)");

  // A new send of inputs 1 and 2, in the device view.
  await browser.evaluate(`location.hash = ${JSON.stringify(href(keyG))}`);
  await until("the new send form", () => browser.evaluate(`Boolean(document.querySelector('#device button[data-edit="new-send"]'))`));
  await setField('#device input[data-edit="new-send-name"]', "Desk 1-2");
  await setField('#device select[data-edit="new-send-ch"]', "2");
  await setField('#device select[data-edit="new-send-from"]', "1");
  await browser.evaluate(`document.querySelector('#device button[data-edit="new-send"]').click()`);
  const made = await until("G sends Desk 1-2", () => sendsOf(cg.snapshot()).find((x) => x.name === "Desk 1-2"));
  ok(made && made.inputs.join(",") === "1,2", `a send is made of inputs 1 and 2 (AddEndpoint, direction Output): ${made && made.inputs.join(",")}`);
  ok(
    await until("the send listed once", () =>
      browser.evaluate(`[...document.querySelectorAll('#device table.grid input[data-edit="send-name"]')].filter((i) => i.value === 'Desk 1-2').length === 1`),
    ),
    "the new send is listed in the device view",
  );
  await sleep(1500);
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-virtual-device.png`));

  // Fewer outputs: the route on output 3 is kept, missing.
  await setField('#device select[data-edit="port-count"][data-dir="out"]', "2");
  await confirmYes();
  ok(await until("G has 2 outputs", () => portsOf(cg.snapshot()).outputs.length === 2), "2 outputs, once asked (DeletePort)");
  ok(same(routesOf(cg), ["AVIO test: 1>3"]), `the route on output 3 is kept (${routesOf(cg).join("; ")})`);
  ok(patchG().includes("Monitor 3"), "output 3's name is kept in the patch file");
  ok(
    await until("said missing", () => browser.evaluate(`document.getElementById('device').innerText.includes('1 → Out 3 (missing)')`)),
    "the device view says the route is missing",
  );
  ok(
    await until("said in the history", () => (cg.snapshot().history ?? []).some((h) => /kept in the patch, missing/.test(h.line))),
    "the engine's history says the route is kept, missing",
  );
  // Back to 3: the route is back, on Monitor 3.
  await until("the outputs drawn", () => browser.evaluate(`document.querySelector('#device select[data-edit="port-count"][data-dir="out"]')?.value === '2'`));
  await setField('#device select[data-edit="port-count"][data-dir="out"]', "3");
  ok(
    await until("output 3 back", () => portsOf(cg.snapshot()).outputs.find((o) => o.index === 3)?.name === "Monitor 3"),
    "output 3 comes back with its name (AddPort)",
  );
  ok(
    await until("the route is no longer missing", () => browser.evaluate(`document.getElementById('device').innerText.includes('1 → Monitor 3')`)),
    "and the route on it is back",
  );

  // The hardware engine: its counts are fixed, said so; no select.
  await browser.evaluate(`location.hash = ${JSON.stringify(href(keyH))}`);
  const hw = await until("H's device view", () =>
    browser.evaluate(`(() => { const d = document.getElementById('device'); if (d.hidden || !d.querySelector('.crumb')?.textContent.includes('Engine H')) return null; return { selects: d.querySelectorAll('select[data-edit="port-count"]').length, text: d.innerText }; })()`),
  );
  ok(hw.selects === 0 && /\(hardware\)/.test(hw.text), "a hardware engine's counts are fixed and said so (hardware)");
  ok(
    (await cg.call("AddPort", ["", 2]).then(() => "added", (e) => String(e && e.message))) === "added" &&
      (await ch.call("AddPort", ["", 2]).then(() => "added", (e) => String(e && e.message))) !== "added",
    "over AES70: the virtual card takes AddPort, the hardware engine refuses it",
  );
  await browser.evaluate(`location.hash = ''`);
  await until("the matrix again", () => browser.evaluate(`!document.getElementById('overview').hidden`));
  await sleep(1000);
  if (SHOTS) await screenshot(browser, join(SHOTS, `${SHOT_NAME}-virtual.png`));
  // The tabs and the lock, in the header.
  const tabs = () => browser.evaluate(`[...document.querySelectorAll('nav.tabs a')].map((a) => a.textContent.replace(/\\d+$/, '') + (a.hasAttribute('aria-current') ? '*' : ''))`);
  ok(same(await tabs(), ["Matrix*", "Tree", "Clocks", "Alerts"]), `the tabs are Matrix, Tree, Clocks, Alerts (${(await tabs()).join(", ")})`);
  await browser.evaluate(`location.hash = '#clocks'`);
  ok(
    await until("the Clocks tab", () => browser.evaluate(`!document.getElementById('view-clocks').hidden && document.getElementById('view-matrix').hidden && document.querySelector('nav.tabs a[aria-current]').textContent === 'Clocks'`)),
    "the Clocks tab shows the clocks and not the matrix",
  );
  await browser.evaluate(`location.hash = ''`);
  const lock = () => browser.evaluate(`(() => { const b = document.getElementById('lock'); return [b.hidden ? 'hidden' : b.textContent, b.title, document.body.classList.contains('locked')].join('|'); })()`);
  const reload = async () => {
    await browser.navigate(`http://127.0.0.1:${G.web}/?engine=${encodeURIComponent(H.ws)}`);
    await until("the lock drawn", () => browser.evaluate(`!document.getElementById('lock').hidden`));
  };
  // Every screen opens locked, whatever it was left in.
  await lockTo(browser, "direct");
  await reload();
  const opened = await lock();
  ok(opened === "Locked|Locked: a tap looks|true", `the page opens Locked at 1280 px, after Direct too (${opened})`);
  await lockTo(browser, "edit");
  const edit = await lock();
  ok(edit === "Edit|Edits wait for TAKE|false", `a press goes on to Edit (${edit})`);
  await viewport(browser, false, 760);
  await viewport(browser, false, 1280);
  ok((await lockMode(browser)) === "edit", "Edit stays through a resize to 760 px and back");
  await viewport(browser, true);
  await reload();
  ok((await lock()) === opened, `the phone opens Locked (${await lock()})`);
  await viewport(browser, false);
  ok(browser.errors.length === 0, `no script errors in the page${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  cg.close();
  ch.close();
}

// --- the mockup scene

/** The approved mockups (docs/design/mockups/png), by name: the shots of the scene are named so. */
const MOCKUPS = resolve(dirname(fileURLToPath(import.meta.url)), "../../docs/design/mockups/png");
const UX_SHOTS = [
  ["desktop-matrix.png", 1280],
  ["desktop-matrix-locked.png", 1280],
  ["desktop-matrix-dark.png", 1280],
  ["desktop-tree.png", 1280],
  ["desktop-tree-problems.png", 1280],
  ["desktop-tree-fromhere.png", 1280],
  ["phone-matrix.png", 390],
  ["phone-matrix-dark.png", 390],
  ["phone-trace.png", 390],
  ["phone-tree.png", 390],
  ["phone-device.png", 390],
  ["phone-device-duplicate.png", 390],
];

/**
 * A static page that shows each mockup beside the shot of the same name, at the same CSS width
 * (desktop 1280, phone 390), with a checkbox per pair that lays the shot over the mockup at 50 %.
 */
function compareHtml(dir) {
  const rel = relative(dir, MOCKUPS).split("\\").join("/");
  const pairs = UX_SHOTS.map(
    ([name, w]) => `<section>
<h2>${name}</h2>
<label><input type="checkbox"> the shot over the mockup at 50 %</label>
<div class="pair${w < 1280 ? " phone" : ""}" style="--w:${w}px">
<figure><figcaption>Mockup</figcaption><img src="${rel}/${name}" alt="mockup ${name}"></figure>
<figure class="shot"><figcaption>Shot</figcaption><img src="${name}" alt="shot ${name}"></figure>
</div>
</section>`,
  ).join("\n");
  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>The screens against the approved mockups</title>
<style>
body { font: 14px/1.4 system-ui, sans-serif; margin: 24px; }
section { margin: 0 0 48px; border-top: 2px solid #000; }
.pair { display: flex; gap: 24px; align-items: flex-start; position: relative; }
figure { margin: 0; width: var(--w); flex: none; }
figure img { display: block; outline: 1px solid #ccc; }
.pair.phone figure img { width: var(--w); }
section:has(input:checked) .shot { position: absolute; left: 0; top: 0; opacity: 0.5; }
section:has(input:checked) .shot figcaption { visibility: hidden; }
</style>
</head>
<body>
<h1>The screens against the approved mockups</h1>
<p>Each mockup (docs/design/mockups/png) beside the shot of the same name. Allowed differences: three engines in place of six (no Dante unit, Amp rack or Lobby speaker, so no House); no device of two kinds; locations in name order; clock words "Idle" or "—" on loopback, where the mockups have "locked"; "also played to the speakers" not drawn.</p>
${pairs}
</body>
</html>
`;
}

/**
 * The mockups' scene on three engines of the test's own (virtual cards: their outputs and inputs
 * are set over AES70): Stagebox A at Stage sending Stage 1-8, Console at FOH Booth / Rack B
 * sending Console mix, Laptop at FOH Booth sending Laptop play, routed as the mockups draw them
 * where three engines allow. Laptop play is routed to Console In 7 and 8 and then turned off: the
 * one receive with no sound. With SCREENSHOTS, the twelve shots in `<dir>/ux/`, each named as
 * its mockup, and compare.html.
 */
async function mockupScene(browser) {
  // The steps before stop their engines: the scene's are the only ones on loopback, and their
  // streams' SAP goes with them.
  const before = started.filter((c) => c !== browser.child && c.exitCode === null);
  for (const c of before) {
    c.stoppedByTest = true;
    c.kill("SIGINT");
  }
  await until("the earlier engines stopped", () => before.every((c) => c.exitCode !== null || c.signalCode !== null), 20000);
  const web = await freePort();
  const allow = ["--allow-page", `http://127.0.0.1:${web}`];
  const CON = await startEngine("console", ["--page", PAGE, "--card", "null"], web, { sound: false });
  const STB = await startEngine("stagebox", [...allow, "--card", "null"], null, { sound: false });
  const LAP = await startEngine("laptop", [...allow, "--card", "null"], null, { sound: false });
  const [cc, cs, cl] = [await checker(CON), await checker(STB), await checker(LAP)];
  const keyCon = normalUrl(`ws://127.0.0.1:${CON.web}/`);
  const keyStb = normalUrl(STB.ws);
  const keyLap = normalUrl(LAP.ws);

  /** Engine `peer` given these outputs and inputs, by name, its device name and its location. */
  const setUp = async (peer, name, place, outputs, inputs) => {
    for (const [output, names] of [[true, outputs], [false, inputs]]) {
      const plan = portCountPlan(peer, output, names.length);
      if (plan.error) throw new Error(`${name}: ${plan.error}`);
      for (const op of plan.ops) await peer.call(op.method, op.args);
      const of = () => (output ? portsOf(peer.snapshot()).outputs : portsOf(peer.snapshot()).inputs);
      await until(`${name}: ${names.length} ${output ? "outputs" : "inputs"}`, () => of().length === names.length);
      for (const [k, n] of names.entries()) await peer.setPortName(output, k + 1, n);
      await until(`${name}: its channels named`, () => names.every((n, k) => of().find((p) => p.index === k + 1)?.name === n));
    }
    await peer.rename(name);
    await peer.setRole(place);
    await until(`${name} named and placed`, () => peer.snapshot().identity?.name === name && peer.role === place);
  };
  await setUp(cs, "Stagebox A", "Stage", ["Wedge 1", "Wedge 2"], ["Kick", "Snare", "Hat", "Bass DI", "Guitar", "Keys L", "Keys R", "Vox"]);
  await setUp(cc, "Console", "FOH Booth / Rack B", ["In 1", "In 2", "In 3", "In 4", "In 5", "In 6", "In 7", "In 8"], ["Main L", "Main R", "Wedge 1", "Wedge 2"]);
  await setUp(cl, "Laptop", "FOH Booth", ["Rec 1", "Rec 2", "Rec 3", "Rec 4"], ["Play L", "Play R"]);
  const send = async (peer, name, n) => {
    const plan = newSendPlan(peer, name, Array.from({ length: n }, (_, k) => k + 1));
    if (plan.error) throw new Error(`${name}: ${plan.error}`);
    for (const op of plan.ops) await peer.call(op.method, op.args);
    return until(`the send ${name}`, () => sendsOf(peer.snapshot()).find((x) => x.name === name));
  };
  await send(cs, "Stage 1-8", 8);
  await send(cc, "Console mix", 4);
  const play = await send(cl, "Laptop play", 2);

  await viewport(browser, false);
  // Full-page shots as wide as the mockups: no scrollbar taking 15 px of the width (Chrome).
  if (browser.page) await browser.page("Emulation.setScrollbarsHidden", { hidden: true });
  const url = `http://127.0.0.1:${CON.web}/?engine=${encodeURIComponent(STB.ws)}&engine=${encodeURIComponent(LAP.ws)}`;
  await browser.navigate(url);
  await until("the scene's matrix", () =>
    browser.evaluate(`(() => {
      const devices = [...document.querySelectorAll('#matrix th.device .fold-name')].map((e) => e.textContent.trim());
      const rows = [...document.querySelectorAll('#matrix tr.group .fold-name')].map((e) => e.textContent);
      return ['Stagebox A', 'Console', 'Laptop'].every((n) => devices.some((d) => d.endsWith(n))) && rows.length === 3 && ['Stage 1-8', 'Console mix', 'Laptop play'].every((n) => rows.includes(n));
    })()`),
  60000);
  await lockTo(browser, "direct");
  await pageRead(browser, 3);

  // The routes, made on the page as the mockups draw them.
  const routes = [
    ...[1, 2, 3, 4, 5, 6].map((k) => ["Stage 1-8", k, cc, keyCon, k]),
    ["Stage 1-8", 7, cl, keyLap, 3],
    ["Stage 1-8", 8, cl, keyLap, 4],
    ["Console mix", 1, cl, keyLap, 1],
    ["Console mix", 2, cl, keyLap, 2],
    ["Console mix", 3, cs, keyStb, 1],
    ["Console mix", 4, cs, keyStb, 2],
    ["Laptop play", 1, cc, keyCon, 7],
    ["Laptop play", 2, cc, keyCon, 8],
  ];
  const routed = (peer, name, ch, out) => routesOf(peer).some((r) => r.startsWith(`${name}: `) && r.slice(name.length + 2).split(" ").includes(`${ch}>${out}`));
  for (const [name, ch, peer, key, out] of routes) {
    await click(browser, await cellAt(browser, `${name} ${ch}`, outputColKey(key, out)));
    await until(`${name} ${ch} on output ${out}`, () => routed(peer, name, ch, out));
  }
  ok(routes.every(([name, ch, peer, , out]) => routed(peer, name, ch, out)), `the scene: ${routes.length} routes made as the mockups draw them (AES70)`);
  // Laptop play turned off: Console's receive of it has no sound, the one red.
  for (const op of enablePlan(cl, play.id, false).ops) await cl.call(op.method, op.args);
  await until("Laptop play off", () => sendsOf(cl.snapshot()).find((x) => x.id === play.id)?.fine === 0);
  const red = await until(
    "Console's receive of Laptop play without sound",
    async () => {
      const s = await cellState(browser, "Laptop play 1", outputColKey(keyCon, 7));
      return s && s.kind === "nosound" ? s : null;
    },
    30000,
  );
  ok(red, `the scene: Laptop play turned off, Console's receive of it has no sound (${red.label})`);
  // The other receives may still be starting (a slow browser reads them before they play): wait
  // for them, then say what is red.
  const redsNow = () => browser.evaluate(`[...document.querySelectorAll('#matrix button.x')].filter((b) => b.dataset.kind === 'nosound').map((b) => b.getAttribute('aria-label'))`);
  const reds = await until("only Laptop play red", async () => {
    const r = await redsNow();
    return r.length === 2 ? r : null;
  }, 30000).catch(() => redsNow());
  ok(reds.length === 2 && reds.every((l) => l.startsWith("Laptop play ")), `the scene: red only on the receive with no sound (${JSON.stringify(reds)})`);
  const places = await browser.evaluate(`[...document.querySelectorAll('#matrix tr.h-loc th:not(.corner)')].map((t) => t.title)`);
  ok(same(places, ["This device", "FOH Booth", "Stage"]), `the scene: the columns grouped by location, the page's own device first (${JSON.stringify(places)})`);
  await until("the alert counted in its tab", () => browser.evaluate(`Boolean(document.querySelector('nav.tabs .count'))`), 30000);
  // Stage folded in the columns, as the mockups have it.
  await browser.evaluate(`[...document.querySelectorAll('#matrix tr.h-loc th')].find((t) => t.title === 'Stage').querySelector('button.fold').click()`);
  await until("Stage folded", () => browser.evaluate(`Boolean(document.querySelector('#matrix th.locname'))`));

  // The grid's lines stand over every fill: a grey cell's are those of the white one.
  const lines = await browser.evaluate(`JSON.stringify((() => {
    const of = (q) => [...new Set([...document.querySelectorAll('#matrix tbody ' + q)].map((td) => { const s = getComputedStyle(td); return [s.borderRightWidth, s.borderRightColor, s.borderBottomWidth, s.borderBottomColor].join(' '); }))];
    return { white: of('tr.channel td:not(.own):not(.na)'), own: of('tr.channel td.own'), na: of('tr.channel td.na') };
  })())`).then(JSON.parse);
  ok(lines.white.length === 1 && same(lines.own, lines.white) && (lines.na.length === 0 || same(lines.na, lines.white)), `the grid's lines are the same over grey cells as over white ones (${JSON.stringify(lines)})`);

  const dir = SHOTS ? join(SHOTS, "ux") : "";
  if (dir) mkdirSync(dir, { recursive: true });
  // A shot of the page from its top, its matrix scrolled to its start and no pointer over it
  // (`held`: as it is, a finger down on the phone).
  const shot = async (name, held = false) => {
    if (!dir) return;
    if (!held) {
      await browser.move({ x: 1, y: 1 });
      await browser.evaluate(`(() => { document.dispatchEvent(new WheelEvent('wheel')); for (const w of document.querySelectorAll('.matrix-wrap, .phone-grid')) { w.scrollTop = 0; w.scrollLeft = 0; } window.scrollTo(0, 0); })()`);
    }
    await sleep(600);
    await screenshot(browser, join(dir, name));
  };
  const dark = async (name, held = false) => {
    if (!browser.dark) {
      console.log(`skip: ${name} needs Chrome's Emulation.setEmulatedMedia (prefers-color-scheme: dark)`);
      return;
    }
    if (!dir) return;
    await browser.dark(true);
    await shot(name, held);
    await browser.dark(false);
  };
  await browser.evaluate(HELPERS);
  const rowOf = (name, ch, key, out) => browser.evaluate(`__cell(${JSON.stringify(`${name} ${ch}`)}, ${JSON.stringify(outputColKey(key, out))}).dataset.row`);
  const nameOfRow = (r) => `[...document.querySelectorAll('#matrix th.rh[data-row]')].find((t) => t.dataset.row === ${JSON.stringify(r)}).querySelector('button.name')`;
  const mixRow = await rowOf("Console mix", 1, keyLap, 1);

  // desktop-matrix: in Direct, the trace from Console mix 1's name.
  await browser.evaluate(`${nameOfRow(mixRow)}.click()`);
  await until("Console mix 1's trace", () => browser.evaluate(`!document.getElementById('trace').hidden && (document.querySelector('#trace p.what')?.textContent ?? '').startsWith('Console mix')`));
  await shot("desktop-matrix.png");
  await dark("desktop-matrix-dark.png");
  await browser.evaluate(`document.getElementById('trace-close').click()`);

  // desktop-matrix-locked: Locked, the red crosspoint tapped.
  await lockTo(browser, "locked");
  await click(browser, await cellAt(browser, "Laptop play 1", outputColKey(keyCon, 7)));
  await until("the red crosspoint's trace", () => browser.evaluate(`!document.getElementById('trace').hidden && (document.querySelector('#trace p.what')?.textContent ?? '').startsWith('Laptop play 1')`));
  const tapped = await browser.evaluate(`[...document.querySelectorAll('#matrix td.tapped')].map((td) => td.querySelector('button.x')?.getAttribute('aria-label') ?? '')`);
  ok(
    routed(cc, "Laptop play", 1, 7) && tapped.length === 1 && tapped[0].startsWith("Laptop play 1 → Console In 7"),
    `the scene: Locked, the red crosspoint opens its trace, is outlined, and changes nothing (${JSON.stringify(tapped)})`,
  );
  await shot("desktop-matrix-locked.png");
  await browser.evaluate(`document.getElementById('trace-close').click()`);
  await lockTo(browser, "direct");

  // The tree, whole; problems only; from here, Console.
  await browser.evaluate(`location.hash = '#tree'`);
  const treeRows = () => browser.evaluate(`document.getElementById('view-tree').hidden ? null : [...document.querySelectorAll('#tree tbody tr')].map((r) => r.className)`);
  await until("the tree", async () => (await treeRows())?.filter((c) => c.includes("root")).length === 3);
  await shot("desktop-tree.png");
  await browser.evaluate(`document.getElementById('tree-problems').click()`);
  const problems = await until("problems only", async () => {
    const r = await treeRows();
    return r && r.filter((c) => c.includes("root")).length === 1 ? r : null;
  });
  ok(problems, `the scene: problems only keeps Laptop play's path (${JSON.stringify(problems)})`);
  await shot("desktop-tree-problems.png");
  await browser.evaluate(`document.getElementById('tree-problems').click()`);
  await browser.evaluate(`document.getElementById('tree-here').click()`);
  await browser.evaluate(`(() => { const s = document.getElementById('tree-device'); s.value = [...s.options].find((o) => o.textContent.endsWith('Console')).value; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await until("from here, Console", () => browser.evaluate(`Boolean(document.querySelector('#tree tr.here')) && document.querySelector('#tree thead').textContent.includes('Console')`));
  await shot("desktop-tree-fromhere.png");
  await browser.evaluate(`document.getElementById('tree-here').click()`);
  await browser.evaluate(`location.hash = ''`);
  await until("the matrix again", () => browser.evaluate(`!document.getElementById('view-matrix').hidden`));

  // The phone: Locked (its default), the long press on Stage 1-8 8 × Laptop Rec 4.
  await viewport(browser, true);
  // As a phone opens the page: Locked (a resize keeps the mode the page had, and stores it).
  await browser.evaluate(`localStorage.removeItem('anyway-route-lock-phone')`);
  await browser.navigate(url);
  await until("the phone grid, Locked", () => browser.evaluate(`Boolean(document.querySelector('.phone-grid table.matrix')) && document.body.classList.contains('locked')`));
  // Stage is folded in the columns still: Stagebox A is read once its send's rows are drawn.
  await pageRead(browser, 2);
  await until("Stage 1-8's rows", async () => Boolean(await cellState(browser, "Stage 1-8 8", outputColKey(keyLap, 4))));
  // Stage 1-8 8 (Vox) to Laptop Rec 4, as the mockup's long press is on Vox.
  const vox = () => cellAt(browser, "Stage 1-8 8", outputColKey(keyLap, 4));
  await browser.evaluate(`(() => { document.dispatchEvent(new WheelEvent('wheel')); const w = document.querySelector('.phone-grid'); w.scrollLeft = 0; w.scrollTop = 0; window.scrollTo(0, 0); })()`);
  {
    // The long press on a playing crosspoint that stands in the grid as it opens (Stage's rows,
    // in name order, are below the fold): Console mix 1 to Laptop Rec 1, at the grid's right edge.
    const at = await browser.evaluate(`(() => { ${HELPERS}; const r = __cell("Console mix 1", ${JSON.stringify(outputColKey(keyLap, 1))}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    ok(at.x > 0 && at.x < 390, `the pressed crosspoint is in the phone's width (x ${at.x})`);
    await settled(browser);
  await browser.touchDown(at);
    const then = await until("the callout", () => browser.evaluate(`document.querySelector('.callout[role=tooltip] .then')?.textContent ?? null`));
    ok(then === "playing · let go to trace", `a locked long press on a route says its state and what letting go does (${JSON.stringify(then)})`);
    const lit = await browser.evaluate(`(() => { ${HELPERS}; const c = __cell("Console mix 1", ${JSON.stringify(outputColKey(keyLap, 1))}).parentElement; const tr = c.parentElement; const col = c.dataset.col ?? c.querySelector('button.x').dataset.col; const tds = [...document.querySelectorAll('#matrix tbody td')]; return { row: [...tr.querySelectorAll('td')].every((t) => t.classList.contains('lit')), col: tds.filter((t) => t.dataset.col === col).every((t) => t.classList.contains('lit')), n: tds.filter((t) => t.classList.contains('lit')).length }; })()`);
    ok(lit.row && lit.col && lit.n > 1, `a long press lights its row and column in the grid (${JSON.stringify(lit)})`);
    await shot("phone-matrix.png", true);
    await dark("phone-matrix-dark.png", true);
    await browser.touchMove({ x: at.x, y: at.y + 160 });
    await browser.touchUp();
    await until("the callout gone", () => browser.evaluate(`!document.querySelector('.callout')`));
    ok(await browser.evaluate(`!document.querySelector('#matrix [data-press]')`), "the press's lights go with the finger");
  }
  // phone-trace: a tap on the same crosspoint, Locked: the sheet.
  await tap(browser, await vox());
  await until("the sheet", () => browser.evaluate(`!document.getElementById('sheet').hidden`));
  await browser.evaluate(`document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 0)`);
  await shot("phone-trace.png");
  await browser.evaluate(`document.getElementById('sheet-close').click()`);
  await until("the sheet closed", () => browser.evaluate(`document.getElementById('sheet').hidden`));
  // phone-tree.
  await browser.evaluate(`location.hash = '#tree'`);
  await until("the phone's tree, its counts read", () => browser.evaluate(`!document.getElementById('ptree').hidden && document.querySelectorAll('#ptree li.branch').length > 0 && document.getElementById('ptree').textContent.includes('0 lost')`), 20000);
  await shot("phone-tree.png");
  // An open root has no chevron, and still folds: its line is the fold button, tapped.
  const rootLine = () => browser.evaluate(`(() => { const b = document.querySelector('#ptree li.root button.fold'); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, expanded: b.getAttribute('aria-expanded'), label: b.getAttribute('aria-label'), text: b.textContent, branches: document.querySelectorAll('#ptree li.branch').length }; })()`);
  const open0 = await rootLine();
  ok(open0 && open0.expanded === "true" && open0.label === "Fold Console · Console mix" && !open0.text.includes("▸"), `phone tree: an open root's line is its fold button, with no chevron (${JSON.stringify(open0)})`);
  await tap(browser, open0);
  const shut = await until("the root folded", async () => {
    const r = await rootLine();
    return r && r.expanded === "false" ? r : null;
  });
  ok(shut.label === "Unfold Console · Console mix" && shut.text.startsWith("▸") && shut.branches < open0.branches, `phone tree: a tap folds the root, "▸" before it (${JSON.stringify(shut)})`);
  await tap(browser, shut);
  const again = await until("the root open again", async () => {
    const r = await rootLine();
    return r && r.expanded === "true" ? r : null;
  });
  ok(again.label === open0.label && again.branches === open0.branches && !again.text.includes("▸"), `phone tree: a tap on the folded root opens it again (${JSON.stringify(again)})`);
  // phone-device: Laptop's page, in Direct, "Fo" typed in its Location; then a near duplicate.
  await lockTo(browser, "direct");
  await browser.evaluate(`location.hash = ${JSON.stringify(`#device=${encodeURIComponent(`engine:${keyLap}`)}`)}`);
  const LOC = '#device input[data-edit="location"]';
  await until("Laptop's Location field", () => browser.evaluate(`document.querySelector(${JSON.stringify(LOC)})?.disabled === false`));
  const typeLoc = (value) =>
    browser.evaluate(`(() => { const i = document.querySelector(${JSON.stringify(LOC)}); i.focus(); i.value = ${JSON.stringify(value)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  await typeLoc("Fo");
  const offered = await until("the suggestions", () => browser.evaluate(`(() => { const li = [...document.querySelectorAll('#device ul.suggest li')]; return li.length ? li.map((x) => x.textContent) : null; })()`));
  ok(offered.length >= 1 && offered.every((t) => t.startsWith("FOH Booth")), `the scene: "Fo" suggests the locations in use (${JSON.stringify(offered)})`);
  await browser.evaluate(`document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 0)`);
  await shot("phone-device.png");
  await typeLoc("FohBooth");
  await browser.evaluate(`document.querySelector(${JSON.stringify(LOC)}).dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`);
  const asked = await until("the near-duplicate question", () => browser.evaluate(`document.querySelector('#device .dup p')?.textContent ?? null`));
  ok(asked === "Use FOH Booth?" && cl.role === "FOH Booth", `the scene: "FohBooth" asks first (${asked}; Laptop's DeviceRole ${JSON.stringify(cl.role)})`);
  await browser.evaluate(`document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 0)`);
  await shot("phone-device-duplicate.png");
  // Escape: the question closes, nothing written.
  await browser.evaluate(`(document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
  await sleep(300);
  ok(cl.role === "FOH Booth", `the scene: Escape on the question writes nothing (${JSON.stringify(cl.role)})`);
  await browser.evaluate(`location.hash = ''`);
  await viewport(browser, false);

  if (dir) {
    writeFileSync(join(dir, "compare.html"), compareHtml(dir));
    console.log(`     compare: ${join(dir, "compare.html")}`);
  }
  ok(browser.errors.length === 0, `no script errors in the scene${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  if (browser.page) await browser.page("Emulation.setScrollbarsHidden", { hidden: false });
  for (const p of [cc, cs, cl]) p.close();
}

// A sender is replaced by another unit that sends a stream of the same name: the receiver plays
// it and asks. The page says so in Alerts, on the engine's page and in the trace; the button
// makes the new unit the known one, and no route changes.
async function replacedUnit(browser) {
  const aWeb = await freePort();
  const A = await startEngine("UA", ["--page", PAGE], aWeb);
  const ca = await checker(A);
  const sender = async (label) => {
    const e = await startEngine(label);
    const p = await checker(e);
    for (const op of newSendPlan(p, "Pulpit", [1, 2]).ops) await p.call(op.method, op.args);
    await until(`${label} sends`, () => sendsOf(p.snapshot()).some((x) => x.name === "Pulpit" && x.fine === 1));
    return { e, p };
  };
  const stop = async ({ e, p }) => {
    p.close();
    e.child.stoppedByTest = true;
    e.child.kill("SIGINT");
    await until("it stopped", () => e.child.exitCode !== null, 20000);
  };
  const one = await sender("UB");
  await ca.call("AddEndpoint", [newSubscription("Pulpit", [[1, { Direction: 2, Index: 1 }]]), "Running"]);
  const state = () => (ca.states ?? []).find((x) => x.name === "Pulpit") ?? { fine: -1, flags: 0 };
  await until("Pulpit plays", () => state().fine === 3, 30000);
  ok((state().flags & 1) === 0, "unit: the first unit is the known one");
  await stop(one);
  const two = await sender("UC");
  await until("the new unit plays and the engine asks", () => state().fine === 3 && (state().flags & 1) === 1, 90000);
  await viewport(browser, false);
  await browser.navigate(`http://127.0.0.1:${A.web}/#alerts`);
  // Locked, as the page opens: said, not changed.
  await until("the sentence, and no button while Locked", () => browser.evaluate(`!document.querySelector('#view-alerts button[data-accept]') && document.querySelector('#view-alerts').textContent.includes('unit replaced')`), 30000);
  ok(true, "unit: Locked, the sentence is there without its button");
  await lockTo(browser, "edit");
  const seen = await until("the button in Alerts", () => browser.evaluate(`(() => { const b = document.querySelector('#view-alerts button[data-accept]'); return b ? { words: b.textContent, line: b.parentElement.textContent } : null; })()`), 30000);
  ok(seen.words === "Accept this unit" && seen.line.includes("unit replaced"), `unit: Alerts gives the engine's sentence and the button (${JSON.stringify(seen)})`);
  const before = routesOf(ca);
  await until("the button again", () => browser.evaluate(`Boolean(document.querySelector('#view-alerts button[data-accept]'))`));
  await pressOn(browser, "#view-alerts button[data-accept]");
  await until("accepted", () => (state().flags & 1) === 0, 20000);
  await until("the button gone", () => browser.evaluate(`!document.querySelector('#view-alerts button[data-accept]')`), 20000);
  await sleep(1500);
  ok(same(routesOf(ca), before) && state().fine === 3, `unit: accepted by one press; it plays on and no route changed (${JSON.stringify([before, routesOf(ca)])})`);
  // The device's stream gets another name, at the same address: silent, and one press takes the
  // new name. The subscription stays, with its outputs.
  const subs = () => subscriptionsOf(ca.snapshot()).map((x) => [x.id, x.name, JSON.stringify(x.map)]);
  const [[id, , map]] = subs();
  const at = sendsOf(two.p.snapshot()).find((x) => x.name === "Pulpit");
  for (const op of sendNamePlan(two.p, at.id, "Vox 3").ops) await two.p.call(op.method, op.args);
  const press = await until("the offer", () => browser.evaluate(`(() => { const b = document.querySelector('#view-alerts button[data-accept]'); return b ? { words: b.textContent, says: b.nextElementSibling?.textContent ?? '', line: b.parentElement.textContent } : null; })()`), 90000);
  ok(press.words === "It's the same device: play it" && press.says === "Vox 3 now uses this address." && state().fine !== 3, `unit: a stream renamed at its address is silent, with the button and the new name beside it (${JSON.stringify(press)})`);
  await pressOn(browser, "#view-alerts button[data-accept]");
  // An alert that came in above the button as it was pressed: the page says so, and a person presses again.
  let again = 0;
  await until("Vox 3 plays", async () => {
    const moved = await browser.evaluate(`document.body.innerText.includes('The page moved as you pressed') && Boolean(document.querySelector('#view-alerts button[data-accept]'))`);
    if (moved && again++ < 3) await sleep(1500).then(() => pressOn(browser, "#view-alerts button[data-accept]"));
    return (ca.states ?? []).some((x) => x.name === "Vox 3" && x.fine === 3);
  }, 30000);
  ok(same(subs(), [[id, "Vox 3", map]]), `unit: one press takes the new name: the same subscription on the same outputs plays (${JSON.stringify(subs())})`);
  await stop(two);
  ca.close();
  A.child.stoppedByTest = true;
  A.child.kill("SIGINT");
}

/** A tool of PipeWire, on the private one (scripts/test-pipewire-card.sh --run). */
const pipewire = (tool, ...args) => execFileSync(tool, args, { encoding: "utf8" });

/**
 * The computer's own sound outputs in the matrix, with a real engine on a PipeWire of its own that
 * has made-up sound devices: the Speakers and the card (App) stand, the others are behind a fold;
 * one pulled out is red and silent, folded and open, and plays again when it is back; and the
 * Speakers, their device gone, go where a person sends them and nowhere by themselves. Only by
 * name (E2E_SCENE=outputs), inside `scripts/test-pipewire-card.sh --run`.
 */
async function soundOutputs(browser) {
  if (!process.env.ANYWAY_ROUTE_PRIVATE_PIPEWIRE) throw new Error("run by scripts/test-pipewire-card.sh --run, on a private PipeWire");
  const device = (name, words, position) =>
    pipewire("pw-cli", "create-node", "adapter", `{ factory.name = support.null-audio-sink node.name = ${name} node.description = "${words}" media.class = Audio/Sink object.linger = true audio.position = [ ${position} ] session.suspend-timeout-seconds = 0 }`);
  const usb = () => device("test.usb", "Example USB", "AUX0 AUX1 AUX2 AUX3");
  const gone = (name) => pipewire("pw-cli", "destroy", name);
  const uses = (name) => pipewire("pw-metadata", "-n", "default", "0", "default.configured.audio.sink", JSON.stringify({ name }), "Spa:String:JSON");
  const playsTo = (node) => {
    const out = pipewire("pw-link", "-l").split("\n");
    const at = out.findIndex((l) => l.startsWith(`${node}:`));
    return at < 0 ? "" : (out[at + 1] ?? "").replace(/^ *\|-> /, "").replace(/:.*/, "");
  };
  device("test.laptop", "Laptop", "FL FR");
  device("test.tv", "Television", "FL FR");
  usb();
  uses("test.laptop");
  const web = await freePort();
  const booth = await startEngine("booth", ["--page", PAGE, "--card", "virtual"], web, { sound: false });
  const stage = await startEngine("stage", ["--allow-page", `http://127.0.0.1:${web}`, "--card", "null"], null, { sound: false });
  const [cb, cs] = [await checker(booth), await checker(stage)];
  const key = normalUrl(`ws://127.0.0.1:${web}/`);
  for (const op of newSendPlan(cs, "Band", [1, 2]).ops) await cs.call(op.method, op.args);
  for (const [peer, name, place] of [[cb, "Booth", "FOH"], [cs, "Stagebox", "Stage"]]) {
    await peer.rename(name);
    await peer.setRole(place);
  }
  await viewport(browser, false);
  await browser.navigate(`http://127.0.0.1:${web}/?engine=${encodeURIComponent(stage.ws)}`);
  const heads = () =>
    browser.evaluate(`(() => {
      const t = document.querySelector('#matrix'); const own = [...t.querySelectorAll('.h-block th')];
      const more = t.querySelector('button.fold.more');
      return { blocks: own.map((x) => x.textContent), gone: own.filter((x) => x.classList.contains('gone')).map((x) => x.textContent), more: more && more.textContent, open: more && more.getAttribute('aria-expanded') };
    })()`);
  const stands = await until("the speakers in the matrix", async () => {
    const h = await heads();
    return h.more && h.blocks.includes("Speakers") && h.blocks.includes("Apps") ? h : null;
  }, 60000);
  const blocks = stands.blocks.filter(Boolean);
  ok(blocks[0] === "Speakers" && blocks[1] === "Apps" && stands.more === "▸3" && stands.open === "false" && !blocks.includes("Example USB"), `outputs: the Speakers and Apps stand, three others behind the fold (${JSON.stringify(stands)})`);
  await pageRead(browser, 2);

  const left = `[...document.querySelectorAll('#matrix .h-channel th')].slice(0, 5).map((t) => Math.round(t.getBoundingClientRect().left))`;
  const before = await browser.evaluate(left);
  await pressOn(browser, "#matrix button.fold.more");
  const open = await until("the fold open", async () => {
    const h = await heads();
    return h.open === "true" ? h : null;
  });
  ok(["Example USB", "Television", "Laptop"].every((n) => open.blocks.includes(n)) && open.more === "▾3", `outputs: opened, each other device has its columns (${JSON.stringify(open.blocks)})`);
  ok(same(before, await browser.evaluate(left)), "outputs: nothing left of the fold moved");
  const squares = await browser.evaluate(SQUARES);
  ok(squares.ok, `outputs: every cell is the same square (${JSON.stringify(squares)})`);

  // Routed on the page: the first channel to the Speakers' second, the second to the USB device.
  const at = (output) => outputColKey(key, output);
  const first = portsOf(cb.snapshot()).outputs.find((o) => o.name === "Example USB 1").index;
  // It plays with dropouts too: a busy computer's sound breaks up, and the cell says so for a minute.
  const shows = (row, output, kind) =>
    until(`Band ${row} on ${output}: ${kind}`, async () => {
      const s = await cellState(browser, `Band ${row}`, at(output));
      return s && (s.kind === kind || (kind === "playing" && s.kind === "dropouts")) ? s : null;
    }, 30000);
  await click(browser, await cellAt(browser, "Band 1", at(258)));
  await shows(1, 258, "playing");
  await click(browser, await cellAt(browser, "Band 2", at(first + 2)));
  await shows(2, first + 2, "playing");
  await until("both play", () => playsTo("anyway_route.speakers") === "test.laptop" && playsTo(`anyway_route.out.${(first - 1) / 256}`) === "test.usb", 20000);
  ok(true, "outputs: routed on the page, each stream of the engine plays to its own device");
  const page = `http://127.0.0.1:${web}/?engine=${encodeURIComponent(stage.ws)}`;
  const shot = async (name) => {
    if (!SHOTS) return;
    await browser.evaluate("document.activeElement?.blur()");
    if (browser.dark) await browser.dark(true);
    await sleep(3000); // the marks of the route just made go
    await screenshot(browser, join(SHOTS, `outputs-${name}-${FIREFOX ? "firefox" : "chrome"}.png`));
    if (browser.dark) await browser.dark(false);
  };
  await shot("desktop-open");

  // Edits for these outputs wait, and one of them fails meanwhile (a second device with its ID):
  // TAKE leaves out that line alone, and says so.
  const word = () => browser.evaluate(`document.getElementById('lock').textContent`);
  const says = (want, ms = 30000) => until(`the button says ${want}`, async () => ((await word()) === want ? true : Promise.reject(new Error(await word()))), ms);
  const routed = () => subscriptionsOf(cb.snapshot()).flatMap((s) => s.map.map(([ch, p]) => `${ch}>${p.Index}`)).sort().join(" ");
  const press = async (row, output) => click(browser, await cellAt(browser, `Band ${row}`, at(output)));
  const tv = portsOf(cb.snapshot()).outputs.find((o) => o.index % 256 === 1 && cb.snapshot().outputGroups.some((g) => g.first === o.index && g.name === "Television")).index;
  const television = () => device("test.tv", "Television", "FL FR");
  const set = routed();
  await lockTo(browser, "edit");
  await press(1, first);
  await press(2, tv);
  await press(1, 258);
  await says("Take 3");
  ok(routed() === set, `outputs: three edits wait, and nothing has changed (${set})`);
  television();
  await until("the television failed", () => cb.snapshot().outputGroups?.find((g) => g.first === tv)?.state === 3, 20000);
  await says("Take 2");
  const failing = await browser.evaluate(`document.getElementById('status').textContent`);
  ok(failing.includes("could not be opened"), `outputs: one that failed leaves the count, and that is said ("${failing}")`);
  await press(2, tv);
  await sleep(1000); // the count has just changed: TAKE rests
  await until("dropped", async () => (await word()) === "Take 2");
  await press(2, tv);
  const no = await browser.evaluate(`document.getElementById('status').textContent`);
  ok(no.includes("could not be opened") && (await word()) === "Take 2", `outputs: planned again it is refused ("${no}")`);
  await shot("desktop-edit");
  await pressOn(browser, "#lock");
  const want = [`1>${first}`, `2>${first + 2}`].sort().join(" ");
  await until("the take", () => routed() === want, 20000);
  await says("Locked");
  await shows(1, first, "playing");
  ok(true, `outputs: TAKE carries out the others at once (${want})`);
  for (let n = 0; n < 2; n += 1) gone("test.tv");
  television();
  await until("the television is one again", () => cb.snapshot().outputGroups?.find((g) => g.first === tv)?.state !== 3, 20000);
  // Direct, to the television too, and all as it was.
  await lockTo(browser, "direct");
  for (const [row, output] of [[1, tv], [1, 258]]) {
    await press(row, output);
    await shows(row, output, "playing");
  }
  for (const output of [tv, first]) await press(1, output);
  await until("as it was", () => routed() === set, 20000);
  ok(true, "outputs: in Direct each press switches at once");

  gone("test.usb");
  const silent = await shows(2, first + 2, "nosound");
  const red = await heads();
  ok(same(red.gone, ["Example USB"]) && silent.label.includes("Example USB is not here"), `outputs: pulled out, its name and its route are red, and say why (${JSON.stringify([red.gone, silent.label])})`);
  const other = (await cellState(browser, "Band 1", at(258))).kind;
  ok(["playing", "dropouts"].includes(other), `outputs: the Speakers play on (${other})`);
  await shot("desktop-gone");
  await pressOn(browser, "#matrix button.fold.more");
  const dot = () => browser.evaluate(`[...document.querySelectorAll('#matrix tr.channel td.sum')].map((t) => t.className.replace('bl-grp', '').trim())`);
  await until("a red dot on the fold", async () => (await dot()).some((c) => c.includes("prob")));
  ok(true, `outputs: folded, a red dot says that one of those is silent (${JSON.stringify(await dot())})`);
  await shot("desktop-gone-folded");
  usb();
  const plays = () => cb.snapshot().outputGroups?.find((g) => g.name === "Example USB")?.state === 1;
  await until("it plays again", plays, 20000);
  // Red may stay for a while on a busy computer, whose sound breaks up: said, not judged.
  const back = await until("no longer red", async () => (await dot()).some((c) => c.includes("on") && !c.includes("prob")), 20000).catch(() => false);
  if (!back) console.log(`note: still red, by its dropouts: ${JSON.stringify(cb.snapshot().alerts?.map((x) => x.text))}`);
  ok(playsTo(`anyway_route.out.${(first - 1) / 256}`) === "test.usb", "outputs: plugged in again, it plays again by itself");
  await shot("desktop-folded");

  // The phone, and its device page.
  await viewport(browser, true);
  await browser.navigate(page);
  await until("the phone's matrix", async () => (await heads()).more === "▸3", 60000);
  await pageRead(browser, 2);
  await shot("phone-folded");
  await pressOn(browser, "#matrix button.fold.more");
  await until("open on the phone", async () => (await heads()).open === "true");
  await shot("phone-open");
  gone("test.usb");
  await until("red on the phone", async () => (await heads()).gone.length === 1, 20000);
  await browser.evaluate("(() => { const g = document.querySelector('.phone-grid'); g.scrollLeft = g.scrollWidth; })()");
  await shot("phone-gone");
  usb();
  await until("back on the phone", async () => (await heads()).gone.length === 0, 20000);
  await pressOn(browser, "#matrix button.fold.more");
  await viewport(browser, false);
  await browser.navigate(page);
  await pageRead(browser, 2);

  // How many the card has is its own count: 2 more asked for, 2 more made.
  const card = () => portsOf(cb.snapshot()).outputs.filter((o) => o.index <= 256).length;
  const had = card();
  const plan = portCountPlan(cb, true, had + 2);
  ok(plan.ops.length === 2 && plan.ops.every((o) => o.method === "AddPort"), `outputs: the card's count is its own (${had}; ${JSON.stringify(plan.ops)})`);

  // The Speakers' device pulled out: they go nowhere by themselves; one press sends them on.
  gone("test.laptop");
  uses("test.tv");
  await until("the alert", () => browser.evaluate(`document.querySelector('nav.tabs .count') !== null`), 20000);
  await sleep(3000);
  ok(playsTo("anyway_route.speakers") === "", "outputs: the Speakers' device gone, they play nowhere else");
  await browser.navigate(`${page}#alerts`);
  const offered = () => until("the button in Alerts", () => browser.evaluate(`(() => { const b = [...document.querySelectorAll('#view-alerts button')].find((x) => x.textContent === 'Use Television'); if (!b) return null; b.id = 'go-on'; return b.parentElement.textContent; })()`), 30000);
  const line = await offered();
  ok(line.includes("Speakers: Laptop is not here"), `outputs: the alert says which, with the press beside it ("${line}")`);
  await shot("alert");
  // The line above it comes and goes with the sound of a busy computer: the page says so then.
  for (let n = 0; n < 20; n += 1) {
    await pressOn(browser, "#go-on");
    await sleep(300);
    if (!(await browser.evaluate(`document.getElementById('status').textContent`)).startsWith("The page moved")) break;
    await sleep(1000);
    await offered();
  }
  await until("the Speakers go on", () => playsTo("anyway_route.speakers") === "test.tv", 20000);
  // That alert is over, here and on the page. (One of a busy computer's own, "resyncing", may stand.)
  await until("the alert over", async () => !(cb.snapshot().alerts ?? []).some((x) => x.kind === 35) && (await browser.evaluate(`![...document.querySelectorAll('#view-alerts button')].some((x) => x.textContent === 'Use Television')`)), 20000);
  ok(true, "outputs: one press, and the Speakers play on what the computer uses now");
  await browser.navigate(`${page}#`);
  ok(browser.errors.length === 0, `no script errors with sound outputs${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  for (const p of [cb, cs]) p.close();
  for (const e of [booth, stage]) {
    e.child.stoppedByTest = true;
    e.child.kill("SIGINT");
  }
}

/**
 * A press never makes another route than the one aimed at. The page is drawn anew while the
 * pointer is aimed (another controller makes the send "Aux", whose rows are drawn before the
 * others, which move down): the press then lands where another crossing now is. It must do
 * nothing and say so, or make the route aimed at (where the page could keep the crossing in
 * its place); it must never make another. The same for a switch on the device page.
 */
/** A process and all it started, by process ID (Linux). */
function processTree(pid) {
  const parents = new Map();
  for (const d of readdirSync("/proc")) {
    if (!/^\d+$/.test(d)) continue;
    try {
      parents.set(Number(d), Number(readFileSync(`/proc/${d}/stat`, "utf8").split(") ").pop().split(" ")[1]));
    } catch {
      // it went
    }
  }
  const out = [pid];
  for (let k = 0; k < out.length; k += 1) for (const [p, parent] of parents) if (parent === out[k]) out.push(p);
  return out;
}

// The page asleep (its computer, or the tab): what it says of its links when it wakes. The
// browser, every process of it, is stopped, and goes on after a while.
async function asleep(browser) {
  if (process.platform !== "linux") return console.log("skip: stopping a browser's processes needs Linux's /proc");
  const aWeb = await freePort();
  const A = await startEngine("ZA", ["--page", PAGE], aWeb);
  const B = await startEngine("ZB", ["--allow-page", `http://127.0.0.1:${aWeb}`]);
  await viewport(browser, false);
  await browser.navigate(`http://127.0.0.1:${A.web}/?engine=${encodeURIComponent(B.ws)}`);
  const sign = () => browser.evaluate(`document.getElementById('link').dataset.sign`);
  await until("both live", async () => (await sign()) === "good" && (await browser.evaluate(`document.getElementById('link-spoken').textContent`)).includes("2 of 2"), 40000);
  // Every change of the sign and its word, as it comes.
  const watch = () => browser.evaluate(`(() => { const l = document.getElementById('link'), w = document.getElementById('link-text'); const log = (window.__signs = []); const note = () => { const x = l.dataset.sign + ' ' + w.textContent; if (log.at(-1)?.[0] !== x) log.push([x, Math.round(performance.now())]); }; note(); window.__signsWatch?.disconnect(); window.__signsWatch = new MutationObserver(note); window.__signsWatch.observe(l, { attributes: true, childList: true, characterData: true, subtree: true }); })()`);
  const seen = async () => JSON.parse(await browser.evaluate(`JSON.stringify(window.__signs.map((x) => x[0]))`));
  const stop = async (ms) => {
    const tree = processTree(browser.child.pid);
    for (const p of tree) process.kill(p, "SIGSTOP");
    await sleep(ms);
    for (const p of tree.reverse()) process.kill(p, "SIGCONT");
  };
  // All three when the scene is asked for by name; one of them in a whole run.
  for (const s of (process.env.E2E_SCENE ?? "").includes("asleep") ? [12, 22, 50] : [22]) {
    await lockTo(browser, "direct");
    await watch();
    await stop(s * 1000);
    await until(`locked after a stop of ${s} s`, async () => (await lockMode(browser)) === "locked", 3000);
    ok(true, `asleep: stopped for ${s} s in Direct, the page wakes Locked`);
    await until("the page checks", async () => (await seen()).some((x) => x === "good Checking"), 15000).catch(async (e) => {
      throw new Error(`${e.message} after a stop of ${s} s (${await browser.evaluate("JSON.stringify([window.__signs, Math.round(performance.now())])")})`);
    });
    await until("and says Live again", async () => (await seen()).at(-1) === "good Live", 15000);
    await sleep(8000);
    const all = await seen();
    ok(all.every((x) => x === "good Live" || x === "good Checking") && all.at(-1) === "good Live", `asleep: stopped for ${s} s and woken, the page keeps the dot, says "Checking", then "Live" (${all.join(", ")})`);
  }
  // The network comes back 8 s after the page: the engines are held from just after the stop
  // began until then. What they said in between the two is read after the wake and is no sign of
  // life: the sign keeps checking until they are heard. Held for 20 s in all: an engine's own
  // watchdog ends it after 30.
  {
    await watch();
    const tree = processTree(browser.child.pid);
    for (const p of tree) process.kill(p, "SIGSTOP");
    await sleep(300);
    for (const e of [A, B]) e.child.kill("SIGSTOP");
    await sleep(12_000);
    for (const p of tree.reverse()) process.kill(p, "SIGCONT");
    await sleep(8000);
    const held = await seen();
    for (const e of [A, B]) e.child.kill("SIGCONT");
    await until("Live once they are heard", async () => (await seen()).at(-1) === "good Live", 20000);
    await sleep(5000);
    const all = await seen();
    ok(held.at(-1) === "good Checking" && all.every((x) => x === "good Live" || x === "good Checking") && all.at(-1) === "good Live", `asleep: with the network back only 8 s after the wake the page checks until then, and says no cross (${all.join(", ")})`);
  }
  // One that died meanwhile is told within 25 s of the page's running.
  await watch();
  B.child.kill("SIGSTOP");
  try {
    await stop(12_000);
    const t0 = Date.now();
    await until("the dead engine told", async () => (await sign()) === "degraded", 40000);
    const took = Date.now() - t0;
    ok(took < 25_500, `asleep: an engine that died beside it is told ${(took / 1000).toFixed(1)} s after the page woke (at most 25; ${(await seen()).join(", ")})`);
  } finally {
    B.child.kill("SIGCONT");
  }
  for (const e of [A, B]) {
    e.child.stoppedByTest = true;
    e.child.kill("SIGINT");
  }
}

// The link sign in the header: the connected device's name, a dot or a cross with the word,
// and the details that slide out. The words are the core's (view::link::link_summary).
async function linkSign(browser) {
  const aWeb = await freePort();
  const A = await startEngine("LA", ["--page", PAGE], aWeb);
  const B = await startEngine("LB", ["--allow-page", `http://127.0.0.1:${aWeb}`]);
  const ca = await checker(A);
  const cb = await checker(B);
  const routes = () => [...routesOf(ca), ...routesOf(cb)];
  const status = () => browser.evaluate(`document.getElementById('status').textContent`);
  const sign = () =>
    browser.evaluate(`(() => {
      const l = document.getElementById('link'), w = document.getElementById('link-who'), p = document.getElementById('link-panel'), b = document.getElementById('link-sign'), k = document.getElementById('lock');
      const box = (n) => { const r = n.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, left: Math.round(r.left), right: Math.round(r.right), w: Math.round(r.width) }; };
      const m = document.getElementById('matrix').getBoundingClientRect();
      return {
        sign: l.dataset.sign, who: w.textContent, title: w.title, href: w.getAttribute('href') || '', word: document.getElementById('link-text').textContent,
        spoken: document.getElementById('link-spoken').textContent, tab: document.title, open: !p.hidden,
        panel: p.hidden ? [] : [...p.querySelectorAll('p, li')].map((x) => x.textContent),
        kids: w.children.length + p.querySelectorAll('img, b, script').length, ran: window.__x === 1,
        head: Math.round(document.querySelector('header.top').getBoundingClientRect().height), matrixTop: Math.round(m.top),
        below: document.querySelector('nav').getBoundingClientRect().top - document.querySelector('header.top').getBoundingClientRect().top, toMatrix: m.top - document.querySelector('header.top').getBoundingClientRect().top + document.getElementById('matrix').parentElement.scrollTop, grid: document.getElementById('matrix').parentElement.scrollTop, over: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        whoBox: box(w), signBox: box(b), lockBox: k.hidden ? null : box(k), cut: w.scrollWidth > w.clientWidth, wide: window.innerWidth,
        lamp: getComputedStyle(l.querySelector('.lamp')).borderRadius,
      };
    })()`);
  const state = (what, test) => until(what, async () => { const s = await sign(); return test(s) ? s : null; }, 40000);
  // The header scrolls with the page, and the page scrolls by itself when rows arrive above the
  // matrix's first one (another scene's sends, announced still): the crossings keep their place
  // and the header goes. A person scrolls up again; so does this, until the page is at rest.
  const atTop = () =>
    until("the page's top at rest", async () => {
      await browser.evaluate(`(() => { document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, 0); })()`);
      await settled(browser);
      const s = await sign();
      return s.signBox.y > 0 ? s : null;
    });
  const open = async () => {
    await browser.click((await atTop()).signBox);
    return state("the details open", (x) => x.open);
  };
  const shot = async (name) => { if (SHOTS) await screenshot(browser, join(SHOTS, `live-sign-${name}.png`)); };
  await cb.rename("Stage box");
  // Something to route, so that a press outside the details has a crosspoint to land on.
  for (const op of newSendPlan(ca, "Desk", [1, 2]).ops) await ca.call(op.method, op.args);
  await until("the send", () => sendsOf(ca.snapshot()).some((x) => x.name === "Desk"));
  const MARKUP = `<img src=x onerror="window.__x=1"> <b>Desk</b>`;
  // 255 bytes, wide in any font: how wide a note is drawn differs much from machine to machine.
  const LONG = `${"\u{1F3B5}".repeat(40)}${"W".repeat(95)}`;

  for (const phone of [false, true]) {
    const at = phone ? "phone" : "desktop";
    await ca.rename("Laptop");
    await viewport(browser, phone);
    await browser.navigate(`http://127.0.0.1:${A.web}/?engine=${encodeURIComponent(B.ws)}`);
    let s = await state("all live", (x) => x.sign === "good" && x.who === "Laptop" && x.spoken.includes("2 of 2"));
    ok(s.word === "Live" && s.tab === "Laptop \u00b7 Anyway Route" && s.spoken === "Connected to Laptop, Live, 2 of 2 devices live", `link, ${at}: the connected engine's name left of the sign, "Live", the tab's title and the spoken text (${JSON.stringify([s.who, s.word, s.tab, s.spoken])})`);
    ok(s.whoBox.right <= s.signBox.left && s.lamp.startsWith("50%"), `link, ${at}: the name stands left of a round dot (${s.whoBox.right} <= ${s.signBox.left}, radius ${s.lamp})`);
    s = await atTop();
    const head = s.head;
    const top = s.matrixTop;
    const below = s.below;
    const toMatrix = s.toMatrix;

    // The details: over the matrix, moving nothing; closed by Escape, by the sign, by a press outside.
    s = await open();
    ok(same(s.panel, ["2 of 2 live", "Laptop \u00b7 Live \u00b7 connected", "Stage box \u00b7 Live"]) && s.matrixTop === top && s.head === head, `link, ${at}: the details say the count and each device, the connected one marked, and move nothing (${JSON.stringify(s.panel)}; matrix ${top} then ${s.matrixTop})`);
    await key(browser, "Escape", "Escape", 27);
    s = await state("closed by Escape", (x) => !x.open);
    await open();
    await browser.click((await atTop()).signBox);
    await state("closed by the sign", (x) => !x.open);
    ok(true, `link, ${at}: Escape closes the details, and so does the sign`);
    // A press outside, on a crosspoint that would make a route: by the mouse, and by a finger.
    s = await open();
    if (phone) await shot("good-phone-open");
    else {
      await key(browser, "Escape", "Escape", 27);
      await state("closed", (x) => !x.open);
      await browser.evaluate(`document.activeElement.blur()`);
      await shot("good-desktop");
      s = await open();
    }
    const p = await browser.evaluate(`(() => { const b = [...document.querySelectorAll('#matrix button.x')].find((x) => { const r = x.getBoundingClientRect(); const pr = document.getElementById('link-panel').getBoundingClientRect(); return !x.disabled && r.width > 0 && r.top > pr.bottom + 4 && r.bottom < innerHeight && r.left > 0 && r.right < innerWidth && document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === x; }); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    if (!p) throw new Error(`link, ${at}: no crosspoint to press outside the details`);
    if (phone && browser.tap) await browser.tap(p);
    else await browser.click(p);
    s = await state("closed by a press outside", (x) => !x.open);
    await sleep(800);
    ok(routes().length === 0, `link, ${at}: a ${phone && browser.tap ? "tap" : "press"} outside, on a crosspoint, closes the details and does nothing else (${JSON.stringify(routes())})`);
    // And the same crosspoint takes the next press: nothing was left swallowing.
    await lockTo(browser, "direct");
    if (phone && browser.tap) await tap(browser, p);
    else await click(browser, p);
    await until("the route by the next press", () => routes().length === 1);
    for (const pr of [ca, cb]) for (const x of subscriptionsOf(pr.snapshot())) await pr.call("DeleteEndpoint", [x.id]);
    await until("no routes", () => routes().length === 0);
    ok(true, `link, ${at}: the press after it makes its route`);

    // A name with markup in it is text.
    await ca.rename(MARKUP);
    s = await state("the renamed engine", (x) => x.who === MARKUP);
    ok(s.kids === 0 && !s.ran && s.title === `${MARKUP} \u00b7 Live` && s.tab.startsWith(MARKUP), `link, ${at}: a rename is followed live, and a name with markup is text in the header, its title and the tab (${JSON.stringify(s.who)})`);
    s = await open();
    ok(s.panel[1] === `${MARKUP} \u00b7 Live \u00b7 connected` && s.kids === 0 && !s.ran, `link, ${at}: and text in the details (${JSON.stringify(s.panel[1])})`);
    await key(browser, "Escape", "Escape", 27);
    await state("closed", (x) => !x.open);

    // 255 bytes of name: cut with an ellipsis, whole in the title; the sign and the lock keep their place, the header its height.
    await ca.rename(LONG);
    s = await state("the long name", (x) => x.title === `${LONG} \u00b7 Live`);
    // Measured from the header's own top and without the grid's own scroll (the phone's; a tap
    // may scroll it): a scroll is no move of the layout.
    ok((phone || s.cut) && s.head === head && s.below === below && s.toMatrix === toMatrix && s.over <= 0, `link, ${at}: a 255-byte name is cut; the header keeps its height, the tabs and the matrix their place below it, and the page its width (${head} then ${s.head} px; tabs ${below} then ${s.below}; matrix ${toMatrix} then ${s.toMatrix}, its grid scrolled by ${s.grid}; ${s.over} px too wide)`);
    ok(s.signBox.w > 0 && s.signBox.right <= s.wide && (!s.lockBox || (s.lockBox.right <= s.wide && s.lockBox.left - s.signBox.right >= 8)) && s.word === "Live" && (phone ? s.whoBox.w === 0 : s.whoBox.w > 40), `link, ${at}: the word Live and the lock never give way to it, 8 px or more between them, and ${phone ? "under 480 px the name is not drawn" : "the name is drawn"} (name ${s.whoBox.w} px, sign ${s.signBox.left}..${s.signBox.right}, lock ${s.lockBox ? `${s.lockBox.left}..${s.lockBox.right}` : "hidden"}, window ${s.wide})`);
  }

  // The name opens that engine's page, as its name in the matrix does.
  await ca.rename("Laptop");
  await viewport(browser, false);
  let s = await state("named again", (x) => x.who === "Laptop");
  s = await atTop();
  await browser.click(s.whoBox);
  const hash = await until("the device page", () => browser.evaluate(`location.hash.startsWith('#device=') ? location.hash : null`));
  ok(hash === s.href, `link: the name opens the connected engine's page (${hash})`);
  await browser.evaluate(`location.hash = ''`);

  // A device that no longer answers: a cross, the word still Live, the missing one first with since when.
  cb.close();
  B.child.stoppedByTest = true;
  B.child.kill("SIGINT");
  s = await state("degraded", (x) => x.sign === "degraded");
  ok(s.word === "Live" && !s.lamp.startsWith("50%") && s.who === "Laptop", `link: a device gone makes the sign a cross, the word stays Live (${s.sign}, radius ${s.lamp})`);
  s = await open();
  ok(s.panel[0] === "1 of 2 live" && /^Stage box \u00b7 Not reachable since \d\d:\d\d$/.test(s.panel[1]) && s.panel[2] === "Laptop \u00b7 Live \u00b7 connected", `link: the details put the missing device first, with since when (${JSON.stringify(s.panel)})`);
  await shot("degraded-desktop-open");
  await key(browser, "Escape", "Escape", 27);
  await state("closed", (x) => !x.open);
  if (SHOTS) {
    await viewport(browser, true);
    await state("degraded at phone width", (x) => x.sign === "degraded" && x.wide < 700);
    await browser.evaluate(`document.activeElement.blur()`);
    await shot("degraded-phone");
    await viewport(browser, false);
  }

  // The page's own link gone: Lost, and the name stays so that one sees what was lost.
  ca.close();
  A.child.stoppedByTest = true;
  A.child.kill("SIGINT");
  s = await state("lost", (x) => x.sign === "lost");
  ok(s.word === "Lost" && s.who === "Laptop" && s.spoken === "Connection to Laptop lost", `link: the page's own link gone says Lost and keeps the name (${JSON.stringify([s.who, s.word, s.spoken])})`);

  // Another engine answers at the page's address: the name changes, and the status line says so once.
  await until("A gone", () => A.child.exitCode !== null, 20000);
  const C = await startEngine("LC", ["--page", PAGE], aWeb);
  s = await state("handed on", (x) => x.who === "Engine LC" && x.word === "Live");
  const said = await until("the handover said", async () => { const t = await status(); return t.includes("Engine LC") ? t : null; });
  ok(said === "Connected to Engine LC now (was Laptop)." && s.tab === "Engine LC \u00b7 Anyway Route", `link: another engine at the page's address: the name follows and the page says so ("${said}"; tab "${s.tab}")`);
  // The same address and the same NAME, another device: said by its ID.
  C.child.stoppedByTest = true;
  C.child.kill("SIGINT");
  await until("C gone", () => C.child.exitCode !== null, 20000);
  const D2 = await startEngine("LD", ["--page", PAGE], aWeb, { name: "Engine LC" });
  const again = await until("the other of the same name said", async () => { const t = await status(); return t.includes("also named") ? t : null; }, 40000);
  ok(again === "Another device answers here now, also named Engine LC.", `link: another engine of the same name at the page's address is said too ("${again}")`);
  // The same device after a restart is no other.
  await browser.evaluate(`document.getElementById('status').textContent = ''`);
  D2.child.stoppedByTest = true;
  D2.child.kill("SIGINT");
  await until("D gone", () => D2.child.exitCode !== null, 20000);
  await state("lost again", (x) => x.sign === "lost");
  const D3 = await startEngine("LD", ["--page", PAGE], aWeb, { name: "Engine LC" });
  await state("back", (x) => x.word === "Live" && x.sign === "degraded");
  await sleep(3000);
  ok((await status()) === "", `link: the same engine started again is not said to be another`);
  // Its process stopped (frozen), the connection standing: not good for longer than 25 s.
  D3.child.kill("SIGSTOP");
  const t0 = Date.now();
  try {
    await state("the frozen engine lost", (x) => x.sign === "lost");
    const took = Date.now() - t0;
    // Over 10 s: by its silence, not by a connection that closed.
    ok(took > 10_000 && took < 26_000, `link: a frozen engine is no longer said to be live after ${(took / 1000).toFixed(1)} s (its connection stands; at most 25 s)`);
  } finally {
    D3.child.kill("SIGCONT");
  }
  const t1 = Date.now();
  await state("the frozen engine heard again", (x) => x.sign !== "lost" && x.word === "Live");
  ok(Date.now() - t1 < 2000, `link: it goes on, and is said to be live again after ${Date.now() - t1} ms`);
  D3.child.stoppedByTest = true;
  D3.child.kill("SIGINT");
}

/**
 * The page's own device is read after the others: its section comes in as the first column and the
 * first rows, and everything moves. A press at that moment makes the route aimed at or none. And
 * renamed or moved, it stands where it stood.
 */
async function homeComesLate(browser) {
  const aWeb = await freePort();
  const A = await startEngine("HA", ["--page", PAGE], aWeb);
  const B = await startEngine("HB", ["--allow-page", `http://127.0.0.1:${aWeb}`]);
  const ca = await checker(A);
  const cb = await checker(B);
  for (const name of ["Choir", "Organ"]) {
    for (const op of newSendPlan(ca, name, [1, 2]).ops) await ca.call(op.method, op.args);
    await until(`the send ${name}`, () => sendsOf(ca.snapshot()).find((x) => x.name === name));
  }
  await until("B sees both", () => ["Choir", "Organ"].every((n) => (cb.snapshot().streamsSeen ?? []).some((s) => s.Name === n || s.name === n)), 40000).catch(() => {});
  const col = outputColKey(normalUrl(`ws://127.0.0.1:${B.web}/`), 1);
  const at = () => browser.evaluate(`(() => { ${HELPERS}; const c = __cell("Organ 1", ${JSON.stringify(col)}); if (!c) return null; const r = c.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  // The matrix may be scrolled when the scene begins: the crossing would be under its head, and the
  // pointer on that.
  const inView = async () => {
    await browser.evaluate(`document.getElementById('matrix').parentElement.scrollTo(0, 0)`);
    await until("the crossing in view", async () => {
      const p = await at();
      return p && browser.evaluate(`document.elementFromPoint(${p.x}, ${p.y})?.closest('td') != null`);
    });
  };
  const sections = () => browser.evaluate(`[...document.querySelectorAll('#matrix tr.h-loc th:not(.corner)')].map((t) => t.title)`);
  const status = () => browser.evaluate(`document.getElementById('status').textContent`);
  const press = async (p) => {
    await browser.mouseDown(p);
    await browser.mouseUp(p);
    await sleep(1500);
  };
  const clear = async () => {
    for (const p of [ca, cb]) for (const s of subscriptionsOf(p.snapshot())) await p.call("DeleteEndpoint", [s.id]);
    await until("no routes", () => routesOf(ca).length + routesOf(cb).length === 0);
  };
  // What the page asks its own engine is held back until __go(): it reads B first. Nothing is
  // drawn to press meanwhile, and once it is, no column moves: this device's stand first.
  const held = await browser.before(`
    const real = WebSocket.prototype.send;
    const held = [];
    let hold = true;
    WebSocket.prototype.send = function (d) { if (hold && this.url.includes(':${aWeb}/')) held.push([this, d]); else real.call(this, d); };
    window.__go = () => { hold = false; for (const [w, d] of held) real.call(w, d); };
    window.__left = [];
    window.__states = [];
    const look = () => {
      const st = document.getElementById('link')?.dataset.state;
      if (st !== window.__states.at(-1)) window.__states.push(st);
      const th = [...document.querySelectorAll('#matrix th.ch[data-col]')].find((t) => t.dataset.col === ${JSON.stringify(col)});
      if (th && th.getClientRects().length) window.__left.push(Math.round(th.getBoundingClientRect().left));
      requestAnimationFrame(look);
    };
    document.addEventListener('DOMContentLoaded', look);
  `);
  await viewport(browser, false);
  await browser.navigate(`http://127.0.0.1:${aWeb}/?engine=${encodeURIComponent(B.ws)}`);
  await sleep(4000);
  const waits = await browser.evaluate(`({ link: document.getElementById('link').dataset.state, all: window.__states.join(), matrix: document.getElementById('matrix').getClientRects().length, seen: window.__left.length, columns: document.querySelectorAll('#matrix th.device').length })`);
  await browser.evaluate(`window.__go()`);
  await until("This device first", async () => (await sections())[0] === "This device" && (await at()), 20000);
  await sleep(2500);
  const lefts = await browser.evaluate(`window.__left`);
  ok(waits.matrix === 0 && waits.seen === 0 && waits.columns === 1 && lefts.length > 10 && new Set(lefts).size === 1, `home: nothing is drawn to press until the page's own device is read, and then no column moves (${JSON.stringify([waits, lefts.length, [...new Set(lefts)]])})`);
  await held();
  // Its link fails: the others are not kept from being seen.
  const cut = await browser.before(`
    const W = WebSocket;
    window.WebSocket = class extends W { constructor(u, p) { super(String(u).includes(':${aWeb}/') ? 'ws://127.0.0.1:9/' : u, p); } };
  `);
  await browser.navigate(`http://127.0.0.1:${aWeb}/?engine=${encodeURIComponent(B.ws)}`);
  await until("B's columns, without the page's own device", async () => (await at()) && !(await sections()).includes("This device"), 30000);
  ok(true, "home: when its link fails, the other devices are shown without it");
  await cut();
  await browser.navigate(`http://127.0.0.1:${aWeb}/?engine=${encodeURIComponent(B.ws)}`);
  await until("both", async () => (await sections())[0] === "This device" && (await at()), 20000);
  await lockTo(browser, "direct");

  // Renamed, and told another location: the same section, and nothing moves under the pointer.
  await clear();
  await sleep(1500);
  await inView();
  const p = await at();
  await browser.move(p);
  await sleep(1000);
  await ca.rename("Zebra");
  await until("the new name in the matrix", () => browser.evaluate(`[...document.querySelectorAll('#matrix th.device')].some((t) => t.title.includes('Zebra'))`));
  await press(p);
  const renamed = [await sections(), await at(), routesOf(ca), routesOf(cb), await status()];
  ok(renamed[0][0] === "This device" && renamed[1].x === p.x && renamed[2].length === 0 && (renamed[3].length === 0 || same(renamed[3], ["Organ: 1>1"])), `home: renamed, it is first as before, and a press as the name changes makes the route aimed at or none (${JSON.stringify(renamed)}; aimed at ${JSON.stringify(p)})`);
  await clear();
  await ca.setRole("Zoo / Cage 1");
  await sleep(2500);
  const moved = [await sections(), await at()];
  ok(moved[0][0] === "This device" && !moved[0].includes("Zoo") && moved[1].x === p.x && moved[1].y === renamed[1].y, `home: told another location it stays where it is, and that location is not listed (${JSON.stringify(moved)})`);
}

async function movedUnderThePointer(browser) {
  const aWeb = await freePort();
  const A = await startEngine("MA", ["--page", PAGE], aWeb);
  const B = await startEngine("MB", ["--allow-page", `http://127.0.0.1:${aWeb}`]);
  const ca = await checker(A);
  const cb = await checker(B);
  const make = async (name) => {
    for (const op of newSendPlan(ca, name, [1, 2]).ops) await ca.call(op.method, op.args);
    return until(`the send ${name}`, () => sendsOf(ca.snapshot()).find((x) => x.name === name));
  };
  await make("Booth mic");
  await make("Tree desk");
  const keyA = normalUrl(`ws://127.0.0.1:${A.web}/`);
  const MOVED = "The matrix moved as you pressed. Nothing changed; press again.";
  const MOVED_PAGE = "The page moved as you pressed. Nothing changed; press again.";
  const FLIPPED = "This route changed as you pressed. Nothing changed; press again.";
  const status = () => browser.evaluate(`document.getElementById('status').textContent`);
  const groups = () => browser.evaluate(`[...document.querySelectorAll('#matrix tr.group .fold-name')].map((t) => t.textContent)`);
  const aim = () => cellAt(browser, "Tree desk 1", outputColKey(keyA, 1));
  const routes = () => [...routesOf(ca), ...routesOf(cb)];
  // Where a crossing on Out 1 is, read without scrolling to it (cellAt scrolls, which moves the matrix under the pointer by the test's own doing).
  const where = (row) => browser.evaluate(`(() => { ${HELPERS}; const r = __cell(${JSON.stringify(row)}, ${JSON.stringify(outputColKey(keyA, 1))}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  const fresh = async (phone) => {
    for (const p of [ca, cb]) for (const s of subscriptionsOf(p.snapshot())) await p.call("DeleteEndpoint", [s.id]);
    for (const x of sendsOf(ca.snapshot())) if (x.name === "Aux") await ca.call("DeleteEndpoint", [x.id]);
    await until("no routes and no Aux", () => routes().length === 0 && !sendsOf(ca.snapshot()).some((x) => x.name === "Aux"));
    await viewport(browser, phone);
    await browser.evaluate(`localStorage.clear()`).catch(() => {});
    await browser.navigate(`http://127.0.0.1:${A.web}/?engine=${encodeURIComponent(B.ws)}`);
    await until("both engines read", async () => {
      const t = await browser.evaluate(`[...document.querySelectorAll('#matrix th.device')].map((t) => t.title)`);
      return t.length === 2 && t.every((x) => x && !x.includes("being read"));
    });
    await until("the sends drawn, Aux not", async () => {
      const g = await groups();
      return g.includes("Tree desk") && !g.includes("Aux");
    });
    await lockTo(browser, "direct");
    await settled(browser);
  };
  // Another controller makes the send; the page has drawn it when its group is there.
  const move = async () => {
    await make("Aux");
    await until("Aux drawn", async () => (await groups()).includes("Aux"));
  };
  // What the press did, once it had the time to do anything: only the route aimed at, or nothing and the words.
  const judge = async (what, words = MOVED) => {
    await sleep(1500);
    const [r, said] = [routes(), await status()];
    const aimed = same(r, ["Tree desk: 1>1"]);
    ok(aimed || (r.length === 0 && said === words), `moved: ${what}: ${aimed ? "the route aimed at, kept in its place" : r.length === 0 ? "nothing, and the page says so" : `ANOTHER ROUTE ${JSON.stringify(r)}`} ("${said}")`);
    return aimed;
  };
  for (const phone of [false, true]) {
    const kind = phone ? "a tap on the phone" : "the mouse";
    const down = (p) => (phone ? browser.touchDown(p) : browser.mouseDown(p));
    const up = (p) => (phone ? browser.touchUp() : browser.mouseUp(p));

    // Nothing moves: the press makes the route, and its row and column show it for a moment.
    await fresh(phone);
    let p = await aim();
    if (!phone) await browser.move(p);
    await down(p);
    await up(p);
    await until("the route", () => same(routes(), ["Tree desk: 1>1"]));
    ok(true, `moved: ${kind}, nothing moving: the route aimed at`);
    const marked = await until("the marks", () => browser.evaluate(`(() => { const m = [...document.querySelectorAll('#matrix th.made')]; return m.length === 2 ? m.map((t) => t.dataset.row ? 'row' : 'col').sort().join() : null; })()`));
    ok(marked === "col,row", `moved: ${kind}: the made route's row and column are marked (${marked})`);

    // The matrix moves between the aim and the press.
    await fresh(phone);
    p = await aim();
    if (!phone) await browser.move(p);
    await move();
    await down(p);
    await up(p);
    const kept = await judge(`${kind}, the matrix moved before the press`);
    if (!kept) {
      // The second press, on the crossing where it is now, once the page is at rest.
      await settled(browser);
      p = await aim();
      await down(p);
      await up(p);
      await until("the route at the second press", () => same(routes(), ["Tree desk: 1>1"]));
      ok(true, `moved: ${kind}: the second press makes the route`);
    }

    // The matrix moves between the press and the release.
    await fresh(phone);
    p = await aim();
    if (!phone) await browser.move(p);
    await down(p);
    await move();
    await up(p);
    await judge(`${kind}, the matrix moved between the press and the release`);

    // A route that is on slides under the pointer: the press does not take it away.
    await fresh(phone);
    await ca.call("AddEndpoint", [subscription("Booth mic", [[1, { Direction: 2, Index: 1 }]]), "Running"]);
    const on = await until("Booth mic on Out 1", () => same(routes(), ["Booth mic: 1>1"]));
    if (on) {
      // Aimed at the crossing under which Booth mic 1's will slide: Tree desk 1 is one group below it.
      p = await aim();
      const above = await where("Booth mic 1");
      if (!phone) await browser.move(p);
      await move();
      const now = await where("Booth mic 1");
      await down(p);
      await up(p);
      await sleep(1500);
      const r = routes();
      const slid = Math.abs(now.y - p.y) < 2;
      ok(
        same(r, ["Booth mic: 1>1"]) || same(r, ["Tree desk: 1>1"]),
        `moved: ${kind}, a route that is on ${slid ? "slid under the pointer" : `moved (from ${above.y} to ${now.y}, the press at ${p.y})`}: it plays on (${JSON.stringify(r)}; "${await status()}")`,
      );
    }

    // Another controller makes the very route aimed at, just before the press: the press
    // would switch it off. It does nothing, and the page says so.
    const other = () => ca.call("AddEndpoint", [subscription("Tree desk", [[1, { Direction: 2, Index: 1 }]]), "Running"]);
    const drawnOn = () => until("the route drawn", async () => (await cellState(browser, "Tree desk 1", outputColKey(keyA, 1)))?.pressed === "true");
    await fresh(phone);
    p = await aim();
    if (!phone) await browser.move(p);
    await other();
    await drawnOn();
    await down(p);
    await up(p);
    await sleep(1500);
    ok(same(routes(), ["Tree desk: 1>1"]) && (await status()) === FLIPPED, `moved: ${kind}, another made the route aimed at just before the press: it plays on (${JSON.stringify(routes())}; "${await status()}")`);
    // The same while the pointer is down.
    await fresh(phone);
    p = await aim();
    if (!phone) await browser.move(p);
    await down(p);
    await other();
    await drawnOn();
    await up(p);
    await sleep(1500);
    ok(same(routes(), ["Tree desk: 1>1"]) && (await status()) === FLIPPED, `moved: ${kind}, another made the route aimed at while the pointer was down: it plays on (${JSON.stringify(routes())}; "${await status()}")`);
    // And once it has been on for a while, the press takes it away, as a press does.
    await settled(browser);
    await sleep(900);
    p = await aim();
    await down(p);
    await up(p);
    await until("the route off", () => routes().length === 0);
    const off = await until("off said", async () => ((await status()).endsWith(" · off") ? await status() : null));
    ok(off.endsWith(" · off"), `moved: ${kind}: a press on a route that has been on a while takes it away and says off ("${off}")`);
  }

  // The status line never moves the matrix: on a phone, words that would take three lines
  // (long names, "on, takes over from") once pushed every row down by one, outside any draw, and
  // the next tap made another route.
  {
    const L1 = "Wireless handheld microphone stage left four";
    const L2 = "Wireless headset microphone stage right six";
    await fresh(true);
    await make(L1);
    await make(L2);
    await until("the long names drawn", async () => (await groups()).includes(L2));
    await ca.call("AddEndpoint", [subscription(L2, [[1, { Direction: 2, Index: 1 }]]), "Running"]);
    await until("the long route drawn", async () => (await cellState(browser, `${L2} 1`, outputColKey(keyA, 1)))?.pressed === "true");
    await settled(browser);
    await sleep(900);
    const spot = (row, n) => browser.evaluate(`(() => { ${HELPERS}; const r = __cell(${JSON.stringify(row)}, ${JSON.stringify(outputColKey(keyA, n))}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    const high = () => browser.evaluate(`document.getElementById('status').getBoundingClientRect().height`);
    const [h0, first, next] = [await high(), await spot(`${L1} 1`, 1), await spot("Tree desk 2", 2)];
    await browser.touchDown(first);
    await browser.touchUp();
    await until("the long route replaced", () => same(routes(), [`${L1}: 1>1`]));
    await until("said", async () => (await status()).includes("on, takes over from"));
    const [h1, after] = [await high(), await spot("Tree desk 2", 2)];
    ok(h1 === h0 && Math.abs(after.y - next.y) < 1, `moved: the status line keeps its height (${h0} then ${h1} px) and the rows their place (${next.y} then ${after.y}) whatever it says`);
    await browser.touchDown(next);
    await browser.touchUp();
    await sleep(1500);
    const r = routes();
    ok(same(r, [`${L1}: 1>1`, "Tree desk: 2>2"].sort()) || same(r, [`${L1}: 1>1`]), `moved: a tap after long words on the status line makes the route aimed at or none (${JSON.stringify(r)}; "${await status()}")`);
    for (const x of sendsOf(ca.snapshot())) if (x.name === L1 || x.name === L2) await ca.call("DeleteEndpoint", [x.id]);
  }

  // The page's timers run at their real pace in the test's browser, and the page counts as
  // visible: else the look every 100 ms is not what is tested. Measured 2026-12-22: 20 times
  // in 2 s in headless Chrome 159 with no flag for it, and in Firefox.
  {
    await fresh(false);
    const pace = await browser.evaluate(`new Promise((done) => { let n = 0; const t = setInterval(() => n++, 100); setTimeout(() => { clearInterval(t); done([n, document.hidden, document.visibilityState].join()); }, 2050); })`);
    const [ticks, hidden] = pace.split(",");
    ok(Number(ticks) >= 15 && hidden === "false", `moved: a 100 ms timer ran ${ticks} times in 2 s in the test's browser and the page is ${hidden === "false" ? "visible" : "HIDDEN"} (${pace})`);
  }

  // Only the place in the window counts. The page is scrolled to its end; the user's own
  // scroll holds no press back; then something below the matrix gets shorter with no draw,
  // the browser scrolls by itself, and the rows slide under the pointer.
  {
    await fresh(false);
    await aim();
    // What stands on the page comes in more than one draw: its height is measured once it has
    // been the same for 2 s.
    const tall = () => browser.evaluate(`document.documentElement.scrollHeight + ' ' + [...document.querySelectorAll('#view-matrix > *, body > *, main > *')].filter((x) => x.offsetHeight).map((x) => (x.id || x.tagName) + ':' + x.offsetHeight).join(' ')`);
    const heights = [await tall()];
    for (let same = 0; same < 10; ) {
      if (heights.length > 60) throw new Error(`the page's height never came to rest: ${heights.slice(-4).join(" | ")}`);
      await sleep(200);
      const now = await tall();
      if (now === heights.at(-1)) same += 1;
      else (heights.push(now), (same = 0));
    }
    if (heights.length > 1) console.log(`     the page's height came to rest: ${heights.join(" | ")}`);
    const added = await browser.evaluate(`(() => { ${HELPERS}; const r = __cell("Tree desk 1", ${JSON.stringify(outputColKey(keyA, 1))}).getBoundingClientRect(); const d = document.createElement('div'); d.id = 'e2e-below'; const h = Math.max(48, Math.round(r.top + window.scrollY - 100 + window.innerHeight - document.documentElement.scrollHeight)); d.style.height = h + 'px'; document.body.append(d); return h; })()`);
    // The page scrolls now and a scroll bar may have taken from its width: that is a change
    // of size, seen at the next look. No pointer has been heard since the page was opened,
    // so it does not look ten times a second yet: the test has it look, as a resize does.
    await sleep(600);
    await browser.evaluate(`window.dispatchEvent(new Event('resize'))`);
    await sleep(600);
    // A real wheel, as the browser hears a user's: down, by whichever box scrolls under the
    // pointer (the window, or the matrix's own box in a low window).
    const scrollY = () => browser.evaluate(`Math.round(window.scrollY + document.getElementById('matrix').parentElement.scrollTop)`);
    // The row aimed at stays clear of the matrix's head, which stands still in a low window: room to
    // scroll is made first.
    await browser.evaluate(`document.dispatchEvent(new WheelEvent('wheel')); document.getElementById('matrix').parentElement.scrollTop -= 120`);
    await settled(browser);
    const y0 = await scrollY();
    let q = await where("Tree desk 1");
    await browser.move(q);
    await browser.wheel(q, 48);
    await until("the wheel's scroll", async () => (await scrollY()) !== y0);
    // The press comes as soon as the scroll has ended (two looks 60 ms apart the same).
    await until("the scroll at its end", async () => {
      const a = await scrollY();
      await sleep(60);
      return a === (await scrollY());
    });
    const wheeled = (await scrollY()) - y0;
    q = await where("Tree desk 1");
    await browser.move(q);
    await browser.mouseDown(q);
    await browser.mouseUp(q);
    await sleep(700);
    // Taken, and on its way to an engine on a busy machine ("… …"): its route is waited for, or it
    // comes in the middle of the next step.
    await until("the route", async () => routes().length > 0 || !(await status()).endsWith("…"), 5000).catch(() => {});
    const [r0, said0] = [routes(), await status()];
    ok(same(r0, ["Tree desk: 1>1"]), `moved: a press right after the user's own wheel (${wheeled} px, on a page ${added} px longer) acts at once (${JSON.stringify(r0)}; "${said0}")`);
    for (const pr of [ca, cb]) for (const x of subscriptionsOf(pr.snapshot())) await pr.call("DeleteEndpoint", [x.id]);
    await until("no routes", () => routes().length === 0);
    // To the page's end, as a user would. The row aimed at stands well inside the window there,
    // whatever is above it: under the page's own head or the short header a press is on no crossing.
    const toTheEnd = async () => {
      for (let tries = 0; ; tries += 1) {
        await browser.evaluate(`(() => { document.dispatchEvent(new WheelEvent('wheel')); window.scrollTo(0, document.documentElement.scrollHeight); })()`);
        await sleep(1200);
        await settled(browser);
        const { y } = await where("Tree desk 2");
        if (y >= 240) return;
        if (tries === 3) throw new Error(`the row aimed at stands at ${y} px at the page's end`);
        await browser.evaluate(`(() => { const d = document.getElementById('e2e-below'); d.style.height = Math.max(48, parseFloat(d.style.height) - ${Math.ceil(260 - y)}) + 'px'; })()`);
      }
    };
    await toTheEnd();
    q = await where("Tree desk 2");
    await browser.move(q);
    const slid = await browser.evaluate(`(() => { ${HELPERS}; const c = __cell("Tree desk 2", ${JSON.stringify(outputColKey(keyA, 1))}); const y0 = c.getBoundingClientRect().top; const d = document.getElementById('e2e-below'); d.style.height = (parseFloat(d.style.height) - 24) + 'px'; return Math.round(c.getBoundingClientRect().top - y0); })()`);
    await browser.mouseDown(q);
    await browser.mouseUp(q);
    await sleep(1500);
    const [r, said] = [routes(), await status()];
    ok(slid !== 0, `moved: the page got shorter below the matrix and the browser slid the rows by ${slid} px with no draw`);
    // Aimed at Tree desk 2; the row that slid under the pointer is Tree desk 1.
    ok(r.length === 0 && said === MOVED, `moved: a press as the browser scrolled by itself makes no route and the page says so (${r.length ? `ANOTHER ROUTE ${JSON.stringify(r)}` : "[]"}; "${said}")`);
    for (const pr of [ca, cb]) for (const x of subscriptionsOf(pr.snapshot())) await pr.call("DeleteEndpoint", [x.id]);
    await until("no routes", () => routes().length === 0);
    await settled(browser);
    q = await where("Tree desk 2");
    await browser.move(q);
    await browser.mouseDown(q);
    await browser.mouseUp(q);
    await until("the route once at rest", () => same(routes(), ["Tree desk: 2>1"]));
    ok(true, "moved: the press after it, once the page is at rest, makes the route aimed at");

    // The window gets taller while the user's wheel turns (full screen or tiling by a key,
    // found by a9976ed888e1a06db): at the page's end the browser slides the rows by itself.
    // A scroll that comes with a change of the window's size is not the user's.
    for (const pr of [ca, cb]) for (const x of subscriptionsOf(pr.snapshot())) await pr.call("DeleteEndpoint", [x.id]);
    await until("no routes", () => routes().length === 0);
    await toTheEnd();
    q = await where("Tree desk 2");
    await browser.move(q);
    // A real wheel at the page's end (it scrolls nothing, and the page hears it), and the
    // window's size at once after it.
    await browser.wheel(q, 120);
    await browser.viewport(false, 1280, 1024);
    const now3 = await where("Tree desk 2");
    await browser.mouseDown(q);
    await browser.mouseUp(q);
    await sleep(1500);
    const [r3, said3] = [routes(), await status()];
    ok(Math.round(now3.y - q.y) !== 0, `moved: the window 24 px taller slid the rows by ${Math.round(now3.y - q.y)} px with no draw, right after a wheel`);
    ok(r3.length === 0 && said3 === MOVED, `moved: a press as the window's size changed right after a wheel makes no route and the page says so (${r3.length ? `ANOTHER ROUTE ${JSON.stringify(r3)}` : "[]"}; "${said3}")`);
    // The other order: the user's wheel scrolls the rows, and the window's size changes in
    // the same moment (now with nothing for the browser to scroll). Which of the two the
    // page sees first is the browser's affair; the press is held back either way.
    for (const pr of [ca, cb]) for (const x of subscriptionsOf(pr.snapshot())) await pr.call("DeleteEndpoint", [x.id]);
    await until("no routes", () => routes().length === 0);
    await sleep(1200);
    await settled(browser);
    for (let tries = 0; ; tries += 1) {
      q = await where("Tree desk 2");
      await browser.move(q);
      const w2 = browser.wheel(q, -48);
      const v2 = browser.viewport(false, 1280, 1048);
      await Promise.all([w2, v2]);
      const moved = until("the wheel's scroll, the other order", async () => Math.round((await where("Tree desk 2")).y - q.y) !== 0, 4000);
      if (await moved.catch((e) => (tries < 4 ? null : Promise.reject(e)))) break;
      // No row moved: a wheel that comes in the middle of the change can be lost, and then nothing
      // was tried. Once more, from the size and the place before.
      await browser.viewport(false, 1280, 1024);
      await toTheEnd();
    }
    const now4 = await where("Tree desk 2");
    await browser.mouseDown(q);
    await browser.mouseUp(q);
    await sleep(1500);
    const [r4, said4] = [routes(), await status()];
    ok(r4.length === 0 && (said4 === MOVED || said4 === said3), `moved: a press as a wheel scrolled the rows (${Math.round(now4.y - q.y)} px) and the window's size changed in the same moment makes no route (${r4.length ? `ANOTHER ROUTE ${JSON.stringify(r4)}` : "[]"}; "${said4}")`);
    for (const pr of [ca, cb]) for (const x of subscriptionsOf(pr.snapshot())) await pr.call("DeleteEndpoint", [x.id]);
    await until("no routes", () => routes().length === 0);
    await viewport(browser, false);
    await sleep(1200);
    await settled(browser);
    q = await where("Tree desk 2");
    await browser.move(q);
    await browser.mouseDown(q);
    await browser.mouseUp(q);
    await until("a route for the next step", () => same(routes(), ["Tree desk: 2>1"]));
    // Until the made route's marks are gone: their end is a draw, and a draw looks.
    await sleep(3500);

    // Left alone: with no pointer for 5 s the page stops looking ten times a second. What
    // moves then with no draw is seen when somebody comes back: at the press itself, for a
    // finger, which says nothing before it lands.
    const looking = () => browser.evaluate(`document.documentElement.dataset.looking === "1"`);
    ok(await looking(), "moved: the page looks ten times a second while the mouse is in the window");
    // WebDriver moves no pointer out of the window.
    if (!FIREFOX) {
      for (const pr of [ca, cb]) for (const x of subscriptionsOf(pr.snapshot())) await pr.call("DeleteEndpoint", [x.id]);
      await until("no routes", () => routes().length === 0);
      // At the page's top, where nothing scrolls by itself: what moves now has no event at all.
      await browser.evaluate(`(() => { document.dispatchEvent(new WheelEvent('wheel')); document.getElementById('matrix').parentElement.scrollTop = 0; window.scrollTo(0, 0); })()`);
      await sleep(1200);
      await settled(browser);
      await browser.move({ x: -20, y: -20 });
      await until("the page left alone", async () => !(await looking()), 9000);
      ok(true, "moved: with the mouse out of the window for 5 s the page stops looking");
      // A line above the matrix, 24 px, with no draw and no scroll; a tap at where the row
      // was, once the slide is on the screen and 150 ms more. The page's own draws go on
      // with nobody there (more than one a second), and a draw looks: if one fell between,
      // the page has seen the slide then, and a tap 800 ms or more after that would rightly
      // be taken (the row has stood there that long). So the three times are read on the
      // page's own clock: when the slide was on the screen, when the page dated it, when
      // the tap came. Tried until no draw falls between: then the page sees the slide only
      // at the tap, and refuses it.
      await browser.evaluate(`(() => {
        const t = (window.__slide = { drawn: null, dated: null, tap: null });
        new MutationObserver(() => { if (t.armed && t.dated === null && document.documentElement.dataset.settling === "1") t.dated = performance.now(); }).observe(document.documentElement, { attributes: true, attributeFilter: ["data-settling"] });
        document.addEventListener("pointerdown", () => { if (t.armed && t.tap === null) t.tap = performance.now(); }, true);
      })()`);
      let idle = null;
      for (let n = 1; n <= 8 && idle === null; n += 1) {
        await until("the page left alone", async () => !(await looking()) && !(await browser.evaluate(`document.documentElement.dataset.settling === "1"`)), 12000);
        q = await where("Tree desk 2");
        const slid2 = await browser.evaluate(`(() => { ${HELPERS}; const t = window.__slide; Object.assign(t, { drawn: null, dated: null, tap: null, armed: true }); const c = __cell("Tree desk 2", ${JSON.stringify(outputColKey(keyA, 1))}); const y0 = c.getBoundingClientRect().top; const d = document.createElement('div'); d.style.height = '24px'; document.querySelector('main').prepend(d); t.put = performance.now(); requestAnimationFrame(() => requestAnimationFrame(() => { t.drawn = performance.now(); })); return Math.round(c.getBoundingClientRect().top - y0); })()`);
        if (slid2 !== 24) throw new Error(`the rows slid by ${slid2} px, not 24`);
        await until("the slide on the screen", () => browser.evaluate(`window.__slide.drawn !== null`));
        await sleep(150);
        await browser.touchDown(q);
        await browser.touchUp();
        await sleep(1500);
        const t = await browser.evaluate(`(() => { const t = window.__slide; t.armed = false; return t; })()`);
        const [r2, said2] = [routes(), await status()];
        const ms = (x) => (x === null ? "never" : `${Math.round(x - t.put)} ms`);
        const times = `the slide was made at 0, on the screen by ${ms(t.drawn)}, dated by the page at ${ms(t.dated)}, the tap came at ${ms(t.tap)}`;
        if (t.dated === null || t.tap === null || t.drawn === null) throw new Error(`moved: a time is missing (${times})`);
        // Never dated before it was made, and seen at the tap at the latest.
        if (t.dated < t.put || t.dated > t.tap + 5) throw new Error(`moved: the page dated the slide at a time it cannot have (${times})`);
        const stood = t.tap - t.dated;
        const refused = r2.length === 0 && said2 === MOVED;
        const taken = r2.length === 1;
        if (stood < PRESS_SETTLE_MS ? !refused : !taken) throw new Error(`moved: the rows had stood ${Math.round(stood)} ms by the page's time and the tap was ${refused ? "refused" : taken ? "taken" : "neither"} (${times}; ${JSON.stringify(r2)}; "${said2}")`);
        if (t.dated >= t.tap - 5) idle = times;
        else console.log(`   (try ${n}: a draw saw the slide before the tap: ${times}; the tap was ${refused ? "refused" : `taken, ${JSON.stringify(r2)}`})`);
        if (taken) {
          for (const pr of [ca, cb]) for (const x of subscriptionsOf(pr.snapshot())) await pr.call("DeleteEndpoint", [x.id]);
          await until("no routes", () => routes().length === 0);
        }
      }
      ok(idle !== null, `moved: a tap after the rows slid while nobody was there, seen only at the tap, makes no route and the page says so (${idle})`);
      await settled(browser);
      q = await where("Tree desk 2");
      await browser.touchDown(q);
      await browser.touchUp();
      await until("the route by the second tap", () => same(routes(), ["Tree desk: 2>1"]));
      ok(true, "moved: the tap after it makes the route aimed at");
    }
  }

  // The controls the guard does not measure (the matrix's own headers): each kind is listed
  // here, and none of them may ever send a change to an engine. A new kind (a Take, a clear)
  // fails this until it is either measured or shown to change nothing.
  await fresh(false);
  await ca.call("AddEndpoint", [subscription("Tree desk", [[1, { Direction: 2, Index: 1 }]]), "Running"]);
  await until("a route to look at", () => same(routes(), ["Tree desk: 1>1"]));
  await settled(browser);
  const OPENERS = ["A.dev", "BUTTON.fold", "BUTTON.name"];
  const leftOut = () => browser.evaluate(`[...document.querySelectorAll('#matrix button:not(.x), #matrix a, #matrix select, #matrix input, #matrix textarea, #matrix summary')].map((n) => n.tagName + (n.classList[0] ? '.' + n.classList[0] : ''))`);
  const kindsOut = [...new Set(await leftOut())].sort();
  ok(same(kindsOut, OPENERS), `moved: the controls the guard leaves unmeasured are the matrix's openers only (${kindsOut.join(", ")})`);
  // What an engine is asked to keep: its name, its subscriptions and sends as made (not their state, which lives).
  const whole = () => JSON.stringify([ca, cb].map((p) => [p.snapshot().name, subscriptionsOf(p.snapshot()).map((x) => [x.id, x.name, x.map, x.label]), sendsOf(p.snapshot()).map((x) => [x.id, x.name, x.inputs, x.destination])]));
  const wholeWas = whole();
  const count = (await leftOut()).length;
  for (let i = 0; i < count; i++) {
    // Each of them pressed (a script's click, as a key's): whatever it opens is closed again.
    await browser.evaluate(`(() => { const n = [...document.querySelectorAll('#matrix button:not(.x), #matrix a, #matrix select, #matrix input, #matrix textarea, #matrix summary')][${i}]; if (n) n.click(); })()`);
    await sleep(150);
    await browser.evaluate(`(() => { for (const id of ['trace-close', 'sheet-close']) { const b = document.getElementById(id); if (b && b.offsetParent !== null) b.click(); } if (location.hash !== '' && location.hash !== '#') location.hash = ''; })()`);
    await sleep(150);
  }
  await sleep(1500);
  ok(whole() === wholeWas && same(routes(), ["Tree desk: 1>1"]), `moved: none of the ${count} unmeasured controls sent a change to an engine${whole() === wholeWas ? "" : `: ${wholeWas} became ${whole()}`}`);
  await browser.evaluate(`localStorage.clear()`).catch(() => {});

  // The device page: a send's switch slides under the pointer.
  await fresh(false);
  const sendId = (name) => sendsOf(ca.snapshot()).find((x) => x.name === name).id;
  const sw = (id) => `#device input[data-edit="send-on"][data-id="${id}"]`;
  const at = (sel) => browser.evaluate(`(() => { const n = document.querySelector(${JSON.stringify(sel)}); if (!n) return null; document.dispatchEvent(new WheelEvent('wheel')); n.scrollIntoView({ block: 'center' }); const r = n.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, on: n.checked }; })()`);
  await browser.evaluate(`document.querySelector('#matrix a.dev').click()`);
  const tree = sendId("Tree desk");
  const first = await until("the device page's switches", () => at(sw(tree)));
  await settled(browser);
  const before = sendsOf(ca.snapshot()).map((x) => JSON.stringify(x));
  const aimed = await at(sw(tree));
  await browser.move(aimed);
  await make("Aux");
  await until("Aux on the device page", () => at(sw(sendId("Aux"))));
  const then = await browser.evaluate(`(() => { const n = document.querySelector(${JSON.stringify(sw(tree))}); const r = n.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await browser.mouseDown(aimed);
  await browser.mouseUp(aimed);
  await sleep(1500);
  const after = sendsOf(ca.snapshot()).filter((x) => x.name !== "Aux").map((x) => JSON.stringify(x));
  const stayed = Math.abs(then.y - aimed.y) < 2 && Math.abs(then.x - aimed.x) < 2;
  const said = await status();
  if (stayed) ok(true, `moved: the device page's switch did not move when a send was added (${JSON.stringify(first)}): nothing to guard there`);
  else ok(same(before, after) && said === MOVED_PAGE, `moved: a switch that slid under the pointer on the device page is not switched (${JSON.stringify(after)}; "${said}")`);
  await browser.evaluate(`location.hash = ''`);
  ok(browser.errors.length === 0, `no script errors while the page moved${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  for (const p of [ca, cb]) p.close();
}

/** The part of the page loaded on demand, and the Dante output blocks (e2e-lines.mjs). */
const lines = (browser, scene) => scene(browser, { ok, until, startEngine, checker, freePort, firstSend, viewport, cellAt, settled, lockTo, pressOn, screenshot, PAGE, SHOTS, temp });

/** The lock: Edit, TAKE and Direct (e2e-take.mjs). */
const take = (browser, scene = takes) =>
  scene(browser, {
    ok, until, startEngine, checker, freePort, PAGE, SHOTS, glue, screenshot, viewport, cellAt, settled, pressOn, key, lockTo,
    temp, touch: Boolean(browser.touchDown),
    startSecond: () => (CHROME ? startChrome("second") : browser.second()),
  });

try {
  // E2E_SCENE=<name>[,<name>...]: these scenes alone, one after another in one browser (mockup
  // with SCREENSHOTS: its shots).
  if (process.env.E2E_SCENE) {
    const scenes = { main, bare: bareEngines, tree: signalTree, card: virtualCard, ondemand: (b) => lines(b, onDemand), danteout: (b) => lines(b, danteOut), dantesource: (b) => lines(b, danteSource), sdp: (b) => lines(b, descriptions), replace: (b) => lines(b, replaceComputer), networks: (b) => lines(b, joinNetworks), clearpictures: (b) => lines(b, clearPictures), moved: movedUnderThePointer, mockup: mockupScene, link: linkSign, asleep, unit: replacedUnit, home: homeComesLate, outputs: soundOutputs, latency: () => latency({ startEngine, checker, until, ok, pipewire, sleep, temp }), take, undo: (b) => take(b, undoes), sets: (b) => take(b, savedSets), ready: (b) => take(b, readyCheck), report: (b) => take(b, oneReport), updates: (b) => take(b, versionsKnown), words: (b) => take(b, otherLanguages), hands: (b) => take(b, hands), crossing: (b) => take(b, crossings), takepictures: (b) => take(b, takePictures) };
    current = await startBrowser();
    for (const name of process.env.E2E_SCENE.split(",")) {
      if (!scenes[name]) throw new Error(`no scene ${name}: ${Object.keys(scenes).join(", ")}`);
      current = (await played(scenes[name], current)) ?? current;
    }
    current.close();
    throw null;
  }
  const browser = (await played(main)) ?? current;
  await played(bareEngines, browser);
  await played(signalTree, browser);
  await played(function linesOnDemand(b) {
    return lines(b, onDemand);
  }, browser);
  if (ISOLATED) {
    await played(function danteOutput(b) {
      return lines(b, danteOut);
    }, browser);
    await played(function danteIn(b) {
      return lines(b, danteSource);
    }, browser);
    await played(function sdp(b) {
      return lines(b, descriptions);
    }, browser);
  }
  await played(virtualCard, browser);
  await played(mockupScene, browser);
  await played(movedUnderThePointer, browser);
  await played(homeComesLate, browser);
  await played(linkSign, browser);
  await played(asleep, browser);
  await played(replacedUnit, browser);
  await played(take, browser);
  await played(function sets(b) {
    return take(b, savedSets);
  }, browser);
  await played(function ready(b) {
    return take(b, readyCheck);
  }, browser);
  await played(function report(b) {
    return take(b, oneReport);
  }, browser);
  await played(function updates(b) {
    return take(b, versionsKnown);
  }, browser);
  await played(function words(b) {
    return take(b, otherLanguages);
  }, browser);
  await played(function undo(b) {
    return take(b, undoes);
  }, browser);
  await played(function hand(b) {
    return take(b, hands);
  }, browser);
  await played(function crossingsAtOnce(b) {
    return take(b, crossings);
  }, browser);
  if (ISOLATED) {
    await played(function aComputerReplaced(b) {
      return lines(b, replaceComputer);
    }, browser);
    await played(function twoNetworksJoined(b) {
      return lines(b, joinNetworks);
    }, browser);
  }
  browser.close();
} catch (e) {
  if (e !== null) failures += 1;
  if (e !== null) console.log(`FAIL ${e && e.message}`);
  if (e !== null && current) {
    try {
      console.log("--- the page as it was:");
      console.log(await current.evaluate("document.body.innerText"));
      if (current.errors.length) console.log(`--- script errors: ${current.errors.join("; ")}`);
    } catch {
      // the page is gone too
    }
  }
  for (const g of gone) console.log(`--- ${g}`);
} finally {
  for (const c of started) c.stoppedByTest = true;
  for (const c of started) if (c.exitCode === null) c.kill("SIGINT");
  await sleep(1500);
  for (const c of started) if (c.exitCode === null) c.kill("SIGKILL");
  rmSync(temp, { recursive: true, force: true });
}
console.log(failures === 0 ? "e2e: all passed" : `e2e: ${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
