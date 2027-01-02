// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore
// Its comments are in the source: page/page.mjs.
export const ROUTE_MODEL = "Anyway Route engine";
export const DEVICE_ROLE = "Anyway Device";
export const ENGINE_ROLE = "Anyway Engine";
export const STREAMS_ROLE = "Streams";
export const ROUTES_ROLE = "Anyway Routes";
export const IDENTIFY_ROLE = "Identify";
export const DEVICE_MANAGER = 1;
export const LEVEL_LISTS = Object.freeze({
  sends: "Meters/Send Levels",
  receives: "Meters/Receive Levels",
  inputs: "Meters/Input Levels",
  outputs: "Meters/Output Levels",
});
export const MAX_LEVEL_ENGINES = 16;
export const MATRIX_LEVELS = Object.freeze(["sends", "receives"]);
export const TRACE_LEVELS = Object.freeze(["sends", "receives", "inputs", "outputs"]);
export const BEAT_MS = 250;
export const BUSY_MS = 2000;
export const STOPPED_MS = 5000;
export const CHECKING_MS = [5000, 20_000];
export const FAILED_TELLS_MS = 10_000;
export class Attention {
  constructor(now, post = (f) => f()) {
    this.now = now;
    this.post = post;
    this.ms = 0;
    this.listened = 0;
    this.last = now();
    this.wokeAt = null;
  }
  beat() {
    const at = this.now();
    const gap = Math.max(0, at - this.last);
    this.last = at;
    const woke = gap > STOPPED_MS;
    if (woke) this.wokeAt = at;
    this.ms += Math.min(gap, BUSY_MS);
    const ms = this.ms;
    this.post(() => {
      this.listened = Math.max(this.listened, ms);
    });
    return woke;
  }
  get stopped() {
    return this.now() - this.last > STOPPED_MS;
  }
}
function postBehind() {
  if (typeof MessageChannel !== "function") return undefined;
  const { port1, port2 } = new MessageChannel();
  const waiting = [];
  port1.onmessage = () => waiting.shift()?.();
  port1.unref?.();
  return (f) => {
    waiting.push(f);
    port2.postMessage(0);
  };
}
export const GOODBYE_MS = 10_000;
export const GONE_KEPT = 64;
export const HALF_READS = 3;
export const KEEP_ALIVE_MS = 10000;
export const CLOCK_POLL_MS = 2000;
const CHECKS_MS = 4000;
export const EVENTS_SHOWN = 10;
export const MAX_PEERS = 64;
export const PAGE_MAX = 64;
export function byData(root, sel, data) {
  const want = Object.entries(data);
  for (const n of root.querySelectorAll(sel)) if (want.every(([k, v]) => n.dataset[k] === v)) return n;
  return null;
}
export const NO_AID = "0".repeat(32);
export const CAPS = Object.freeze({ danteFound: 16, settablePorts: 17 });
export const MAX_SETTABLE_PORTS = 64;
export const portsSettable = (peer) =>
  Boolean(peer && peer.deviceInfo) && ((Number(peer.deviceInfo.caps) >>> CAPS.settablePorts) & 1) === 1;
export function productFacts(answers, host) {
  for (const line of answers.flatMap((t) => t.split("\n"))) {
    const [maker, model, version, at = ""] = line.split("\t");
    if (at.split(" ").includes(host)) return [["Maker", maker], ["Model", model], ["Firmware", version]].filter((f) => f[1]).map(([label, value]) => ({ label, value }));
  }
  return [];
}
export const isDanteFound = (f) => Boolean(f) && ((Number(f.caps) >>> CAPS.danteFound) & 1) === 1;
export const DANTE_ONLY = "To hear it here, turn on AES67 and create a multicast flow in Dante Controller";
export const DANTE_ONLY_SHORT = "no AES67 flow";
export function lateRemedy(reason, now) {
  const m = /\bchoose (\d+) ms\b/.exec(String(reason ?? ""));
  const ms = m ? Number(m[1]) : null;
  return ms !== null && ms !== Number(now) ? ms : null;
}
export function danteClockIdentity(aid) {
  return core.danteClockIdentity(String(aid ?? ""));
}
const SOURCE_KINDS = Object.freeze({
  0: "the device",
  1: "local",
  2: "anonymous",
  3: "a paired controller",
  4: "a site member",
  5: "an engine",
  6: "a token",
  255: "other",
});
const VIA_NMOS = 5;
export function sourceText(source) {
  if (!source) return "";
  if (typeof source === "string") return source;
  if (source.name) return source.name;
  const peer = source.peer || "";
  if (source.via === VIA_NMOS && !peer) return "NMOS, scheduled";
  const what = source.via === VIA_NMOS ? "NMOS" : (SOURCE_KINDS[source.kind] ?? `source ${source.kind}`);
  const host = peer.replace(/:[^:]*$/, "").replace(/^\[|\]$/g, "");
  return host ? `${what} ${host}` : what;
}
export const KNOWN = Object.freeze({
  leaderIdentity: 1,
  leaderQuality: 2,
  ownIdentity: 4,
  ownDataset: 8,
  offset: 16,
  jitter: 32,
  steadiness: 64,
  timestamping: 128,
});
export const HISTORY_SHOWN = 20;
export const CLOCK_POINTS = 300;
const u16Bytes = (n) => Uint8Array.of(n >> 8, n & 0xff);
export function pageParams(start, count = PAGE_MAX) {
  return Uint8Array.of(start >>> 24, (start >>> 16) & 0xff, (start >>> 8) & 0xff, start & 0xff, count >> 8, count & 0xff);
}
export const DEVICE = Object.freeze({
  deviceInfo: { name: "GetDeviceInfo", method: 1, propertyName: "DeviceInfo", property: "3.1" },
  states: { name: "GetStates", method: 2, propertyName: "States", property: "3.2" },
  sendStates: {
    name: "GetSendStates",
    method: 3,
    propertyName: "SendStates",
    property: "3.3",
  },
  deviceStates: {
    name: "GetDeviceStates",
    method: 4,
    propertyName: "DeviceStates",
    property: "3.4",
  },
  clock: { name: "GetClock", method: 6, propertyName: "Clock", property: "3.5" },
  history: { name: "GetHistory", method: 8, property: "", params: u16Bytes(HISTORY_SHOWN) },
  access: { name: "GetMyAccess", method: 9, property: "" },
  latencies: { name: "GetLatencies", method: 10, property: "", onDemand: true },
});
export const BLOCKS_PAGE = 8;
export const ENGINE = Object.freeze({
  streamsSeen: {
    name: "GetStreamsSeen",
    method: 1,
    propertyName: "StreamsSeen",
    property: "3.1",
    paged: true,
  },
  devicesFound: {
    name: "GetDevicesFound",
    method: 2,
    propertyName: "DevicesFound",
    property: "3.2",
    paged: true,
  },
  webUrl: { name: "GetWebURL", method: 3, propertyName: "WebURL", property: "3.3" },
  alerts: { name: "GetAlerts", method: 4, propertyName: "Alerts", property: "3.4" },
  health: { name: "GetHealth", method: 5, propertyName: "Health", property: "3.5" },
  clockHistory: {
    name: "GetClockHistory",
    method: 6,
    property: "",
    onDemand: true,
    params: u16Bytes(CLOCK_POINTS),
  },
  events: { name: "GetEvents", method: 7, property: "", paged: true, pageSize: EVENTS_SHOWN, pages: 1 },
  acknowledgedAlerts: {
    name: "GetAcknowledgedAlerts",
    method: 9,
    propertyName: "AcknowledgedAlerts",
    property: "3.6",
  },
  eventsCleared: { name: "GetEventsCleared", method: 11, propertyName: "EventsCleared", property: "3.7" },
  outputGroups: { name: "GetOutputGroups", method: 17, propertyName: "OutputGroups", property: "3.11" },
  danteBlocks: { name: "GetDanteBlocks", method: 29, propertyName: "DanteBlocks", property: "3.13", parts: "blocks", pageSize: BLOCKS_PAGE, generation: true },
  metricsUrl: { name: "GetMetricsURL", method: 12, propertyName: "MetricsURL", property: "3.8" },
});
export const ENGINE_CALLS = Object.freeze({
  acknowledgeAlert: { name: "AcknowledgeAlert", method: 8 },
  clearEvents: { name: "ClearEvents", method: 10 },
  moveSpeakers: { name: "MoveSpeakers", method: 18 },
  removeDanteBlock: { name: "RemoveDanteLine", method: 21 },
  setDanteRoute: { name: "SetDanteRoute", method: 22, inputs: 3 },
  setDanteChain: { name: "SetDanteChain", method: 25 },
  addDanteBlock: { name: "AddDanteBlock", method: 30 },
  renameDanteBlock: { name: "RenameDanteBlock", method: 31 },
  setDanteLabel: { name: "SetDanteLabel", method: 32 },
  setDanteBlockDelay: { name: "SetDanteBlockDelay", method: 33 },
  setDanteBlockHome: { name: "SetDanteBlockHome", method: 34 },
  takeOverDanteBlocks: { name: "TakeOverDanteBlocks", method: 35 },
  setDanteBlockOrder: { name: "SetDanteBlockOrder", method: 37 },
  rebalanceDanteBlocks: { name: "RebalanceDanteBlocks", method: 38 },
});
export function stringBytes(text) {
  const utf8 = ENCODER.encode(text);
  const count = Array.from(text).length;
  const out = new Uint8Array(2 + utf8.length);
  out[0] = count >> 8;
  out[1] = count & 0xff;
  out.set(utf8, 2);
  return out;
}
export function inputBytes(...parts) {
  const all = parts.map(([kind, v]) => {
    if (kind === "s") return stringBytes(v);
    if (kind === "b") return Uint8Array.of(Number(v));
    if (kind === "A" || kind === "B") return Uint8Array.from([...inputBytes(["h", v.length]), ...(kind === "A" ? inputBytes(...v.map((x) => ["a", x])) : v)]);
    if (kind === "a") return Uint8Array.from({ length: 16 }, (_, i) => parseInt(v.slice(2 * i, 2 * i + 2), 16));
    const n = new Uint8Array(kind === "Q" ? 8 : 2);
    if (kind === "Q") new DataView(n.buffer).setBigUint64(0, BigInt(v));
    else new DataView(n.buffer).setUint16(0, v);
    return n;
  });
  const out = new Uint8Array(all.reduce((n, b) => n + b.length, 0));
  let at = 0;
  for (const b of all) {
    out.set(b, at);
    at += b.length;
  }
  return out;
}
export const takeOfSet = (number, id) => Uint8Array.from([...inputBytes(["b", 1]), ...number, ...inputBytes(["a", id], ["s", ""], ["h", 0])]);
const APART = "in calls of its own";
export const takeUnheard = (bytes) => bytes[1] === 0 && takeResults(bytes).includes(4) && takeResults(bytes).every((r) => r === 0 || r === 1 || r === 4);
const takeResults = (bytes) => Array.from({ length: (bytes[18] << 8) | bytes[19] }, (_, i) => bytes[20 + 4 * i + 2]);
export function takeAnswer(bytes) {
  const results = takeResults(bytes);
  return { applied: bytes[1] !== 0, since: results.filter((r) => r === 2).length, not: results.filter((r) => r > 2).length };
}
export function acknowledgeParams(seq, text) {
  const n = new Uint8Array(8);
  new DataView(n.buffer).setBigUint64(0, BigInt(seq));
  const t = stringBytes(text);
  const out = new Uint8Array(8 + t.length);
  out.set(n, 0);
  out.set(t, 8);
  return out;
}
function unsupportedOf(p, key) {
  const u = p.unsupported;
  return u instanceof Set ? u.has(key) : Array.isArray(u) && u.includes(key);
}
export function engineKeepsAlerts(p) {
  return Boolean(p) && Array.isArray(p.acknowledgedAlerts) && !unsupportedOf(p, "acknowledgedAlerts");
}
export function engineKeepsEvents(p) {
  return Boolean(p) && Boolean(p.eventsCleared) && !unsupportedOf(p, "eventsCleared");
}
export function decodeAnswer(bytes, key, page = false) {
  const t = core.readAnswer(bytes ?? [], key, page);
  if (!t) throw new Error("the answer cannot be read");
  return JSON.parse(t, t[0] === " " ? (_, v) => (v === null ? NaN : v) : undefined);
}
export function decodePropertyChanged(data, table) {
  if (!(data?.length > 3)) throw new Error("no property");
  const id = `${(data[0] << 8) | data[1]}.${(data[2] << 8) | data[3]}`;
  for (const [key, m] of Object.entries(table)) {
    if (m.property === id) return { id, key, value: decodeAnswer(data.slice(4), m.paged || m.generation ? "generation" : key) };
  }
  return { id, key: null, value: null };
}
export const COUNTER_IDS = Object.freeze({ lost: 1, late: 2, gaps: 3, resyncs: 4 });
export function readCounterSet(id, set) {
  const out = { id, lost: 0, late: 0, gaps: 0, resyncs: 0 };
  const counters = set && Array.isArray(set.Counters) ? set.Counters : [];
  for (const [key, cid] of Object.entries(COUNTER_IDS)) {
    const c = counters.find((x) => x && x.ID === cid);
    const v = c ? Number(c.Value) : 0;
    out[key] = Number.isFinite(v) ? v : 0;
  }
  return out;
}
const ENCODER = new TextEncoder();
export function streamAdaptation(name, sdp = "") {
  return Array.from(ENCODER.encode(`anyway-route-stream 1\nname: ${name}\n${sdp && `\n${sdp}`}`));
}
export function parseAdaptation(bytes) {
  let data;
  try {
    data = Uint8Array.from(bytes ?? []);
  } catch {
    return null;
  }
  return JSON.parse(core.parseAdaptation(data));
}
export const TONGUES = Object.freeze({ en: "English", "en-x-pirate": "Pirate" });
export function tongueOf(chosen, asked = []) {
  if (Object.hasOwn(TONGUES, chosen ?? "")) return chosen;
  const all = Object.keys(TONGUES);
  for (const tag of asked.map((t) => String(t).toLowerCase())) {
    const has = all.find((t) => t.toLowerCase() === tag) ?? all.find((t) => !t.includes("-x-") && t.split("-")[0] === tag.split("-")[0]);
    if (has) return has;
  }
  return "en";
}
let tongue = "en";
export function timeIn(ms, how, day = false, language = tongue, asked = globalThis.navigator?.languages ?? []) {
  const english = language.startsWith("en");
  const tags = english ? [] : [...asked.filter((t) => t.split("-")[0] === language.split("-")[0]), language];
  return new Date(ms).toLocaleString(tags, english && day ? { ...how, hour12: false } : how);
}
export const minuteIn = (ms) => timeIn(ms, { hour: "2-digit", minute: "2-digit" }, true);
export const dayIn = (ms) => timeIn(ms, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }, true);
export function formatHeard(ms) {
  if (typeof ms !== "number" || ms <= 0) return "never";
  return timeIn(ms, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}
const SCHEDULED = /^(NMOS: (?:a|the) (?:channel map for|change of) (?:[a-z0-9, -]|"(?:[^"\\]|\\.)*")*?scheduled (?:for|at) )(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ)/;
export function localTimes(line, now = Date.now()) {
  return line.replace(SCHEDULED, (all, before, iso) => {
    const at = new Date(iso);
    if (Number.isNaN(at.getTime())) return all;
    const today = at.toDateString() === new Date(now).toDateString();
    return before + (today ? formatHeard(at.getTime()) : `${timeIn(at.getTime(), { year: "numeric", month: "numeric", day: "numeric" })} ${formatHeard(at.getTime())}`);
  });
}
export const CLOCK_ROLE = Object.freeze({ primary: 1, backup: 2, auto: 250 });
export function clockRole(clock) {
  const p = clock && clock.settings ? clock.settings.priority1 : null;
  return p === CLOCK_ROLE.primary ? "primary" : p === CLOCK_ROLE.backup ? "backup" : "auto";
}
export const trustedLeaders = Object.freeze({
  read(text) {
    try {
      const v = JSON.parse(text ?? "[]");
      return new Set(Array.isArray(v) ? v.filter((x) => typeof x === "string" && /^[0-9A-F]{2}(-[0-9A-F]{2}){7}$/.test(x)) : []);
    } catch {
      return new Set();
    }
  },
});
export function memberMissing(error) {
  return /answered (BadMethod|NotImplemented)\b/.test(String(error ?? ""));
}
export function notReported(peers, key) {
  return peers
    .filter((p) => p.reachable && unsupportedOf(p, key))
    .map(engineName)
    .sort(nameOrder);
}
export function listNote(count, missing, empty, what) {
  if (!missing.length) return count ? "" : empty;
  const who = missing.join(", ");
  return `${what} not reported by ${who}.`;
}
export const GRADES = Object.freeze({
  0: { grade: "off", words: "Off" },
  1: { grade: "ok", words: "OK" },
  2: { grade: "warn", words: "WARN" },
  3: { grade: "fail", words: "FAIL" },
});
export function linkHealth(peer) {
  if (!peer.reachable || !peer.health || !Array.isArray(peer.health.links)) return [];
  const states = new Map((peer.states ?? []).map((s) => [s.id, s]));
  const out = [];
  for (const h of peer.health.links) {
    const state = states.get(h.id);
    if (!state || state.fine === 0) continue;
    const g = GRADES[h.grade] ?? GRADES[0];
    const parts = [];
    if (h.lost) parts.push(`${plural(h.lost, "packet", "packets")} lost`);
    if (h.late) parts.push(`${h.late} late`);
    if (h.resyncs) parts.push(plural(h.resyncs, "resync", "resyncs"));
    if (h.missingSeconds) parts.push(`missing ${h.missingSeconds} s`);
    let detail = parts.length ? `${parts.join(", ")} in the last minute` : "nothing lost in the last minute";
    if (h.known & 1) detail += `; headroom ${h.headroomMs.toFixed(1)} ms`;
    if (h.grade === 0) detail = "not graded yet";
    out.push({ key: `${peer.key}#${h.id}`, id: h.id, name: displayName(state.name), ...g, detail });
  }
  return out;
}
export function eventList(peers, count = EVENTS_SHOWN, cutoffs = {}) {
  const out = [];
  for (const p of peers) {
    if (!p.reachable || !Array.isArray(p.events)) continue;
    const cut = engineKeepsEvents(p)
      ? p.eventsCleared.seq
        ? { seq: Number(p.eventsCleared.seq), time: p.eventsCleared.time }
        : null
      : cutoffs
        ? cutoffs[engineId(p)]
        : null;
    for (const e of p.events) {
      const t = Number(e.time) || 0;
      if (cut && t > 0 && (Number(e.seq) || 0) <= cut.seq && t <= cut.time) continue;
      out.push({
        key: `${p.key}#${e.seq}`,
        engine: engineName(p),
        time: Number(e.time) || 0,
        source: sourceText(e.source),
        text: e.text,
      });
    }
  }
  out.sort((a, b) => b.time - a.time);
  return out.slice(0, count);
}
const isOutput = (port) => port && port.Direction === 2;
export const toOutput = (ch, index) => [ch, { Direction: 2, Index: index }];
export const fromInput = (k, index) => [k, { Direction: 1, Index: index }];
export const SEND_MAX_CHANNELS = 8;
export function mapKey(map) {
  return core.mapKey(JSON.stringify(Array.isArray(map) ? map : []));
}
export function portsOf(peer) {
  return JSON.parse(core.portsOf(asCore(peer)));
}
export function subscriptionsOf(peer) {
  const states = new Map((peer.states ?? []).map((s) => [s.id, s]));
  const statuses = new Map(Array.isArray(peer.statuses) ? peer.statuses : []);
  const rises = peer.rises instanceof Map ? peer.rises : new Map();
  return JSON.parse(core.subscriptionsOf(asCore(peer))).map((s) => ({
    ...s,
    state: states.get(s.id) ?? null,
    status: statuses.get(s.id) ?? null,
    rise: rises.get(s.id) ?? null,
  }));
}
export function listenSends(peer) {
  return (peer?.streamsSeen ?? [])
    .filter((s) => s.own && s.origin && s.sessionId !== undefined)
    .map((s) => ({ name: s.name, path: `/listen/${s.origin}/${String(s.sessionId)}` }))
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
}
function drawIdentify(peer) {
  const was = document.getElementById("identify");
  if (!peer?.identifying) return was?.remove();
  if (was) return;
  const p = document.createElement("p");
  p.id = "identify";
  p.setAttribute("role", "status");
  p.textContent = peer.identity?.name ?? "";
  document.body.append(p);
}
function drawListen(peer) {
  const box = document.getElementById("listen");
  const list = document.getElementById("listen-sends");
  const audio = document.getElementById("listen-audio");
  const said = document.getElementById("listen-said");
  if (!box || !list || !audio) return;
  const sends = listenSends(peer);
  box.hidden = sends.length === 0;
  const sig = JSON.stringify(sends);
  if (list.dataset.sig === sig) return;
  list.dataset.sig = sig;
  const stop = () => {
    audio.pause();
    audio.removeAttribute("src");
    audio.load();
    for (const b of list.querySelectorAll("button")) b.setAttribute("aria-pressed", "false");
    said.textContent = "";
  };
  if (!audio.dataset.wired) {
    audio.dataset.wired = "1";
    audio.addEventListener("error", () => {
      if (!audio.getAttribute("src")) return;
      stop();
      said.textContent = "Not heard: another page listens, or the send is gone.";
    });
    audio.addEventListener("playing", () => (said.textContent = ""));
  }
  if (audio.getAttribute("src") && !sends.some((s) => s.path === audio.getAttribute("src"))) stop();
  list.replaceChildren(
    ...sends.map((s) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "text";
      b.textContent = s.name;
      b.setAttribute("aria-pressed", String(audio.getAttribute("src") === s.path));
      b.addEventListener("click", () => {
        const on = audio.getAttribute("src") === s.path;
        stop();
        if (on) return;
        audio.src = s.path;
        b.setAttribute("aria-pressed", "true");
        audio.play().catch(() => (said.textContent = "Press again to play."));
      });
      return b;
    }),
  );
}
export function sendsOf(peer) {
  return JSON.parse(core.sendsOf(asCore(peer)));
}
export function counterRises(before, after, ms) {
  const list = (x) => JSON.stringify(Array.isArray(x) ? x : []);
  return new Map(JSON.parse(core.counterRises(list(before), list(after), ms)));
}
export function linkSummary(devices, utcOffsetMin = -new Date().getTimezoneOffset()) {
  return JSON.parse(core.linkSummary(JSON.stringify(devices), utcOffsetMin));
}
export function linkDevices(peers, homeKey, names, seen, now, listened = now) {
  const list = peers.filter((p) => p.isAnyway !== false);
  const keys = new Set(list.map((p) => p.key));
  for (const k of seen.keys()) if (!keys.has(k)) seen.delete(k);
  return list.map((p) => {
    const live = p.link.state === "live";
    const s = seen.get(p.key) ?? { live: false, since: null, asked: listened };
    if (live) Object.assign(s, { live: true, since: null });
    else if (s.live && s.since === null) s.since = now;
    seen.set(p.key, s);
    const own = (p.identity && p.identity.name) || p.foundName;
    const name = names.get(p.key) ?? (isBlank(own) ? p.key.replace(/^wss?:\/\//, "").replace(/\/$/, "") : own);
    const quiet = Math.max(0, Math.round(p.quietMs ?? 0));
    const waited = live ? quiet : s.live ? 0 : Math.max(0, Math.round(listened - s.asked));
    return { name, state: live ? "live" : s.live ? "lost" : "connecting", since_ms: live ? now - quiet : s.since, waited_ms: waited, connected: p.key === homeKey, model: p.identity?.model, version: p.identity?.version };
  });
}
export function windowRises(reads) {
  return new Map(JSON.parse(core.windowRises(JSON.stringify(reads))));
}
function heardSaid({ kind, words, reason, heardMs }) {
  return { kind, words, reason: heardMs ? `${reason}; last heard ${formatHeard(heardMs)}` : reason };
}
const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
export function sourceKey(name, destination) {
  return `${name}\u0000${destination}`;
}
const SEP = "\u0001";
export const streamRowKey = (name, destination, ch) => `s${SEP}${sourceKey(name, destination)}${SEP}${ch}`;
export const outputColKey = (engine, index) => `o${SEP}${engine}${SEP}${index}`;
export const NONE = "—";
export function shown(value) {
  return typeof value === "string" && value.startsWith("unknown") ? NONE : value;
}
export class ListCache {
  constructor() {
    this.core = new core.Lists();
    this.held = new Map();
  }
  holds(p) {
    const was = this.held.get(p.key);
    return Boolean(was) && was[0] === p.streamsSeen && was[1] === p.devicesFound;
  }
  give(p) {
    this.held.set(p.key, [p.streamsSeen, p.devicesFound]);
    this.core.set(JSON.stringify({ id: p.key, streamsSeen: p.streamsSeen ?? undefined, devicesFound: p.devicesFound ?? undefined }));
  }
  light(peers, later = null) {
    const wait = [];
    for (const p of peers) {
      if (this.holds(p)) continue;
      if (later && this.held.has(p.key) && p.reachable) wait.push(p);
      else this.give(p);
    }
    if (wait.length) later(wait);
    if (this.held.size > peers.length) {
      const keys = peers.map((p) => p.key);
      for (const k of [...this.held.keys()]) if (!keys.includes(k)) this.held.delete(k);
      this.core.keep(JSON.stringify(keys));
    }
    return peers.map((p) => {
      const s = peerSnapshot(p);
      delete s.streamsSeen;
      delete s.devicesFound;
      return s;
    });
  }
}
export function buildView(
  peers,
  { eventCutoffs = {}, knownLeaders = new Set(), now = 0, alarmsSeen = new Map(), settleMs = 0, byLocation = true, splitKind = true, home = null, lists = null, later = null } = {},
) {
  const list = Array.isArray(peers) ? peers : [];
  const engines = list.filter((p) => p.isAnyway === true);
  engines.sort((a, b) => nameOrder(engineName(a), engineName(b)) || nameOrder(a.key, b.key));
  const options = JSON.stringify({ byLocation, splitKind, home });
  const routeView = lists ? core.RouteView.withLists(JSON.stringify(lists.light(list, later)), options, lists.core) : new core.RouteView(JSON.stringify(list.map(peerSnapshot)), options);
  const m = JSON.parse(routeView.matrix());
  const peerOf = new Map(engines.map((p) => [p.key, p]));
  const sends = m.sends
    .flatMap((l) => l.devices)
    .map((d) => ({
      key: d.key,
      name: d.name,
      kind: d.kind,
      dante: d.dante,
      place: d.place,
      located: d.located,
      ready: d.ready,
      note: d.note,
      noteTitle: d.noteTitle,
      groups: d.groups.map((g) => ({
        key: g.key,
        kind: "stream",
        name: g.name,
        destination: g.destination,
        detail: g.detail,
        title: g.title,
        missing: g.missing,
        shared: g.shared,
        sending: g.sending,
        channels: g.channels.map((c) => ({ key: c.key, n: c.n, label: c.label, input: c.input, row: { kind: "stream", name: c.name, channel: c.n, destination: g.destination, shared: g.shared } })),
      })),
    }));
  const receives = m.receives
    .flatMap((l) => l.devices)
    .map((d) => {
      const p = peerOf.get(d.key);
      const dante = !p && d.blocks[0]?.kind === "danteOut";
      const its = dante ? peerOf.get(d.blocks[0].channels[0].target.device) : p;
      return {
        key: d.key,
        dante,
        uid: dante ? d.key.slice(-32) : "",
        name: d.name,
        place: d.place,
        located: d.located,
        served: Boolean(p && p.served),
        reachable: d.reachable,
        ready: d.ready,
        pending: (its && its.pending) ?? "",
        error: (p && p.error) ?? "",
        orphans: d.orphans,
        notes: d.notes,
        links: p ? linkHealth(p) : [],
        inputs: d.inputs,
        blocks: d.blocks.map((b) => ({
          key: b.key,
          kind: b.kind,
          name: b.name,
          words: b.words,
          gone: b.gone,
          channels: b.channels.map((c) => ({ key: c.key, n: c.n, label: c.label, short: c.short, col: { kind: "output", engine: c.target.device, index: c.target.index } })),
        })),
      };
    });
  const locationsOf = (list) => list.map((l) => ({ key: l.key, name: l.name, devices: l.devices.map((d) => d.key) }));
  const routes = new Map(Object.entries(m.routes).map(([row, cols]) => [row, new Map(Object.entries(cols).map(([col, st]) => [col, heardSaid(st)]))]));
  const clockOptions = JSON.stringify({ known: [...knownLeaders], seen: [...alarmsSeen], now, settleMs });
  const answer = JSON.parse(routeView.clocks(clockOptions));
  const tab = Array.isArray(answer.items) ? answer : { items: [], leadersNow: [], seen: null, followedBy: [] };
  if (tab.seen) {
    alarmsSeen.clear();
    for (const [id, t] of tab.seen) alarmsSeen.set(id, t);
  }
  const others = list
    .filter((p) => p.isAnyway === false)
    .map((p) => ({ key: p.key, name: (p.identity && (p.identity.name || p.identity.model)) || p.key }));
  const listed = JSON.parse(routeView.alerts(clockOptions));
  const alerts = Array.isArray(listed) ? listed : [];
  const events = eventList(engines, EVENTS_SHOWN, eventCutoffs);
  return {
    sends,
    receives,
    sendLocations: locationsOf(m.sends),
    receiveLocations: locationsOf(m.receives),
    byLocation: m.byLocation,
    routes,
    routesRead: m.routes,
    core: routeView,
    clocks: tab.items,
    leadersNow: tab.leadersNow,
    followedBy: new Map(tab.followedBy),
    others,
    alerts,
    events,
    alertsNote: listNote(alerts.length, notReported(engines, "alerts"), NONE, "Alerts"),
    eventsNote: listNote(events.length, notReported(engines, "events"), NONE, "Events"),
  };
}
function engineName(p) {
  const name = p.identity && p.identity.name;
  return (!isBlank(name) && name) || (!isBlank(p.foundName) && p.foundName) || p.key;
}
export function addressHost(address) {
  return core.addressHost(String(address ?? ""));
}
export function foundDevices(list, engines) {
  const all = (x) => JSON.stringify((Array.isArray(x) ? x : []).map(peerSnapshot));
  return JSON.parse(core.foundDevices(all(list), all(engines)));
}
export function newSubscription(name, map, setId = 0, { label = "", adaptation = null } = {}) {
  return JSON.parse(core.newSubscription(String(name ?? ""), JSON.stringify(map), setId, label, JSON.stringify(adaptation ? Array.from(adaptation) : null)));
}
export function freeSetId(peer) {
  return JSON.parse(core.freeSetId(asCore(peer)));
}
export function nameProblem(name) {
  return core.nameProblem(typeof name === "string" ? name : "");
}
const NOT_READ = "this engine has not been read yet; try again in a moment";
const NOT_SENT = "no answer: nothing was sent";
const PLACE_TAKEN = 53;
const AWAY_MS = 30000;
const STALE = "this engine's state is being read again; try again in a moment";
export function routePlan(peer, { name, destination, shared, channel, output }, on) {
  return JSON.parse(core.routePlan(asCore(peer), String(name ?? ""), destination ?? "", Boolean(shared), u16(channel), u16(output), Boolean(on)));
}
export function pastePlan(peer, text) {
  return JSON.parse(core.pastePlan(asCore(peer), String(text ?? "").slice(0, 8192)));
}
export function pickPlan(peer, sendId, k, input) {
  return JSON.parse(core.pickPlan(asCore(peer), Number.isInteger(sendId) && sendId >= 0 ? sendId : 0, u16(k), u16(input)));
}
export function orphanIds(peer) {
  return JSON.parse(core.orphanIds(asCore(peer)));
}
export function parseAddress(text) {
  const m = /^\s*(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3}):(\d{1,5})\s*$/.exec(String(text ?? ""));
  if (!m) return null;
  const parts = m.slice(1, 5).map(Number);
  const port = Number(m[5]);
  if (parts.some((x) => x > 255) || port < 1 || port > 65535 || parts[0] === 0) return null;
  return { group: parts.join("."), port };
}
export function secondPathAdaptation(first, name, group, port) {
  let sdp = "";
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(first ?? []));
    const at = text.search(/\r?\n\r?\n/);
    if (at >= 0) sdp = text.slice(at).replace(/^\r?\n\r?\n/, "");
  } catch {
    sdp = "";
  }
  if (sdp && /^m=audio /m.test(sdp)) {
    let moved = false;
    sdp = sdp
      .split(/\r?\n/)
      .map((line) => {
        if (/^c=IN IP4 /.test(line)) return line.replace(/^c=IN IP4 [0-9.]+/, `c=IN IP4 ${group}`);
        if (!moved && /^m=audio \d+/.test(line)) {
          moved = true;
          return line.replace(/^m=audio \d+/, `m=audio ${port}`);
        }
        if (/^a=source-filter:/.test(line)) return line.replace(/ IN IP4 [0-9.]+ /, ` IN IP4 ${group} `);
        return line;
      })
      .join("\r\n");
  } else {
    sdp = [
      "v=0",
      `o=- 0 0 IN IP4 ${group}`,
      `s=${name}`,
      `c=IN IP4 ${group}/32`,
      "t=0 0",
      `m=audio ${port} RTP/AVP 96`,
      "a=rtpmap:96 L24/48000/2",
      "",
    ].join("\r\n");
  }
  return Array.from(ENCODER.encode(`anyway-route-stream 1\nname: ${name}\n\n${sdp}`));
}
export function secondPathPlan(peer, id, address) {
  const at = parseAddress(address);
  if (!at) return { error: "give the second path's address as a.b.c.d:port" };
  if (!Array.isArray(peer.endpoints)) return { error: NOT_READ };
  if (peer.endpointsStale) return { error: STALE };
  const s = subscriptionsOf(peer).find((x) => x.id === id);
  if (!s) return { error: "that subscription is gone" };
  if (s.second) return { error: "it has a second path already: remove it first" };
  if (s.destination && s.destination === `${at.group}:${at.port}`) return { error: "that is the first path's address" };
  const path = (setId) => ({
    ...newSubscription(s.name, [], setId, { adaptation: secondPathAdaptation(s.adaptation, s.name, at.group, at.port) }),
  });
  if (s.setId) return { ops: [{ method: "AddEndpoint", args: [path(s.setId), "Running"] }], remake: false };
  const setId = freeSetId(peer);
  if (!setId) return { error: "this engine has no redundant set free" };
  const have = new Set(portsOf(peer).outputs.map((o) => o.index));
  if (s.map.some(([, p]) => isOutput(p) && !have.has(p.Index))) {
    return { error: "a route of it is on an output the card no longer has, which would be lost: give the output back first" };
  }
  const again = newSubscription(s.name, s.map, setId, { label: s.label, adaptation: s.adaptation.length ? s.adaptation : null });
  return {
    ops: [
      { method: "AddEndpoint", args: [again, s.on ? "Running" : "NotReady"] },
      { method: "AddEndpoint", args: [path(setId), "Running"] },
      { method: "DeleteEndpoint", args: [s.id] },
    ],
    remake: true,
  };
}
export function removePathPlan(peer, id) {
  if (!Array.isArray(peer.endpoints)) return { error: NOT_READ };
  if (peer.endpointsStale) return { error: STALE };
  const s = subscriptionsOf(peer).find((x) => x.id === id);
  if (!s) return { error: "that subscription is gone" };
  if (!s.second) return { error: "it has no second path" };
  return { ops: [{ method: "DeleteEndpoint", args: [s.second.id] }] };
}
export function orphanPlan(peer, ids) {
  if (!Array.isArray(peer.endpoints)) return { error: NOT_READ };
  if (peer.endpointsStale) return { error: STALE };
  const still = orphanIds(peer).filter((id) => ids.includes(id));
  if (still.length === 0) return { error: "none of them plays on no output any more" };
  return { ops: still.map((id) => ({ method: "DeleteEndpoint", args: [id] })) };
}
const entryKey = ([ch, p]) => `${ch} ${p.Direction} ${p.Index}`;
export function joinedOps(ops, endpoints, random = Math.random) {
  const used = new Set(endpoints.map((e) => e.RedundantSetID));
  const drawn = new Map();
  const less = (a, b) => {
    const has = new Set(b.map(entryKey));
    return a.filter((e) => !has.has(entryKey(e)));
  };
  return ops.map((op) => {
    const [id, map] = op.args;
    if (op.method === "AddEndpoint" && id.RedundantSetID && !used.has(id.RedundantSetID)) {
      let set = drawn.get(id.RedundantSetID);
      while (!set || used.has(set)) set = 1 + Math.floor(random() * 65535);
      drawn.set(id.RedundantSetID, set);
      return { ...op, args: [{ ...id, RedundantSetID: set }, map] };
    }
    const maps = op.method === "SetEndpointChannelMap";
    const was = maps || op.method === "DeleteEndpoint" ? endpoints.find((e) => e.IDInternal === id) : null;
    if (!was || (!maps && was.Direction !== 1)) return op;
    if (!maps && was.RedundantSetID && endpoints.find((e) => e.Direction === 1 && e.RedundantSetID === was.RedundantSetID) !== was) return op;
    const next = maps ? [...map, ...(op.kept ?? [])] : [];
    if (maps && !next.length) return op;
    return { method: "ChangeEndpointChannelMap", args: [id, less(next, was.ChannelMap), less(was.ChannelMap, next)] };
  });
}
export function planShown(endpoints, ops, before) {
  if (!Array.isArray(endpoints)) return false;
  const byId = new Map(endpoints.map((e) => [e.IDInternal, e]));
  const named = (e) => {
    const a = parseAdaptation(e && e.AdaptationData);
    return a ? a.name : null;
  };
  return ops.every((op) => {
    const [id, value] = op.args;
    switch (op.method) {
      case "DeleteEndpoint":
        return !byId.has(id);
      case "AddEndpoint":
        if (id && id.Direction === 2) return endpoints.some((e) => !before.has(e.IDInternal) && e.Direction === 2 && e.UserLabel === id.UserLabel);
        return endpoints.some((e) => !before.has(e.IDInternal) && e.Direction === 1 && named(e) === named(id));
      case "SetEndpointAdaptationData":
        return byId.has(id) && named(byId.get(id)) === named({ AdaptationData: value });
      case "SetEndpointChannelMap":
        return byId.has(id) && mapKey(byId.get(id).ChannelMap) === mapKey([...value, ...(op.kept ?? [])]);
      case "ChangeEndpointChannelMap": {
        const has = new Set((byId.get(id)?.ChannelMap ?? []).map(entryKey));
        return value.every((e) => has.has(entryKey(e))) && !op.args[2].some((e) => has.has(entryKey(e)));
      }
      case "SetEndpointUserLabel":
        return byId.has(id) && (byId.get(id).UserLabel ?? "") === value;
      case "Take":
        return op.nothing === true;
      default:
        return true;
    }
  });
}
const BLOCK_NAME_BYTES = 63;
const BLOCK_LABEL_BYTES = 40;
export function labelProblem(text, { empty = false, most = 255, comma = true } = {}) {
  if (typeof text !== "string") return "a name must be text";
  if (!empty && isBlank(text)) return "a name cannot be empty";
  if (/[\u0000-\u001f\u007f]/.test(text)) return "a name cannot hold a control character";
  if (ENCODER.encode(text).length > most) return `a name holds at most ${most} bytes`;
  if (!comma && text.includes(",")) return "a label cannot hold a comma";
  return "";
}
const ROUTE_KINDS = ["engine", "host", "clock", "block"];
export function deviceHash(kind, id) {
  return `#device=${encodeURIComponent(`${kind}:${id}`)}`;
}
export function clockHash(key) {
  return key.startsWith("clock:") ? deviceHash("clock", key.slice(6)) : deviceHash("engine", key);
}
export function deviceRoute(hash) {
  const m = /^#device=(.+)$/.exec(String(hash ?? ""));
  if (!m) return null;
  let v;
  try {
    v = decodeURIComponent(m[1]);
  } catch {
    return null;
  }
  const at = v.indexOf(":");
  const kind = v.slice(0, at);
  if (at < 1 || !ROUTE_KINDS.includes(kind)) return null;
  return { kind, id: v.slice(at + 1) };
}
export function screenOf(width, height = width) {
  return width < 700 || (width < 1000 && height < 500) ? "phone" : width < 1200 ? "narrow" : "desktop";
}
const NOT_FOUND = "\u0002missing";
const DESCRIBED = "\u0002described";
export const WORDS = Object.freeze({ page_receive: "Receive", page_send: "Send", page_level_sent: "Level sent", page_no_input: "No input", page_numbers_stay: "No input: silent, channel numbers stay" });
export function readFocus(stored, devices) {
  return typeof stored === "string" && stored !== "" && Array.isArray(devices) && devices.includes(stored) ? stored : "";
}
const TABS = Object.freeze(["matrix", "tree", "clocks", "networks", "alerts"]);
export function tabOf(hash) {
  const h = String(hash ?? "").replace(/^#/, "");
  return TABS.includes(h) && h !== "matrix" ? h : "matrix";
}
const TAB_WORDS = Object.freeze({ matrix: "Matrix", tree: "Tree", clocks: "Clocks", networks: "Networks", alerts: "Alerts" });
export function hostDetail(peers, host) {
  const list = Array.isArray(peers) ? peers : [];
  const engines = list.filter((p) => p.isAnyway === true && p.reachable);
  let name = "";
  let dante = null;
  for (const f of foundDevices(list, list.filter((p) => p.isAnyway === true))) {
    if (f.host !== host) continue;
    if (f.dante && !dante) {
      dante = f;
      if (f.name) name = f.name;
    } else if (!name) name = f.name;
  }
  const followers = dante && dante.clock
    ? engines.filter((p) => p.clock && p.clock.role === 2 && (p.clock.known & KNOWN.leaderIdentity) !== 0 && p.clock.leader.identity === dante.clock).map(engineName)
    : [];
  const streams = new Map();
  for (const p of engines) {
    for (const st of p.streamsSeen ?? []) {
      if (st.host !== host) continue;
      const k = sourceKey(st.name, st.destination);
      let s = streams.get(k);
      if (!s) {
        s = {
          name: st.name,
          channels: st.channels,
          format: [st.encoding, st.sampleRate ? `${st.sampleRate / 1000} kHz` : ""].filter(Boolean).join(" ") || NONE,
          destination: st.destination || NONE,
          seen: [],
        };
        streams.set(k, s);
      }
      if (!s.seen.includes(engineName(p))) s.seen.push(engineName(p));
    }
  }
  const out = [...streams.values()]
    .sort((a, b) => nameOrder(a.name, b.name) || nameOrder(a.destination, b.destination))
    .map(({ seen, ...s }) => ({ ...s, seenBy: seen.join(", ") }));
  const facts = [
    { label: "Address", value: host || NONE },
    { label: "Name", value: name || NONE },
  ];
  if (dante) facts.push({ label: "Kind", value: "Dante" });
  facts.push({ label: "Streams", value: String(out.length) });
  facts.push({
    label: "Clock",
    value: followers.length ? `Leader ${dante.clock} · followed by ${followers.join(", ")}` : NONE,
  });
  return {
    kind: "host",
    key: `host:${host}`,
    name: name || host,
    editable: false,
    dante: Boolean(dante),
    facts,
    streams: out,
  };
}
function endpointOf(peer, id, dir) {
  if (!Array.isArray(peer.endpoints)) return { error: NOT_READ };
  if (peer.endpointsStale) return { error: STALE };
  const e = peer.endpoints.find((x) => x.IDInternal === id && (dir === 0 || x.Direction === dir));
  return e ? { e } : { error: dir === 2 ? "that send is gone" : "that subscription is gone" };
}
export function sendNamePlan(peer, id, name) {
  const problem = labelProblem(name);
  if (problem) return { error: problem };
  const { e, error } = endpointOf(peer, id, 2);
  if (error) return { error };
  if (e.UserLabel === name) return { ops: [] };
  if (peer.endpoints.some((x) => x.Direction === 2 && x.IDInternal !== id && x.UserLabel === name)) {
    return { error: "another send has that name" };
  }
  return { ops: [{ method: "SetEndpointUserLabel", args: [id, name] }] };
}
export function subLabelPlan(peer, id, label) {
  const problem = labelProblem(label, { empty: true });
  if (problem) return { error: problem };
  const { e, error } = endpointOf(peer, id, 1);
  if (error) return { error };
  if ((e.UserLabel ?? "") === label) return { ops: [] };
  return { ops: [{ method: "SetEndpointUserLabel", args: [id, label] }] };
}
export function sendChannelsPlan(peer, id, n) {
  if (!Number.isInteger(n) || n < 1 || n > SEND_MAX_CHANNELS) return { error: `a send carries 1 to ${SEND_MAX_CHANNELS} channels` };
  const { e, error } = endpointOf(peer, id, 2);
  if (error) return { error };
  const inputs = portsOf(peer).inputs;
  if (!inputs.length) return { error: "this engine has no inputs" };
  const map = (Array.isArray(e.ChannelMap) ? e.ChannelMap : []).slice().sort((a, b) => a[0] - b[0]);
  const was = map.length ? map[map.length - 1][0] : 0;
  if (n === was) return { ops: [] };
  const gone = core.missingInputs(asCore(peer), JSON.stringify(map.filter(([ch]) => ch <= n)), 0);
  if (gone) return { error: gone };
  let next = map.filter(([ch]) => ch <= n);
  if (!next.length && was) return { error: "no channel with an input would be left" };
  const at = (index) => Math.max(0, inputs.findIndex((x) => x.index === index));
  for (let k = was + 1; k <= n; k++) {
    const last = next.length ? next[next.length - 1][1].Index : inputs[inputs.length - 1].index;
    next = [...next, fromInput(k, inputs[(at(last) + 1) % inputs.length].index)];
  }
  return { ops: [{ method: "SetEndpointChannelMap", args: [id, next] }] };
}
export function newSendPlan(peer, name, inputs) {
  const problem = labelProblem(name);
  if (problem) return { error: problem };
  if (!Array.isArray(peer.endpoints)) return { error: NOT_READ };
  if (peer.endpointsStale) return { error: STALE };
  const have = portsOf(peer).inputs;
  if (!have.length) return { error: "this engine has no inputs" };
  if (!Array.isArray(inputs) || inputs.length < 1 || inputs.length > SEND_MAX_CHANNELS) {
    return { error: `a send carries 1 to ${SEND_MAX_CHANNELS} channels` };
  }
  if (!inputs.every((i) => have.some((x) => x.index === i))) return { error: "this engine has no such input" };
  if (peer.endpoints.some((x) => x.Direction === 2 && x.UserLabel === name)) return { error: "another send has that name" };
  const send = { ...newSubscription(name, inputs.map((input, k) => fromInput(k + 1, input))), Direction: 2, UserLabel: name, AdaptationData: [] };
  return { ops: [{ method: "AddEndpoint", args: [send, "Running"] }] };
}
export const cardOutputs = (outputs) => outputs.filter((o) => o.index <= 256);
export function portCountPlan(peer, output, n) {
  if (!portsSettable(peer)) return { error: "the outputs and inputs are the hardware's: fixed" };
  if (!Array.isArray(peer.ports)) return { error: NOT_READ };
  if (!Number.isInteger(n) || n < 0 || n > MAX_SETTABLE_PORTS) return { error: `0 to ${MAX_SETTABLE_PORTS} ${output ? "outputs" : "inputs"}` };
  const now = (output ? cardOutputs(portsOf(peer).outputs) : portsOf(peer).inputs).length;
  const dir = output ? 2 : 1;
  const ops = [];
  for (let k = now; k < n; k++) ops.push({ method: "AddPort", args: ["", dir] });
  for (let k = now; k > n; k--) ops.push({ method: "DeletePort", args: [{ Direction: dir, Index: k }] });
  return { ops };
}
export function enablePlan(peer, id, on) {
  const { error } = endpointOf(peer, id, 0);
  if (error) return { error: "that send or subscription is gone" };
  return { ops: [{ method: "ApplyEndpointCommand", args: [id, on ? "Start" : "Stop"] }] };
}
const CHANGED = { error: "This has changed meanwhile. Nothing changed; look again." };
export const backPlan = (peer) => buildView([peer]).alerts.find((a) => a.movesSpeakers?.ops)?.movesSpeakers ?? CHANGED;
export function settlePlan(peer, id, read, right = false) {
  const now = buildView([peer]).alerts.find((a) => a.subscription === id && a.settle)?.settle;
  if (JSON.stringify(now) !== JSON.stringify(read)) return CHANGED;
  const sdp = right ? "" : read.description;
  const named = new Set((peer.streamsSeen ?? []).filter((s) => s.name === read.name).map((s) => s.destination));
  if (!sdp && named.size > 1 && subscriptionsOf(peer).find((s) => s.id === id)?.name !== read.name) return { error: `another send is called ${read.name}` };
  return { ops: [{ method: "SetEndpointAdaptationData", args: [id, streamAdaptation(read.name, sdp)] }] };
}
export const RESOLVED_KEPT = 32;
export function engineId(p) {
  const aid = p && p.deviceInfo ? p.deviceInfo.aid : "";
  return aid && aid !== NO_AID ? aid : p.key;
}
export function loadAlertBook(text) {
  const book = { acked: new Map(), resolved: [], standing: new Map() };
  let v;
  try {
    v = JSON.parse(text ?? "null");
  } catch {
    return book;
  }
  if (!v || typeof v !== "object") return book;
  if (v.acked && typeof v.acked === "object" && !Array.isArray(v.acked)) {
    for (const [k, t] of Object.entries(v.acked)) if (typeof t === "string") book.acked.set(k, t);
  }
  if (Array.isArray(v.resolved)) {
    const str = (x) => typeof x === "string";
    const num = (x) => typeof x === "number" && Number.isFinite(x);
    book.resolved = v.resolved
      .filter(
        (a) =>
          a &&
          str(a.id) &&
          str(a.text) &&
          str(a.engine) &&
          str(a.about) &&
          ["fail", "warn", "info"].includes(a.level) &&
          num(a.since) &&
          num(a.ended),
      )
      .slice(0, RESOLVED_KEPT);
  }
  return book;
}
export function saveAlertBook(book) {
  return JSON.stringify({ acked: Object.fromEntries(book.acked), resolved: book.resolved });
}
export function observeAlerts(book, alerts, read, now) {
  const current = new Map(alerts.map((a) => [a.id, a]));
  for (const [id, a] of book.standing) {
    if (current.has(id) || !read.has(a.engineId)) continue;
    book.standing.delete(id);
    book.acked.delete(id);
    book.resolved.unshift({ ...a, ended: now });
  }
  book.resolved = book.resolved.slice(0, RESOLVED_KEPT);
  for (const [id, a] of current) book.standing.set(id, a);
  for (const id of [...book.acked.keys()]) {
    const engine = id.split("#").slice(0, -2).join("#");
    if (!book.standing.has(id) && read.has(engine)) book.acked.delete(id);
  }
}
export function alertSections(book, alerts) {
  const standing = [];
  const acknowledged = [];
  for (const a of alerts) {
    const acked = a.engineKeeps ? a.acked : book.acked.get(a.id) === a.text;
    (acked ? acknowledged : standing).push(a);
  }
  return { standing, acknowledged, resolved: book.resolved };
}
export function clearAlerts(book, alerts) {
  const ask = [];
  for (const a of alerts) {
    if (!a.engineKeeps) book.acked.set(a.id, a.text);
    else if (!a.acked) ask.push({ engineKey: a.engineKey, seq: a.seq, text: a.text });
  }
  book.resolved = [];
  return ask;
}
export const CUTOFFS_KEPT = 64;
export function readCutoffs(v) {
  if (!v || typeof v !== "object" || Array.isArray(v)) return {};
  const ok = Object.entries(v).filter(
    ([, c]) => c && Number.isFinite(c.seq) && Number.isFinite(c.time) && c.seq >= 0 && c.time >= 0,
  );
  ok.sort((a, b) => b[1].time - a[1].time);
  return Object.fromEntries(ok.slice(0, CUTOFFS_KEPT).map(([k, c]) => [k, { seq: c.seq, time: c.time }]));
}
export function clearEvents(peers, cutoffs) {
  const out = readCutoffs(cutoffs);
  for (const p of peers) {
    if (!p.reachable || !Array.isArray(p.events) || !p.events.length) continue;
    if (engineKeepsEvents(p)) continue;
    const id = engineId(p);
    const seq = Math.max(...p.events.map((e) => Number(e.seq) || 0));
    const time = Math.max(...p.events.map((e) => Number(e.time) || 0));
    const was = out[id];
    out[id] = was ? { seq: Math.max(seq, was.seq), time: Math.max(time, was.time) } : { seq, time };
  }
  return readCutoffs(out);
}
function ipv4(host) {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host);
  if (!m) return null;
  const n = m.slice(1).map(Number);
  return n.every((x) => x <= 255) ? n : null;
}
function localIpv4([a, b]) {
  return (
    a === 127 ||
    a === 10 ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 169 && b === 254)
  );
}
export function isLocalHost(hostname) {
  const raw = String(hostname ?? "").toLowerCase();
  if (raw === "localhost") return true;
  const host = raw.replace(/\.$/, "");
  if (host === "localhost" || host.endsWith(".localhost")) return false;
  if (host.endsWith(".local") && host.length > ".local".length) return true;
  const v4 = ipv4(host);
  if (v4) return localIpv4(v4);
  if (!host.startsWith("[") || !host.endsWith("]")) return false;
  const v6 = host.slice(1, -1);
  if (v6 === "::1") return true;
  const mapped = /^::ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(v6);
  if (mapped) {
    const hi = parseInt(mapped[1], 16);
    const lo = parseInt(mapped[2], 16);
    return localIpv4([hi >> 8, hi & 0xff, lo >> 8, lo & 0xff]);
  }
  const first = /^([0-9a-f]{1,4}):/.exec(v6);
  if (!first) return false;
  const h = parseInt(first[1], 16);
  return (h & 0xfe00) === 0xfc00 || (h & 0xffc0) === 0xfe80;
}
export function localEngineUrl(url) {
  let u;
  try {
    u = new URL(url);
  } catch {
    return "";
  }
  if (u.protocol !== "ws:" || u.username || u.password) return "";
  return isLocalHost(u.hostname) ? u.toString() : "";
}
export function extraEngines(search) {
  const urls = [];
  const ignored = [];
  let params;
  try {
    params = new URLSearchParams(search ?? "");
  } catch {
    return { urls, ignored };
  }
  for (const v of params.getAll("engine")) {
    const ok = localEngineUrl(v);
    if (ok) {
      if (!urls.includes(ok) && urls.length < MAX_PEERS) urls.push(ok);
      continue;
    }
    try {
      const u = new URL(v);
      if (u.protocol === "ws:" && !u.username && !u.password && !ignored.includes(u.toString())) ignored.push(u.toString());
    } catch {
    }
  }
  return { urls, ignored };
}
export function normalUrl(url) {
  return core.normalUrl(String(url ?? ""));
}
export function refusalText(error) {
  return core.refusalText(String(error ?? ""));
}
export function nameOnEnd(name, columns) {
  const room = columns * 24 - 20;
  return room < 120 && [...name].length * 9 > room;
}
let core = null;
export const REST_EXPORTS = Object.freeze(["lock_list", "lock_ready", "lock_sets", "lock_setsBytes", "lock_call", "lock_answer", "routeview_devicePage", "routeview_danteOut", "routeview_danteSource", "routeview_blockView", "routeview_blockOrder", "routeview_traceView", "routeview_tree", "routeview_updates", "locationParse", "locationQuestion", "locationSuggest", "pastePlan", "pickPlan", "freeSetId", "missingInputs", "wordsTake", "wordsSay"]);
export const REST_AFTER_MS = 3000;
export const REST_RETRY_MS = 5000;
export const REST_RETRY_MAX_MS = 60000;
export const REST_FETCH_MS = 20000;
export const PAGE_ID = "ea0aa74cb0799392";
export const PARTS_NOTE = "This page's files are from two versions of the engine. Reload the page.";
export function pairFault(pageId, firstExports, restImports = []) {
  if (pageId === "") return "";
  const prefix = `__rest_${pageId}_`;
  if (!firstExports.some((n) => n.startsWith(prefix))) return "the module's first part is of another build than the page";
  if (restImports.some((i) => i.module !== `first-${pageId}` || (i.name.startsWith("__rest_") && !i.name.startsWith(prefix)))) return "the module's second part is of another build than the first";
  return "";
}
export function glueFault(pageId, glue) {
  return pageId !== "" && glue.PAGE_ID !== pageId ? "the module's glue is of another build than the page" : "";
}
export async function inTime(ms, run) {
  const stop = new AbortController();
  let late = false;
  const timer = setTimeout(() => {
    late = true;
    stop.abort();
  }, ms);
  try {
    return await run(stop.signal);
  } catch (e) {
    if (late) throw new Error(`no answer in ${Math.round(ms / 1000)} s`);
    throw e;
  } finally {
    clearTimeout(timer);
  }
}
export function stalePage(why = "") {
  const e = new Error(why || PARTS_NOTE);
  e.name = "StalePage";
  return e;
}
const rest = { state: "ready", error: "", load: null, now: () => Date.now(), retryAt: 0, waiting: [] };
export function useCore(glue, loadRest = null, now = () => Date.now()) {
  core = glue;
  rest.state = loadRest ? "idle" : "ready";
  rest.error = "";
  rest.load = loadRest;
  rest.now = now;
  rest.retryAt = 0;
  rest.waiting = [];
}
export function restState() {
  return { state: rest.state, error: rest.error };
}
export function needRest(then = null) {
  if (rest.state === "ready") return true;
  if (rest.state === "stale") return false;
  if (rest.state === "failed" && rest.now() < rest.retryAt) return false;
  if (then) rest.waiting.push(then);
  if (rest.state === "loading") return false;
  rest.state = "loading";
  const load = rest.load;
  const ended = (error, stale = false) => {
    if (rest.load !== load) return;
    rest.state = error === null ? "ready" : stale ? "stale" : "failed";
    rest.error = error ?? "";
    rest.retryAt = rest.now() + REST_RETRY_MS;
    for (const f of rest.waiting.splice(0)) f();
  };
  Promise.resolve()
    .then(() => load())
    .then(
      () => ended(null),
      (e) => ended(String((e && e.message) || e).slice(0, 120), Boolean(e) && (e.name === "StalePage" || e instanceof WebAssembly.LinkError)),
    );
  return false;
}
export function preloadRest(later = (f, ms) => setTimeout(f, ms), then = null, wait = REST_RETRY_MS) {
  const ended = () => {
    if (then) then();
    if (rest.state === "failed") later(() => preloadRest(later, then, Math.min(wait * 2, REST_RETRY_MAX_MS)), wait);
  };
  if (needRest(ended)) return;
  if (rest.state === "failed" && !rest.waiting.includes(ended)) later(() => preloadRest(later, then, wait), Math.max(1, rest.retryAt - rest.now()));
}
export function restWords(what) {
  if (rest.state === "ready") return "";
  if (rest.state === "stale") return PARTS_NOTE;
  if (rest.state === "failed") return `${what === "trace" ? "The trace" : "This view"} could not be loaded (${rest.error}). Trying again.`;
  return "Loading";
}
export function waitingTrace(words) {
  return { what: words, sub: "", sections: [], tools: [], note: "", rows: [], cols: [], nodes: null };
}
export function staleNote(was, now) {
  const ok = (v) => v && typeof v.page === "string" && v.page !== "" && typeof v.engine === "string";
  if (!ok(was) || !ok(now) || was.page === now.page) return "";
  if (was.engine !== "" && was.engine !== now.engine) return `The engine serving this page is now ${now.engine} (this page is from ${was.engine}). Reload the page.`;
  return "The engine serves a newer copy of this page. Reload the page.";
}
export function movedTo(uids, uid, to) {
  const from = uids.indexOf(uid);
  if (from < 0 || to < 0 || to >= uids.length || to === from) return null;
  const out = uids.filter((x) => x !== uid);
  out.splice(to, 0, uid);
  return out;
}
export function dropBlocks(reorder, uids, ask, send) {
  if (reorder.question) ask(reorder.question, () => send(uids, true), "Move");
  else send(uids, reorder.takeOver);
}
export function peerSnapshot(p) {
  const id = p.identity ?? null;
  const name = (id && (id.name || (p.isAnyway === false ? id.model : ""))) || "";
  const out = {
    id: p.key,
    reachable: p.reachable,
    engine: p.isAnyway,
    name,
    foundName: p.foundName,
    role: p.role,
    ports: p.ports,
    outputGroups: p.outputGroups ?? undefined,
    endpoints: p.endpoints,
    endpointsStale: p.endpointsStale,
    statuses: p.statuses,
    deviceInfo: p.deviceInfo,
    states: p.states,
    sendStates: p.sendStates,
    streamsSeen: p.streamsSeen,
    devicesFound: p.devicesFound,
    danteBlocks: p.danteBlocks ?? undefined,
    alerts: p.alerts,
    health: p.health,
    clock: p.clock,
    deviceStates: p.deviceStates,
    counterReads: p.counterReads,
    identity: id ? { model: id.model ?? "", version: id.version ?? "" } : undefined,
    access: p.access,
    webUrl: p.webUrl,
    metricsUrl: p.metricsUrl,
    operational: p.operational,
    acknowledgedAlerts: engineKeepsAlerts(p) ? p.acknowledgedAlerts : null,
    hasEngine: p.hasEngine,
    history: p.history,
    clockHistory: p.clockHistory,
    latencies: p.latencies,
    unsupported: p.unsupported instanceof Set ? [...p.unsupported] : p.unsupported,
  };
  for (const k of Object.keys(out)) if (out[k] === undefined) delete out[k];
  return out;
}
const asCore = (p) => JSON.stringify(peerSnapshot(p));
const u16 = (n) => (Number.isInteger(n) && n >= 0 && n <= 0xffff ? n : 0);
export const nameOrder = (a, b) => core.nameOrder(String(a ?? ""), String(b ?? ""));
export const displayName = (name) => core.displayName(String(name ?? ""));
export const isBlank = (name) => core.isBlank(String(name ?? ""));
const MAX_DELAY = 2147483647;
const MAX_MESSAGE = 64 * 1024;
const LEVEL_EVENT = "3.1";
export function readLevels(value) {
  const list = value && Array.isArray(value.Reading) ? value.Reading : [];
  return Float64Array.from(list, Number);
}
export function levelKeys(peer, kind) {
  if (kind !== "sends") {
    if (!Array.isArray(peer.ports)) return [];
    const { inputs, outputs } = portsOf(peer);
    if (kind === "inputs") return inputs.map((i) => `i${SEP}${peer.key}${SEP}${i.index}`);
    if (kind === "outputs") return outputs.map((o) => `p${SEP}${peer.key}${SEP}${o.index}`);
    return outputs.map((o) => outputColKey(peer.key, o.index));
  }
  if (!Array.isArray(peer.endpoints)) return [];
  const sends = new Map(sendsOf(peer).map((s) => [s.id, s]));
  const keys = [];
  for (const e of peer.endpoints) {
    const s = e.Direction === 2 ? sends.get(e.IDInternal) : null;
    if (!s) continue;
    for (let ch = 1; ch <= s.inputs.length; ch++) keys.push(streamRowKey(s.name, s.destination, ch));
  }
  return keys;
}
export const LEVELS_STALE_MS = 1000;
export const CLIP_HOLD_MS = 2000;
const LEVEL_NAMES_MS = 10000;
const NOT_MEASURED = 0;
const CLIP = 255;
export class LevelBook {
  constructor() {
    this.held = new Map();
    this.lists = new Map();
  }
  take(engine, kind, keys, readings, now) {
    const list = `${kind}${SEP}${engine}`;
    const fits = readings.length === 2 * keys.length;
    const codes = fits ? core.levelCodes(readings) : null;
    const changed = [];
    for (const key of this.lists.get(list) ?? []) {
      if (!fits || !keys.includes(key)) this.drop(key, changed);
    }
    this.lists.set(list, fits ? keys : []);
    if (!fits) return changed;
    keys.forEach((key, i) => {
      const was = this.held.get(key);
      const clipUntil = codes[i] === CLIP ? now + CLIP_HOLD_MS : (was?.clipUntil ?? 0);
      const code = codes[i] !== NOT_MEASURED && now < clipUntil ? CLIP : codes[i];
      this.held.set(key, { peak: readings[2 * i], rms: readings[2 * i + 1], code, at: now, clipUntil });
      if (code !== (was?.code ?? NOT_MEASURED)) changed.push(key);
    });
    return changed;
  }
  drop(key, changed) {
    const was = this.held.get(key);
    this.held.delete(key);
    if (was && was.code !== NOT_MEASURED) changed.push(key);
  }
  expire(now) {
    const changed = [];
    for (const [key, l] of this.held) if (now - l.at > LEVELS_STALE_MS) this.drop(key, changed);
    return changed;
  }
  code(key) {
    return this.held.get(key)?.code ?? NOT_MEASURED;
  }
  words(key) {
    const l = this.held.get(key);
    return core.levelWords(l ? l.peak : NaN, l ? l.rms : NaN);
  }
}
const SLOW = new Set(["clock", "health", "events", "clockHistory", "deviceInfo", "devicesFound", "streamsSeen"]);
export const SLOW_DRAW_MS = 1000;
const [NO_DRAW, SOON, NOW] = [0, 1, 2];
const MEMBERS = Object.freeze({
  ...Object.fromEntries(Object.entries(DEVICE).map(([k, m]) => [k, { ...m, on: "device" }])),
  ...Object.fromEntries(Object.entries(ENGINE).map(([k, m]) => [k, { ...m, on: "engine" }])),
});
export class Peer {
  constructor({ url, glue, WebSocketImpl, now, onChange, onLevels = null, served = false, foundName = "", roleMs = ROLE_MS, attention = new Attention(now) }) {
    this.attention = attention;
    this.key = normalUrl(url);
    this.url = url;
    this.served = served;
    this.foundName = foundName;
    this.now = now;
    this.onChange = onChange;
    this.onLevels = onLevels;
    this.levelsWanted = [];
    this.levelLists = new Map();
    this.WebSocketImpl = WebSocketImpl;
    this.engine = new glue.Engine(now(), { keepAliveMs: KEEP_ALIVE_MS });
    this.sock = null;
    this.timer = null;
    this.clockTimer = null;
    this.answers = new Map();
    this.link = { state: "connecting" };
    this.heardAt = null;
    this.lastWord = null;
    this.reachable = false;
    this.identity = null;
    this.isAnyway = null;
    this.halfReads = 0;
    this.role = null;
    this.roleRead = false;
    this.roleMs = roleMs;
    this.roleTimer = null;
    this.roleAsk = null;
    this.streams = null;
    this.device = null;
    this.engineObject = null;
    this.routes = null;
    this.identify = null;
    this.identifying = false;
    this.ports = null;
    this.outputGroups = null;
    this.endpoints = null;
    this.statuses = null;
    this.deviceInfo = null;
    this.infoBefore = null;
    this.readBytes = new Map();
    this.changedSoon = false;
    this.states = null;
    this.sendStates = null;
    this.streamsSeen = null;
    this.devicesFound = null;
    this.danteBlocks = null;
    this.clock = null;
    this.alerts = null;
    this.health = null;
    this.events = null;
    this.deviceStates = null;
    this.history = null;
    this.access = null;
    this.clockHistory = null;
    this.latencies = null;
    this.operational = null;
    this.wantDetail = false;
    this.webUrl = "";
    this.metricsUrl = "";
    this.acknowledgedAlerts = null;
    this.eventsCleared = null;
    this.generations = new Map();
    this.paging = new Map();
    this.counterReads = [];
    this.countersAsked = false;
    this.rises = null;
    this.pending = "";
    this.error = "";
    this.closedForGood = false;
    this.subscribed = new Set();
    this.driving = false;
    this.asked = false;
    this.queue = Promise.resolve();
    this.endpointWaiters = [];
    this.endpointsStale = false;
    this.unread = new Set();
    this.settleMissed = 0;
    this.unsupported = new Set();
  }
  start() {
    this.drive();
  }
  close() {
    this.closedForGood = true;
    clearTimeout(this.timer);
    clearInterval(this.clockTimer);
    clearTimeout(this.roleTimer);
    try {
      this.engine.close(this.now());
    } catch {
    }
    if (this.sock) {
      this.sock.socket.close();
      this.sock = null;
    }
    for (const a of this.answers.values()) if (a.reject) a.reject(new Error("the page closed this engine"));
    this.answers.clear();
    this.settleEndpoints();
  }
  drive() {
    if (this.closedForGood) return;
    const e = this.engine;
    const want = e.transport();
    if (this.sock && this.sock.id !== want) {
      this.sock.socket.close();
      this.sock = null;
    }
    if (want !== undefined && !this.sock) this.openSocket(want);
    this.send();
    let changed = NO_DRAW;
    this.driving = true;
    try {
      for (const c of e.takeChanges()) changed = Math.max(changed, this.change(c) ? (this.changedSoon ? SOON : NOW) : NO_DRAW);
    } finally {
      this.driving = false;
    }
    if (this.asked) {
      this.asked = false;
      this.send();
    }
    clearTimeout(this.timer);
    const due = e.nextDeadline();
    if (due !== undefined) {
      this.timer = setTimeout(
        () => {
          this.engine.handleTimeout(this.now());
          this.drive();
        },
        Math.min(Math.max(0, due - this.now()), MAX_DELAY),
      );
    }
    if (changed) this.onChange(this, changed === SOON);
  }
  kick() {
    if (this.driving) this.asked = true;
    else this.drive();
  }
  send() {
    const out = this.engine.transmit();
    const s = this.sock;
    if (out.length && s && s.socket.readyState === 1) {
      for (let at = 0; at < out.length; at += MAX_MESSAGE) s.socket.send(out.subarray(at, at + MAX_MESSAGE));
    }
  }
  openSocket(id) {
    let socket;
    try {
      socket = new this.WebSocketImpl(this.url, "AES70-OCP.1");
    } catch {
      this.engine.closed(id, this.now());
      return;
    }
    socket.binaryType = "arraybuffer";
    this.sock = { id, socket };
    socket.onopen = () => {
      this.engine.opened(id, this.now());
      this.drive();
    };
    socket.onmessage = (ev) => {
      if (!(ev.data instanceof ArrayBuffer)) return;
      const silent = this.heardAt !== null && this.attention.listened - this.heardAt > 3 * CLOCK_POLL_MS;
      this.heardAt = this.attention.ms;
      this.lastWord = this.now();
      this.engine.receive(id, ev.data, this.now());
      this.drive();
      if (silent) this.onChange(this);
    };
    socket.onclose = () => {
      if (this.sock && this.sock.socket === socket) this.sock = null;
      this.engine.closed(id, this.now());
      this.drive();
    };
    socket.onerror = () => {};
  }
  change(c) {
    this.changedSoon = false;
    switch (c.type) {
      case "state": {
        this.link = this.engine.state();
        const was = this.reachable;
        this.reachable = c.state === "live";
        if (c.state === "live") this.onLive();
        else if (was) {
          clearInterval(this.clockTimer);
          this.clockTimer = null;
        }
        return true;
      }
      case "identity":
        this.identity = this.engine.identity();
        return true;
      case "property":
        if (c.ono === this.streams) {
          const v = c.state === "current" || c.state === "stale" ? c.value : null;
          if (c.id === "3.1") {
            this.ports = v;
            this.unread[c.state === "stale" ? "add" : "delete"]("ports");
          }
          else if (c.id === "3.10") {
            this.endpoints = v;
            this.endpointsStale = c.state === "stale";
            this.settleEndpoints();
          } else if (c.id === "3.11") this.statuses = v;
          else return false;
          return true;
        }
        return false;
      case "notification": {
        if (c.ono === this.device && this.device !== null && c.event === "3.1") {
          this.readMember("history");
          return false;
        }
        if (c.ono === DEVICE_MANAGER && c.event === "1.1") return this.managerChanged(c);
        if (c.event === LEVEL_EVENT && this.levelLists.has(c.ono)) {
          if (this.onLevels) this.onLevels(this, this.levelLists.get(c.ono), readLevels(c.value));
          return false;
        }
        if (c.event === "1.1" && this.identify !== null && c.ono === this.identify) {
          if (c.id !== "4.1") return false;
          this.identifying = c.value === true;
          return true;
        }
        if (c.event !== "1.1" || !Array.isArray(c.data)) return false;
        if (this.routes !== null && c.ono === this.routes) {
          this.setsStale = true;
          return true;
        }
        let table = null;
        if (this.device !== null && c.ono === this.device) table = DEVICE;
        else if (this.engineObject !== null && c.ono === this.engineObject) table = ENGINE;
        if (!table) return false;
        try {
          const d = decodePropertyChanged(c.data, table);
          if (!d.key || d.key === "webUrl") return false;
          if (table[d.key].paged || table[d.key].generation) {
            if (this.generations.get(d.key) !== d.value) this.readMember(d.key);
            return false;
          }
          this[d.key] = d.value;
          this.readBytes.delete(d.key);
          if (d.key === "deviceStates" && this.wantDetail) this.readOperational();
          return true;
        } catch {
          return false;
        }
      }
      case "answer": {
        const a = this.answers.get(c.request);
        if (!a) return false;
        this.answers.delete(c.request);
        if (a.apply) return c.ok ? a.apply(c) : a.refused ? a.refused(c) : false;
        if (c.ok) a.resolve(c);
        else a.reject(new Error(c.error || "refused"));
        return false;
      }
      case "overflow":
        this.readAll();
        return false;
      default:
        return false;
    }
  }
  findRole(role) {
    try {
      return this.engine.find(role);
    } catch {
      return null;
    }
  }
  halfRead() {
    if (this.halfReads >= HALF_READS) return false;
    const found = [DEVICE_ROLE, STREAMS_ROLE, ENGINE_ROLE].filter((r) => this.findRole(r) !== null);
    if (found.length === 3) return false;
    return Boolean(this.engine.state().truncated) || (this.isAnyway === true && !found.includes(DEVICE_ROLE));
  }
  failedAttempts() {
    return this.engine.state().failedAttempts ?? 0;
  }
  connectAgain() {
    if (this.closedForGood) return;
    if (this.sock) {
      const { id, socket } = this.sock;
      this.sock = null;
      socket.onclose = null;
      socket.close();
      this.engine.closed(id, this.now());
    }
    this.drive();
  }
  onLive() {
    const e = this.engine;
    if (this.halfRead()) {
      this.halfReads += 1;
      this.reachable = false;
      this.link = { state: "connecting" };
      setTimeout(() => this.connectAgain(), 0);
      return;
    }
    this.halfReads = 0;
    this.unsupported.clear();
    this.setsStale = true;
    this.generations.clear();
    this.paging.clear();
    this.readBytes.clear();
    this.infoBefore = this.deviceInfo;
    this.unread = new Set(["deviceInfo", "states", "sendStates"]);
    this.identity = e.identity();
    this.device = this.findRole(DEVICE_ROLE);
    this.engineObject = this.device === null ? null : this.findRole(ENGINE_ROLE);
    this.routes = this.device === null ? null : this.findRole(ROUTES_ROLE);
    this.identify = this.device === null ? null : this.findRole(IDENTIFY_ROLE);
    this.identifying = false;
    this.isAnyway = this.device !== null;
    this.readRole();
    if (!this.isAnyway) return;
    this.streams = this.findRole(STREAMS_ROLE);
    const t = this.now();
    if (this.streams !== null) {
      const o = e.object(this.streams);
      if (!o || !o.watched) e.watch(this.streams, t);
      this.readStreams();
    }
    for (const [ono, event] of [
      [this.device, "1.1"],
      [this.engineObject, "1.1"],
      [this.routes, "1.1"],
      [this.served ? this.identify : null, "1.1"],
      [this.device, "3.1"],
      [DEVICE_MANAGER, "1.1"],
    ]) {
      if (ono === null || this.subscribed.has(`${ono}/${event}`)) continue;
      try {
        e.subscribe(ono, event, t);
      } catch {
        continue;
      }
      this.subscribed.add(`${ono}/${event}`);
    }
    this.readName();
    this.followLevels();
    this.readAll();
    if (this.wantDetail) this.readOperational();
    clearInterval(this.clockTimer);
    this.clockTimer = setInterval(() => this.tick(), CLOCK_POLL_MS);
    queueMicrotask(() => this.drive());
  }
  wantLevels(kinds) {
    if (this.levelsWanted.join() === kinds.join() || this.closedForGood) return;
    this.levelsWanted = [...kinds];
    if (this.reachable && this.isAnyway) {
      this.followLevels();
      this.drive();
    }
  }
  followLevels() {
    const wanted = new Map();
    for (const kind of this.levelsWanted) {
      const ono = this.findRole(LEVEL_LISTS[kind]);
      if (ono !== null) wanted.set(ono, kind);
    }
    const t = this.now();
    for (const ono of this.levelLists.keys()) {
      if (wanted.has(ono)) continue;
      this.levelLists.delete(ono);
      try {
        this.engine.unsubscribe(ono, LEVEL_EVENT, t);
      } catch {
      }
    }
    for (const [ono, kind] of wanted) {
      if (this.levelLists.has(ono)) continue;
      try {
        this.engine.subscribe(ono, LEVEL_EVENT, t);
        this.levelLists.set(ono, kind);
      } catch {
      }
    }
  }
  readStreams() {
    for (const [key, prop] of [
      ["ports", "Ports"],
      ["endpoints", "Endpoints"],
      ["statuses", "EndpointStatuses"],
    ]) {
      try {
        const v = this.engine.value(this.streams, prop);
        if (v.state === "current" || v.state === "stale") this[key] = v.value;
        if (key === "endpoints") this.endpointsStale = v.state === "stale";
      } catch {
      }
    }
  }
  readAll() {
    for (const [key, m] of Object.entries(MEMBERS)) if (!m.onDemand || this.wantDetail) this.readMember(key);
  }
  managerChanged(c) {
    if (c.id === "3.6" && typeof c.value === "string") {
      this.role = c.value;
      return true;
    }
    if (c.id === "3.4" && typeof c.value === "string") {
      this.identity = { ...(this.identity ?? {}), name: c.value };
      return true;
    }
    if (c.id === "3.17") {
      this.operational = c.value && typeof c.value === "object" ? (c.value.Generic ?? null) : (c.value ?? null);
      return true;
    }
    return false;
  }
  readName() {
    let r;
    try {
      r = this.engine.call(DEVICE_MANAGER, "GetDeviceName", [], this.now());
    } catch {
      return;
    }
    const apply = (c) => {
      const name = c.outputs?.[0];
      if (typeof name !== "string" || name === this.identity?.name) return false;
      this.identity = { ...(this.identity ?? {}), name };
      return true;
    };
    this.answers.set(r, { apply });
  }
  showDetail(on) {
    if (this.wantDetail === on) return;
    this.wantDetail = on;
    if (!on) return;
    this.readMember("clockHistory");
    this.readMember("latencies");
    this.readOperational();
  }
  readRole() {
    clearTimeout(this.roleTimer);
    this.roleTimer = null;
    this.roleRead = false;
    if (!this.reachable || this.unsupported.has("role")) {
      this.roleRead = true;
      return;
    }
    const ask = {};
    this.roleAsk = ask;
    const asked = () => this.roleAsk === ask;
    const done = () => {
      this.roleAsk = null;
      clearTimeout(this.roleTimer);
      this.roleTimer = null;
      this.roleRead = true;
      if (!this.closedForGood) this.onChange(this);
    };
    this.roleTimer = setTimeout(() => {
      if (asked()) done();
    }, this.roleMs);
    this.callOn(DEVICE_MANAGER, "GetDeviceRole", []).then(
      (c) => {
        if (!asked()) return;
        const v = (c.outputs ?? [])[0];
        this.role = typeof v === "string" ? v : null;
        done();
      },
      (err) => {
        if (!asked()) return;
        if (memberMissing(err && err.message)) this.unsupported.add("role");
        done();
      },
    );
  }
  readOperational() {
    if (!this.reachable || this.unsupported.has("operational")) return;
    this.callOn(DEVICE_MANAGER, "GetOperationalState", []).then(
      (c) => {
        const v = (c.outputs ?? [])[0];
        this.operational = v && typeof v === "object" ? (v.Generic ?? null) : (v ?? null);
        this.onChange(this);
      },
      (err) => {
        if (memberMissing(err && err.message)) this.unsupported.add("operational");
      },
    );
  }
  tick() {
    for (const key of this.unread) if (key !== "ports") this.readMember(key);
    this.readMember("clock");
    this.readMember("health");
    this.readMember("events");
    if (this.danteBlocks?.wait) this.readMember("danteBlocks");
    if (this.wantDetail) {
      this.readMember("clockHistory");
      this.readMember("latencies");
      this.readMember("deviceInfo");
    }
    const receiving = Array.isArray(this.states) ? this.states.filter((s) => s.fine === 3).map((s) => s.id) : [];
    if (receiving.length) this.readCounters(receiving);
    else if (this.counterReads.length || this.rises) {
      this.counterReads = [];
      this.rises = null;
      this.onChange(this);
    }
  }
  readCounters(ids) {
    if (this.streams === null || !this.reachable || this.countersAsked) return;
    this.countersAsked = true;
    const at = this.now();
    Promise.allSettled(ids.map((id) => this.call("GetEndpointCounterSet", [id]))).then((results) => {
      this.countersAsked = false;
      if (this.closedForGood) return;
      const entries = [];
      results.forEach((r, i) => {
        if (r.status === "fulfilled") entries.push(readCounterSet(ids[i], (r.value.outputs ?? [])[0]));
      });
      this.takeCounters(entries, at);
      this.onChange(this, true);
    });
  }
  takeCounters(entries, at = this.now()) {
    const reads = JSON.parse(core.takeRead(JSON.stringify(this.counterReads), JSON.stringify({ at, entries })));
    this.counterReads = reads;
    if (reads.length < 2) {
      this.rises = new Map();
      return;
    }
    const prev = reads[reads.length - 2];
    const last = counterRises(prev.entries, entries, at - prev.at);
    const minute = windowRises(reads);
    for (const [id, r] of last) if (minute.has(id)) r.minute = minute.get(id);
    this.rises = last;
  }
  readMember(key) {
    const m = MEMBERS[key];
    const ono = m.on === "device" ? this.device : this.engineObject;
    if (ono === null || !this.reachable || this.unsupported.has(key)) return;
    if (m.paged) {
      const token = {};
      this.paging.set(key, token);
      this.readPage(key, ono, m, token, [], null, 0);
      return;
    }
    if (m.parts) {
      const token = {};
      this.paging.set(key, token);
      this.readParts(key, ono, m, token);
      return;
    }
    const params = m.params ?? new Uint8Array(0);
    this.ask(ono, m, m.params ? 1 : 0, params, key, (v, bytes) => this.took(key, v, [bytes]));
  }
  readPage(key, ono, m, token, items, generation, pages, read = []) {
    const size = m.pageSize ?? PAGE_MAX;
    this.ask(ono, { ...m, page: true }, 2, pageParams(items.length, size), key, (page, bytes) => {
      if (this.paging.get(key) !== token) return false;
      if (generation !== null && page.generation !== generation) {
        this.readPage(key, ono, m, token, [], null, 0);
        return false;
      }
      const all = items.concat(page.items);
      const more = all.length < page.total && page.items.length > 0 && (m.pages === undefined || pages + 1 < m.pages);
      if (more) {
        this.readPage(key, ono, m, token, all, page.generation, pages + 1, [...read, bytes]);
        return false;
      }
      this.paging.delete(key);
      this.generations.set(key, page.generation);
      return this.took(key, all, [...read, bytes]);
    });
  }
  readParts(key, ono, m, token, had = null, read = []) {
    const list = had ? had[m.parts] : [];
    this.ask(ono, m, 2, pageParams(list.length, m.pageSize), key, (v, bytes) => {
      if (this.paging.get(key) !== token) return false;
      if (had && had.generation !== v.generation) {
        this.readParts(key, ono, m, token);
        return false;
      }
      const all = { ...v, [m.parts]: list.concat(v[m.parts]) };
      if (v[m.parts].length > 0 && all[m.parts].length < v.total) {
        this.readParts(key, ono, m, token, all, [...read, bytes]);
        return false;
      }
      this.paging.delete(key);
      this.generations.set(key, v.generation);
      return this.took(key, all, [...read, bytes]);
    });
  }
  took(key, value, bytes) {
    const waited = this.unread.delete(key);
    const was = this.readBytes.get(key);
    const same = was && was.length === bytes.length && was.every((b, i) => b.length === bytes[i].length && b.every((x, n) => x === bytes[i][n]));
    if (same) return false;
    this.changedSoon = SLOW.has(key) && this[key] != null && !waited;
    this.readBytes.set(key, bytes);
    this[key] = value;
    return true;
  }
  ask(ono, m, count, bytes, key, take) {
    let r;
    try {
      r = this.engine.callRaw(ono, 3, m.method, count, bytes, this.now());
    } catch {
      return;
    }
    this.answers.set(r, {
      apply: (c) => {
        let v;
        try {
          v = decodeAnswer(c.bytes, key, m.page);
        } catch {
          return false;
        }
        return take(v, c.bytes);
      },
      refused: (c) => {
        if (!memberMissing(c.error)) return false;
        this.unsupported.add(key);
        this.unread.delete(key);
        this.paging.delete(key);
        this.readBytes.delete(key);
        this[key] = null;
        return true;
      },
    });
    this.kick();
  }
  untilEndpoints(shown, ms) {
    if (shown(this.endpoints)) return Promise.resolve(true);
    return new Promise((resolve) => {
      const check = () => {
        if (shown(this.endpoints) || this.closedForGood) {
          clearTimeout(timer);
          resolve(true);
          return;
        }
        this.endpointWaiters.push(check);
      };
      const timer = setTimeout(() => {
        this.endpointWaiters = this.endpointWaiters.filter((w) => w !== check);
        resolve(false);
      }, ms);
      this.endpointWaiters.push(check);
    });
  }
  settleEndpoints() {
    const waiters = this.endpointWaiters;
    this.endpointWaiters = [];
    for (const w of waiters) w();
  }
  call(method, args) {
    if (this.streams === null) return Promise.reject(new Error("this engine has no transport object"));
    return this.callOn(this.streams, method, args);
  }
  callOn(ono, method, args) {
    return new Promise((resolve, reject) => {
      let r;
      try {
        r = this.engine.call(ono, method, args, this.now());
      } catch (err) {
        reject(err);
        return;
      }
      this.answers.set(r, { resolve, reject });
      this.kick();
    });
  }
  setClockSettings(domain, priority1, priority2, neverLead) {
    return new Promise((resolve, reject) => {
      if (this.device === null || !this.reachable) {
        reject(new Error("the page cannot reach that engine now"));
        return;
      }
      const bytes = new Uint8Array([domain, priority1, priority2, neverLead ? 1 : 0]);
      let r;
      try {
        r = this.engine.callRaw(this.device, 3, 7, 4, bytes, this.now());
      } catch (err) {
        reject(err);
        return;
      }
      this.answers.set(r, {
        resolve: (c) => {
          this.readMember("clock");
          resolve(c);
        },
        reject,
      });
      this.kick();
    });
  }
  repickSend(id) {
    return new Promise((resolve, reject) => {
      if (this.device === null || !this.reachable) {
        reject(new Error("the page cannot reach that engine now"));
        return;
      }
      const bytes = Uint8Array.of(id >>> 24, (id >>> 16) & 0xff, (id >>> 8) & 0xff, id & 0xff);
      let r;
      try {
        r = this.engine.callRaw(this.device, 3, 5, 1, bytes, this.now());
      } catch (err) {
        reject(err);
        return;
      }
      this.answers.set(r, {
        resolve: (c) => {
          let address = "";
          try {
            address = decodeAnswer(c.bytes, "text");
          } catch {
          }
          this.readMember("sendStates");
          resolve(address);
        },
        reject,
      });
      this.kick();
    });
  }
  raw(ono, level, method, count, bytes) {
    return new Promise((resolve, reject) => {
      if (ono === null || !this.reachable) return reject(new Error("the page cannot reach that engine now"));
      const r = this.engine.callRaw(ono, level, method, count, bytes, this.now());
      this.answers.set(r, { resolve: (c) => resolve(Uint8Array.from(c.bytes ?? [])), reject });
      this.kick();
    });
  }
  async setDelay(id, us) {
    await this.raw(this.device, 3, 11, 2, inputBytes(["h", id >>> 16], ["h", id & 0xffff], ["h", us >>> 16], ["h", us & 0xffff]));
    this.readMember("latencies");
    this.readMember("states");
  }
  async setSendAddress(id, { group, port }) {
    const { e, error } = endpointOf(this.snapshot(), id, 2);
    if (error) throw new Error(error);
    await this.call("SetEndpointAdaptationData", [id, Array.from(ENCODER.encode(`anyway-route-send 1\nname: ${e.UserLabel}\ngroup: ${group}\nport: ${port}\n`))]);
    this.readMember("sendStates");
  }
  identifyBy() {
    return this.raw(this.identify, 2, 8, 0, new Uint8Array(0)).then((b) => decodeAnswer(b, "text"));
  }
  identifyNow() {
    return this.raw(this.identify, 4, 2, 1, Uint8Array.of(1));
  }
  versionFacts() {
    const ono = this.findRole("Newest Version");
    return ono === null ? Promise.resolve("") : this.raw(ono, 5, 1, 0, new Uint8Array(0)).then((b) => decodeAnswer(b, "text"));
  }
  danteProducts() {
    const ono = this.findRole("Dante Devices");
    return ono === null ? Promise.resolve("") : this.raw(ono, 5, 1, 0, new Uint8Array(0)).then((b) => decodeAnswer(b, "text"));
  }
  lookForVersions(on) {
    return this.raw(this.findRole("Version Check"), 5, 2, 1, Uint8Array.of(on ? 1 : 0));
  }
  callEngine(m, count, bytes, then, kept) {
    return new Promise((resolve, reject) => {
      if (this.engineObject === null || !this.reachable) {
        reject(new Error("the page cannot reach that engine now"));
        return;
      }
      let r;
      try {
        r = this.engine.callRaw(this.engineObject, 3, m.method, count, bytes, this.now());
      } catch (err) {
        reject(err);
        return;
      }
      this.answers.set(r, {
        resolve: (c) => {
          then();
          resolve(c);
        },
        reject: (err) => {
          if (memberMissing(err && err.message)) {
            this.unsupported.add(kept);
            this.readBytes.delete(kept);
            this[kept] = null;
            this.onChange(this);
          }
          reject(err);
        },
      });
      this.kick();
    });
  }
  acknowledgeAlert(seq, text) {
    return this.callEngine(ENGINE_CALLS.acknowledgeAlert, 2, acknowledgeParams(seq, text), () => this.readMember("acknowledgedAlerts"), "acknowledgedAlerts");
  }
  clearEvents() {
    return this.callEngine(ENGINE_CALLS.clearEvents, 0, new Uint8Array(0), () => this.readMember("eventsCleared"), "eventsCleared");
  }
  moveSpeakers(id) {
    return this.callEngine(ENGINE_CALLS.moveSpeakers, 1, stringBytes(id), () => {}, "outputGroups");
  }
  changeBlocks(m, ...inputs) {
    return this.callEngine(ENGINE_CALLS[m], ENGINE_CALLS[m].inputs ?? inputs.length, inputBytes(...inputs), () => this.readMember("danteBlocks"), "danteBlocks");
  }
  changeMap(id, set, clear) {
    const entries = (l) => [["h", l.length], ...l.flatMap(([ch, p]) => [["h", ch], ["b", p.Direction], ["h", p.Index]])];
    return this.onRoutes(1, 3, inputBytes(["h", id >>> 16], ["h", id & 0xffff], ...entries(set), ...entries(clear)));
  }
  askRoutes(method, count = 0, bytes = new Uint8Array(0)) {
    return new Promise((resolve, reject) => {
      const r = this.engine.callRaw(this.routes, 3, method, count, bytes, this.now());
      this.answers.set(r, { resolve: (c) => resolve(Uint8Array.from(c.bytes ?? [])), reject });
      this.kick();
    });
  }
  askChecks() {
    return new Promise((resolve, reject) => {
      const r = this.engine.callRaw(this.device, 3, 17, 0, new Uint8Array(0), this.now());
      this.answers.set(r, { resolve: (c) => resolve(Uint8Array.from(c.bytes ?? [])), reject });
      this.kick();
    });
  }
  onRoutes(method, count, bytes) {
    return new Promise((resolve, reject) => {
      const r = this.engine.callRaw(this.routes, 3, method, count, bytes, this.now());
      this.answers.set(r, {
        resolve: (c) => {
          this.endpointsThen = this.endpoints;
          resolve(c);
        },
        reject,
      });
      this.kick();
    });
  }
  callOp({ method, args }) {
    if (method === "ChangeEndpointChannelMap") return this.changeMap(...args);
    if (method === "Take") return this.onRoutes(2, 1, args[0]).then((c) => Uint8Array.from(c.bytes));
    if (method !== "SetDanteRoute") return this.call(method, args);
    const [uid, channel, s] = args;
    return this.changeBlocks("setDanteRoute", ["a", uid], ["h", channel], ["s", s.stream], ["s", s.origin], ["Q", s.session], ["h", s.channel]);
  }
  setPortName(output, index, name) {
    return this.call("SetPortName", [{ Direction: output ? 2 : 1, Index: index }, name]).then((c) => {
      if (Array.isArray(this.ports)) {
        this.ports = this.ports.map((p) =>
          p && p.ID && p.ID.Direction === (output ? 2 : 1) && p.ID.Index === index ? { ...p, Role: name } : p,
        );
      }
      this.onChange(this);
      return c;
    });
  }
  rename(name) {
    return this.callOn(DEVICE_MANAGER, "SetDeviceName", [name]).then((c) => {
      this.identity = { ...(this.identity ?? {}), name };
      this.onChange(this);
      return c;
    });
  }
  setRole(text) {
    return this.callOn(DEVICE_MANAGER, "SetDeviceRole", [text]).then((c) => {
      this.role = text;
      this.onChange(this);
      return c;
    });
  }
  wake() {
    if (this.closedForGood) return;
    this.engine.handleTimeout(this.now());
    if (this.engine.state().state === "waiting") this.engine.retryNow(this.now());
    this.drive();
  }
  snapshot() {
    return {
      key: this.key,
      url: this.url,
      served: this.served,
      foundName: this.foundName,
      reachable: this.reachable,
      link: this.link,
      quietMs: this.heardAt === null ? 0 : Math.max(0, this.attention.listened - this.heardAt),
      identity: this.identity,
      role: this.role,
      isAnyway: this.isAnyway,
      hasEngine: this.isAnyway ? this.engineObject !== null : null,
      deviceInfo: this.deviceInfo,
      ports: this.ports,
      outputGroups: this.outputGroups,
      endpoints: this.endpoints,
      endpointsStale: this.endpointsStale || this.unread.size > 0,
      statuses: this.statuses,
      states: this.states,
      sendStates: this.sendStates,
      streamsSeen: this.streamsSeen,
      clock: this.clock,
      alerts: this.alerts,
      health: this.health,
      events: this.events,
      deviceStates: this.deviceStates,
      history: this.history,
      access: this.access,
      clockHistory: this.clockHistory,
      latencies: this.latencies,
      operational: this.operational,
      webUrl: this.webUrl,
      metricsUrl: this.metricsUrl,
      acknowledgedAlerts: this.acknowledgedAlerts,
      eventsCleared: this.eventsCleared,
      devicesFound: this.devicesFound,
      danteBlocks: this.danteBlocks,
      unsupported: [...this.unsupported],
      rises: this.rises,
      counterReads: this.counterReads,
      pending: this.pending,
      error: this.error,
    };
  }
}
const ANSWER_MS = 1400;
const LOST = /^(no answer|the connection is closed|the page closed)/;
const SETTLE_MS = 1500;
const ROLE_MS = 5000;
const STILL_WAITING = "still waiting for the engine to say what it did; tap again";
export class Network {
  constructor({ homeUrl, extraUrls = [], ignoredUrls = [], glue, WebSocketImpl, now, onChange, onLevels = null, settleMs = SETTLE_MS, answerMs = ANSWER_MS, roleMs = ROLE_MS }) {
    this.settleMs = settleMs;
    this.answerMs = answerMs;
    this.roleMs = roleMs;
    this.glue = glue;
    this.WebSocketImpl = WebSocketImpl;
    this.now = now;
    this.onChange = onChange;
    this.onLevels = onLevels;
    this.levelsWanted = [];
    this.levelEngines = { followed: 0, of: 0 };
    this.peers = new Map();
    this.attention = new Attention(now, postBehind());
    this.gone = new Map();
    this.check = null;
    const beating = setInterval(() => this.beat(), BEAT_MS);
    beating.unref?.();
    this.homeKey = normalUrl(homeUrl);
    this.extras = extraUrls.map(normalUrl);
    this.ignoredExtras = [...ignoredUrls];
    this.ignoredFound = [];
    this.notOpened = new Set();
    this.add(homeUrl, true, "");
    for (const u of extraUrls) this.add(u, false, "");
  }
  shareLevels() {
    const engines = [...this.peers.values()].filter((p) => p.isAnyway && p.reachable);
    this.levelEngines = { followed: Math.min(engines.length, MAX_LEVEL_ENGINES), of: engines.length };
    engines.forEach((p, i) => p.wantLevels(i < MAX_LEVEL_ENGINES ? this.levelsWanted : []));
  }
  beat() {
    if (this.attention.beat()) {
      const was = this.check;
      const live = [...this.peers.values()].filter((p) => p.reachable || was?.live.has(p.key));
      const { wokeAt: at, ms } = this.attention;
      this.check = { at, ms, first: was?.first ?? ms, live: new Map(live.map((p) => [p.key, p.failedAttempts()])) };
      this.onChange();
    }
    if (this.check && !this.stillChecking()) {
      this.check = null;
      this.onChange();
    }
  }
  stillChecking() {
    const since = this.attention.now() - this.check.at;
    if (since < FAILED_TELLS_MS) {
      for (const key of this.check.live.keys()) this.check.live.set(key, this.peers.get(key)?.failedAttempts() ?? 0);
    }
    if (since < CHECKING_MS[0]) return true;
    if (Math.max(since, this.attention.ms - this.check.first) >= CHECKING_MS[1]) return false;
    return [...this.check.live].some(([key, failed]) => {
      const p = this.peers.get(key);
      if (!p || p.closedForGood) return false;
      if (p.reachable && p.heardAt >= this.check.ms + CLOCK_POLL_MS) return false;
      return since < FAILED_TELLS_MS || p.failedAttempts() <= failed;
    });
  }
  get checking() {
    return this.check !== null || this.attention.stopped;
  }
  wantLevels(kinds) {
    this.levelsWanted = kinds;
    this.shareLevels();
  }
  openCount() {
    let n = 0;
    for (const p of this.peers.values()) if (!p.closedForGood) n += 1;
    return n;
  }
  add(url, served, foundName) {
    const key = normalUrl(url);
    if (this.peers.has(key)) return;
    if (this.openCount() >= MAX_PEERS) {
      this.notOpened.add(key);
      return;
    }
    const peer = new Peer({
      url,
      glue: this.glue,
      WebSocketImpl: this.WebSocketImpl,
      now: this.now,
      served,
      foundName,
      roleMs: this.roleMs,
      attention: this.attention,
      onChange: (p, soon) => this.changed(p, soon),
      onLevels: this.onLevels,
    });
    this.peers.set(key, peer);
    if (this.detailKey && key === normalUrl(this.detailKey)) peer.wantDetail = true;
    peer.start();
  }
  changed(peer, soon = false) {
    if (peer.key === this.homeKey) this.follow(peer.devicesFound, peer.deviceInfo ? peer.deviceInfo.aid : "");
    if (peer.isAnyway === false && peer.roleRead && !peer.closedForGood) peer.close();
    this.shareLevels();
    this.onChange(soon);
  }
  follow(found, ownAid = "") {
    if (!Array.isArray(found)) return;
    const ids = new Set(ownAid && ownAid !== NO_AID ? [ownAid] : []);
    found = found.filter((f) => {
      if (!f.aid || f.aid === NO_AID) return true;
      if (ids.has(f.aid)) return false;
      ids.add(f.aid);
      return true;
    });
    const listed = new Set();
    const ignored = [];
    this.notOpened.clear();
    for (const f of found) {
      if (!f.wsUrl) continue;
      const ok = localEngineUrl(f.wsUrl);
      if (!ok) {
        const text = String(f.wsUrl).slice(0, 200);
        if (!ignored.includes(text)) ignored.push(text);
        continue;
      }
      listed.add(ok);
    }
    for (const [key, p] of this.peers) {
      if (key === this.homeKey || this.extras.includes(key) || listed.has(key)) continue;
      this.leave(p);
      p.close();
      this.peers.delete(key);
    }
    for (const f of found) {
      const ok = f.wsUrl ? localEngineUrl(f.wsUrl) : "";
      if (ok) this.add(ok, false, f.name);
    }
    this.ignoredFound = ignored;
  }
  notes() {
    return { ignored: [...new Set([...this.ignoredExtras, ...this.ignoredFound])], notOpened: this.notOpened.size };
  }
  leave(p) {
    const id = engineId(p);
    if (p.isAnyway !== true || p.lastWord === null) return;
    const silent = this.now() - p.lastWord;
    const slept = this.attention.wokeAt !== null && this.now() - this.attention.wokeAt < CHECKING_MS[1];
    if (silent <= GOODBYE_MS && !slept) return;
    this.gone.delete(id);
    this.gone.set(id, { name: (p.identity && p.identity.name) || p.foundName || p.key, since: Math.round(Date.now() - silent) });
    while (this.gone.size > GONE_KEPT) this.gone.delete(this.gone.keys().next().value);
  }
  goneDevices() {
    for (const p of this.peers.values()) if (p.reachable) this.gone.delete(engineId(p));
    return [...this.gone].map(([id, g]) => ({ name: g.name, state: "lost", since_ms: g.since, waited_ms: 0, connected: false, gone: id }));
  }
  forget(id = null) {
    if (id === null) this.gone.clear();
    else this.gone.delete(id);
    this.onChange();
  }
  snapshots() {
    return [...this.peers.values()].map((p) => p.snapshot());
  }
  peer(key) {
    return this.peers.get(key) ?? null;
  }
  run(peer, makePlan, pending) {
    const missed = peer.settleMissed;
    const job = peer.queue.then(() => {
      if (peer.settleMissed !== missed) throw new Error(STILL_WAITING);
      return this.runNow(peer, makePlan, pending);
    });
    peer.queue = job.catch(() => {});
    return job;
  }
  async heard(peer) {
    let timer;
    const from = this.now();
    const quiet = () => this.now() - Math.max(from, peer.lastWord ?? 0) >= this.answerMs;
    const late = new Promise((r) => {
      const look = (was) => (was && quiet() ? r(false) : (timer = setTimeout(look, 100, quiet())));
      look(false);
    });
    const asked = peer.callOn(DEVICE_MANAGER, "GetOperationalState", []).then(() => true, (e) => !/^no answer/.test(e?.message));
    const yes = await Promise.race([asked, late]);
    clearTimeout(timer);
    return yes;
  }
  async runNow(peer, makePlan, pending) {
    const away = "the page cannot reach that engine now";
    if (!peer.reachable) throw new Error(away);
    peer.pending = pending;
    peer.error = "";
    this.onChange();
    let sent = false;
    try {
      if (!(await this.heard(peer))) {
        peer.connectAgain();
        throw new Error(NOT_SENT);
      }
      if (!peer.reachable) throw new Error(away);
      let ops, before;
      const given = new Set();
      for (let again = 0; ; again++) {
        const plan = makePlan(peer.snapshot());
        if (plan.error) throw new Error(plan.error);
        before = new Set((peer.endpoints ?? []).map((e) => e.IDInternal));
        ops = peer.routes === null || !Array.isArray(peer.endpoints) ? plan.ops : joinedOps(plan.ops, peer.endpoints);
        let now;
        try {
          for (now of ops) {
            const what = now.method === "SetDanteRoute" && JSON.stringify(now.args);
            if (given.has(what)) continue;
            sent = true;
            const answer = await peer.callOp(now);
            if (now.got?.(answer) === "apart") throw new Error(APART);
            if (what) given.add(what);
          }
          break;
        } catch (err) {
          const id = now.args[0];
          if (now.method === "Take" && memberMissing(err?.message) && !peer.unsupported.has("take")) {
            peer.unsupported.add("take");
            continue;
          }
          if (err?.message === APART) continue;
          const gone = (eps) => Array.isArray(eps) && !eps.some((e) => e.IDInternal === id);
          if (again === 3 || peer.routes === null || !before.has(id) || LOST.test(err?.message)) throw err;
          if (!(await peer.untilEndpoints(gone, this.settleMs)) || !peer.reachable) throw err;
        }
      }
      if (ops.length) {
        const rest = ops.filter((op) => !["ChangeEndpointChannelMap", "Take"].includes(op.method));
        const newer = (eps) => rest.length < ops.length && eps !== peer.endpointsThen;
        const shown = await peer.untilEndpoints((eps) => planShown(eps, newer(eps) ? rest : ops, before), this.settleMs);
        if (!shown) {
          peer.settleMissed += 1;
          peer.error = STILL_WAITING;
        }
      }
    } catch (err) {
      if (!sent) throw err;
      let why = err;
      if (LOST.test(err?.message)) {
        if (/^no/.test(err.message)) peer.connectAgain();
        why = new Error("No answer: maybe made. Look before you press again.");
      }
      peer.error = refusalText(why && why.message);
      throw why;
    } finally {
      peer.pending = "";
      if (sent) peer.readMember("states");
      this.onChange();
    }
  }
  reach(key) {
    const peer = this.peer(key);
    if (!peer || !peer.reachable) throw new Error("the page cannot reach that engine now");
    return peer;
  }
  route(key, route, on) {
    let peer;
    try {
      peer = this.reach(key);
    } catch (e) {
      return Promise.reject(e);
    }
    return this.run(peer, (snap) => routePlan(snap, route, on), `${route.name} ${route.channel} → ${route.output}`);
  }
  pick(key, sendId, k, input) {
    let peer;
    try {
      peer = this.reach(key);
    } catch (e) {
      return Promise.reject(e);
    }
    return this.run(peer, (snap) => pickPlan(snap, sendId, k, input), `input ${input} → send channel ${k}`);
  }
  removeOrphans(key, ids) {
    const peer = this.peer(key);
    if (!peer || !peer.reachable) return Promise.reject(new Error("the page cannot reach that engine now"));
    return this.run(peer, (snap) => orphanPlan(snap, ids), "removing subscriptions that play on no output");
  }
  async setClockRole(key, role) {
    const peer = this.peer(key);
    if (!peer || !peer.reachable || !peer.clock) throw new Error("the page cannot reach that engine now");
    if (!(role in CLOCK_ROLE)) throw new Error(`no clock role ${role}`);
    const set = async (p, priority1) => {
      const s = p.clock.settings;
      await p.setClockSettings(p.clock.domain, priority1, s.priority2, s.neverLead);
      if (p.clock) p.clock = { ...p.clock, settings: { ...p.clock.settings, priority1 } };
    };
    try {
      await set(peer, CLOCK_ROLE[role]);
      if (role !== "auto") {
        for (const other of this.peers.values()) {
          const same =
            other !== peer && other.reachable && other.clock && other.clock.domain === peer.clock.domain;
          if (same && clockRole(other.clock) === role) await set(other, CLOCK_ROLE.auto);
        }
      }
    } finally {
      this.onChange();
    }
  }
  edit(key, makePlan, pending) {
    let peer;
    try {
      peer = this.reach(key);
    } catch (e) {
      return Promise.reject(e);
    }
    return this.run(peer, makePlan, pending);
  }
  async renameEngine(key, name) {
    const problem = labelProblem(name);
    if (problem) throw new Error(problem);
    const peer = this.reach(key);
    try {
      await peer.rename(name);
    } finally {
      this.onChange();
    }
  }
  async setLocation(key, text) {
    const problem = labelProblem(text, { empty: true });
    if (problem) throw new Error(problem);
    const peer = this.reach(key);
    try {
      await peer.setRole(text);
    } finally {
      this.onChange();
    }
  }
  async renamePort(key, output, index, name) {
    const problem = labelProblem(name);
    if (problem) throw new Error(problem);
    const peer = this.reach(key);
    try {
      await peer.setPortName(output, index, name);
    } finally {
      this.onChange();
    }
  }
  async acknowledgeAlert(key, seq, text) {
    const peer = this.reach(key);
    try {
      await peer.acknowledgeAlert(seq, text);
    } finally {
      this.onChange();
    }
  }
  async moveSpeakers(key, id) {
    await this.reach(key).moveSpeakers(id).catch((err) => {
      throw / answered /.test(err?.message) ? new Error("this has changed since; look again") : err;
    });
  }
  async changeBlocks(key, m, ...inputs) {
    const peer = this.reach(key);
    const before = peer.history?.[0]?.seq ?? 0;
    try {
      await peer.changeBlocks(m, ...inputs);
    } catch (err) {
      if (/^(no answer|the connection is closed|the page closed)/.test(err?.message)) {
        if (peer.reachable) peer.readMember("danteBlocks");
        throw new Error("No answer: maybe made. Look before you press again.");
      }
      await new Promise((r) => setTimeout(r, 300));
      if (m === "removeDanteBlock" && !peer.danteBlocks?.blocks.some((l) => l.uid === inputs[0][1])) throw new Error("it is gone already");
      const said = (peer.history ?? []).find((l) => BigInt(l.seq) > BigInt(before) && /Dante output block| (was|were) not /.test(l.line));
      throw said ? new Error(said.line.slice(said.line.indexOf(": ") + 2)) : err;
    } finally {
      this.onChange();
    }
  }
  async clearEngineEvents(key) {
    const peer = this.reach(key);
    try {
      await peer.clearEvents();
    } finally {
      this.onChange();
    }
  }
  async on(key, what, ...args) {
    const peer = this.reach(key);
    try {
      return await peer[what](...args);
    } finally {
      this.onChange();
    }
  }
  async repickSend(key, id) {
    const peer = this.reach(key);
    try {
      return await peer.repickSend(id);
    } finally {
      this.onChange();
    }
  }
  showDetail(key) {
    this.detailKey = key;
    for (const p of this.peers.values()) p.showDetail(p.key === key);
  }
  wake() {
    for (const p of this.peers.values()) p.wake();
  }
}
export function routable(row, col) {
  return Boolean(row && col) && row.kind === "stream" && col.kind === "output";
}
export function nearestCell(table, x, y) {
  const inside = (r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  const body = table.querySelector("tbody");
  if (!body || !inside(body.getBoundingClientRect())) return null;
  if (y < headFoot(table)) return null;
  const names = table.querySelector("tbody th.rh");
  if (names && x < names.getBoundingClientRect().right) return null;
  let best = null;
  let bestD = Infinity;
  for (const b of table.querySelectorAll("tbody button.x")) {
    const r = b.getBoundingClientRect();
    const dx = Math.abs(x - (r.left + r.width / 2));
    const dy = Math.abs(y - (r.top + r.height / 2));
    if (dx > Math.max(r.width, 44) / 2 || dy > Math.max(r.height, 44) / 2) continue;
    const d = dx * dx + dy * dy;
    if (d < bestD) {
      best = b;
      bestD = d;
    }
  }
  return best;
}
export function headFoot(table) {
  const strip = table.previousElementSibling;
  const n = strip?.matches(".strip.on") ? strip.firstElementChild : table.querySelector("thead tr:last-child th");
  return n ? n.getBoundingClientRect().bottom : -Infinity;
}
export const PRESS_SETTLE_MS = 800;
export function gridPlaces(table, of = null) {
  if (table.getClientRects().length === 0) return null;
  const rows = new Map();
  const cols = new Map();
  if (of) {
    for (const [key, tr] of of.rows) rows.set(key, Math.round(tr.getBoundingClientRect().top));
    for (const [key, th] of of.cols) cols.set(key, Math.round(th.getBoundingClientRect().left));
    return { rows, cols };
  }
  for (const th of table.querySelectorAll("tbody th.rh[data-row]")) rows.set(th.dataset.row, Math.round(th.parentElement.getBoundingClientRect().top));
  for (const th of table.querySelectorAll("thead th.ch[data-col]")) cols.set(th.dataset.col, Math.round(th.getBoundingClientRect().left));
  return { rows, cols };
}
export function gridMoved(before, after, by = null) {
  const out = { rows: new Set(), cols: new Set() };
  if (!before || !after) return out;
  const same = (was, now, d) => was !== undefined && (by ? Math.abs(was - d - now) <= 1 : was === now);
  for (const [k, top] of after.rows) if (!same(before.rows.get(k), top, by ? by.dy : 0)) out.rows.add(k);
  for (const [k, left] of after.cols) if (!same(before.cols.get(k), left, by ? by.dx : 0)) out.cols.add(k);
  return out;
}
export const PLACE_SAMPLE_MS = 100;
export const USER_SCROLL_MS = 250;
export function scrollJudge(was, { now, resized, scrolled, input, strict }) {
  const viewAt = resized ? now : was.viewAt;
  const users = !strict && now - viewAt >= USER_SCROLL_MS && scrolled && input;
  const takenBack = resized && now - was.theirsAt < USER_SCROLL_MS;
  return { users, takenBack, viewAt, theirsAt: takenBack ? -Infinity : users ? now : was.theirsAt };
}
export const ATTENDED_MS = 5000;
export function recentMoves(moves, now) {
  return moves.filter((m) => now - m.at < PRESS_SETTLE_MS);
}
export function cellUnsettled(moves, row, col, now) {
  return recentMoves(moves, now).some((m) => m.all || m.rows.has(row) || m.cols.has(col));
}
export function controlKey(n) {
  const a = (name) => n.getAttribute(name) ?? "";
  const data = Object.entries({ ...n.dataset }).sort(([x], [y]) => (x < y ? -1 : x > y ? 1 : 0));
  return JSON.stringify([n.tagName, n.id ?? "", data, a("href"), a("name"), a("aria-label"), (n.textContent ?? "").trim().slice(0, 80)]);
}
export const CONTROLS = "button, a, select, input, textarea, summary";
export const UNMEASURED = "table.matrix";
const PLACED = CONTROLS.replace("button", "button:not(.x)");
function placed(root) {
  const doc = root.ownerDocument;
  if (!doc || !doc.createTreeWalker) return [...root.querySelectorAll(PLACED)].filter((n) => !n.classList.contains("x") && !n.closest(UNMEASURED));
  const out = [];
  const walk = doc.createTreeWalker(root, 1, (n) => (n.matches(UNMEASURED) ? 2 : n.matches(PLACED) ? 1 : 3));
  while (walk.nextNode()) out.push(walk.currentNode);
  return out;
}
export function controlPlaces(root) {
  const out = [];
  for (const n of placed(root)) {
    const r = n.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) continue;
    out.push({ key: controlKey(n), left: Math.round(r.left), top: Math.round(r.top), right: Math.round(r.right), bottom: Math.round(r.bottom) });
  }
  return out;
}
export function samePlaces(a, b) {
  return a.length === b.length && a.every((p, i) => p.key === b[i].key && p.left === b[i].left && p.top === b[i].top && p.right === b[i].right && p.bottom === b[i].bottom);
}
export function otherWasThere(moves, key, x, y, now) {
  return recentMoves(moves, now).some((m) => m.was.some((p) => p.key !== key && x >= p.left && x <= p.right && y >= p.top && y <= p.bottom));
}
const LINK_WORDS = { live: "Live", waiting: "Lost", closed: "Closed", connecting: "Connecting" };
const PHONE = "(max-width: 699px), (max-width: 999px) and (max-height: 499px)";
const NARROW = "(max-width: 1199px)";
function start() {
  try {
    tongue = tongueOf(localStorage.getItem("anyway-route-language"), navigator.languages);
  } catch {
    tongue = tongueOf("", navigator.languages);
  }
  const $ = (id) => document.getElementById(id);
  const ui = {
    link: $("link"),
    linkText: $("link-text"),
    linkWho: $("link-who"),
    linkSign: $("link-sign"),
    linkSpoken: $("link-spoken"),
    linkPanel: $("link-panel"),
    line: $("line"),
    status: $("status"),
    cancel: $("cancel"),
    more: $("more"),
    undo: $("undo"),
    setsGo: $("sets-go"),
    readyGo: $("ready-go"),
    reportGo: $("report-go"),
    setsLine: $("sets-line"),
    direct: $("direct"),
    beside: $("lock-bad"),
    matrix: $("matrix"),
    emptyRouting: $("empty-routing"),
    orphans: $("orphans"),
    clocks: $("clocks"),
    clocksTools: $("clocks-tools"),
    clocksTrust: $("clocks-trust"),
    clocksForget: $("clocks-forget"),
    alerts: $("alerts"),
    emptyAlerts: $("empty-alerts"),
    events: $("events"),
    eventsCount: $("events-count"),
    emptyEvents: $("empty-events"),
    behind: $("behind"),
    behindText: $("behind-text"),
    behindShow: $("behind-show"),
    settings: $("settings"),
    look: $("look"),
    newer: $("newer"),
    newerShow: $("newer-show"),
    dante: $("dante-out"),
    danteBody: $("dante-body"),
    danteGo: $("dante-go"),
    others: $("others"),
    skipped: $("skipped"),
    stale: $("stale"),
    staleText: $("stale-text"),
    dialog: $("confirm"),
    dialogText: $("confirm-text"),
    dialogYes: $("confirm-yes"),
    dialogNo: $("confirm-no"),
    overview: $("overview"),
    device: $("device"),
    alertsResolved: $("alerts-resolved"),
    alertsTools: $("alerts-tools"),
    alertsAway: $("alerts-away"),
    alertsClear: $("alerts-clear"),
    alertsAcked: $("alerts-acked"),
    alertsAckedList: $("alerts-acked-list"),
    eventsTools: $("events-tools"),
    eventsClear: $("events-clear"),
    lock: $("lock"),
    block: $("matrix-block"),
    side: $("side"),
    focus: $("focus"),
    tabs: $("tabs"),
    views: Object.fromEntries(TABS.map((t) => [t, $(`view-${t}`)])),
    tree: $("tree"),
    ptree: $("ptree"),
    treeSide: $("tree-side"),
    treeTools: $("tree-tools"),
    treePick: $("tree-pick"),
  };
  const pairCode = $("pair-code");
  const showPair = () => {
    if (pairCode.naturalWidth > 0) $("pair").hidden = false;
  };
  if (pairCode) {
    pairCode.addEventListener("load", showPair);
    if (pairCode.complete) showPair();
  }
  const now = () => performance.now();
  const media = (q) => (typeof window.matchMedia === "function" ? window.matchMedia(q) : { matches: false });
  const phoneQ = media(PHONE);
  const narrowQ = media(NARROW);
  const screenNow = () => screenOf(window.innerWidth, window.innerHeight);
  let screen = screenNow();
  let standing = 0;
  let tabsShape = "";
  let alertsSig = "";
  let clocksSig = "";
  let network = null;
  let view = null;
  let drawQueued = false;
  const folded = new Set(load());
  let shape = "";
  let rows = new Map();
  let cols = new Map();
  function load() {
    try {
      const v = JSON.parse(localStorage.getItem("anyway-route-folded") || "[]");
      return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
    } catch {
      return [];
    }
  }
  function save() {
    keep("anyway-route-folded", JSON.stringify([...folded]));
  }
  function kept(name) {
    try {
      return localStorage.getItem(name);
    } catch {
      return null;
    }
  }
  function keep(name, value) {
    try {
      if (localStorage.getItem(name) !== value) localStorage.setItem(name, value);
    } catch {
    }
  }
  let lock = null;
  let mode = null;
  let lockIs = { word: "", bad: "", quiet: "", hint: "", planned: false, off: false, failed: false };
  let marks = new Map();
  let listOpen = false;
  const live = () => network.peer(network.homeKey)?.link.state === "live" && !network.checking;
  const lockDo = (what, words = "", more = "", down = now()) => (lock ? lock.act(what, words, more, down, now(), live()) : "");
  const clockNow = () => minuteIn(Date.now());
  let locEdit = null;
  let pickAsked = null;
  const SINCE = "it changed since";
  const pickStands = (q, p) => {
    const s = p && !p.endpointsStale && engineId(p) === q.who && sendsOf(p).find((x) => x.id === q.id);
    return Boolean(s) && s.name === q.name && s.inputs[q.k - 1] === q.was;
  };
  const applyScreen = () => document.body.classList.toggle("phone", screen === "phone");
  applyScreen();
  function drawLock() {
    const read = lock && view ? lock.on("state", view.core, "", "", now(), live()) : "";
    if (!read) return;
    const [[m, word, bad, quiet, done, hint], planned, off, failed, list] = JSON.parse(read);
    lockIs = { word, bad, quiet, hint, planned, off, failed };
    if (done) told = ["", done];
    if (m !== mode) {
      mode = m;
      document.body.classList.toggle("locked", m === "locked");
      ui.focus.disabled = m === "locked";
      if (m === "locked") {
        locEdit = null;
        pickAsked = null;
        if (ui.dialog?.open) ui.dialog.close("");
        for (const i of ui.device.querySelectorAll("input.edit")) if (i.value !== i.dataset.was) i.value = i.dataset.was;
        if (ui.device.contains(document.activeElement)) document.activeElement.blur();
      }
      queueDraw();
    }
    if (!holding) text(ui.lock, word);
    ui.lock.className = `lock ${planned ? "take" : m}`;
    attr(ui.lock, "aria-disabled", off ? "true" : null);
    attr(ui.lock, "title", planned ? (off ? bad : null) : m === "locked" ? "Locked: a tap looks" : quiet);
    ui.lock.hidden = false;
    text(ui.beside, bad);
    ui.beside.title = bad;
    clearTimeout(greyTimer);
    if (off) greyTimer = setTimeout(beat, 250);
    const was = marks;
    marks = new Map(list.map(([row, col, kind, words]) => [crossKey(row, col), [kind, words, row, col]]));
    for (const [k, [kind, , row, col]] of was) if (!marks.has(k)) paintMark(row, col, null, kind);
    for (const [k, [kind, words, row, col]] of marks) {
      paintMark(row, col, kind, words);
      if (kind === "refused" && was.get(k)?.[0] !== kind) {
        flipped.set(k, now());
        settling();
      }
    }
    const kept = lockDo("saved");
    if (kept !== keptEdits) keepEdits(kept);
    drawLine();
  }
  function paintMark(row, col, kind, words) {
    const b = table.rows.get(row)?.crossings.find((x) => x[1] === col)?.[0];
    if (!b) return;
    attr(b, "data-kind", kind ?? routeAt(row, col)?.kind);
    attr(b, "aria-label", kind ? `${b.title}, ${words}` : b.title);
  }
  let keptEdits = "";
  let greyTimer = 0;
  function keepEdits(v) {
    keptEdits = v;
    try {
      sessionStorage.setItem("anyway-route-edits", v);
    } catch {
    }
  }
  const HOLD_DIRECT_MS = 600;
  let holding = null;
  const madeAtTime = (ev) => {
    const ago = new Event("x").timeStamp - ev.timeStamp;
    return now() - (ago > 0 && ago < 2000 ? ago : 0);
  };
  const listSeen = () => listOpen && !lockIs.planned && lockDo("opened");
  function lockDown(ev) {
    if (holding || !lock) return;
    listSeen();
    const h = { id: ev.pointerId, at: madeAtTime(ev), stamp: ev.timeStamp, word: lockIs.word, fired: false, timers: [] };
    holding = h;
    const after = (f, at) => h.timers.push(setTimeout(f, at - now()));
    let due = now() + HOLD_DIRECT_MS;
    const held = () => {
      if (now() > due + 100) return after(held, (due = now() + 100));
      h.fired = true;
      letGo(lockDo("hold", "", "", h.at));
    };
    after(held, due);
    after(() => {
      if (mode === "direct" || lockIs.planned) return;
      ui.lock.append(el("span", "fill", "Direct"));
      say("Keep holding: each press switches at once");
    }, now() + 120);
  }
  function letGo(words = "") {
    for (const t of holding?.timers ?? []) clearTimeout(t);
    if (!holding?.fired) holding = null;
    ui.lock.querySelector(".fill")?.remove();
    say(words);
    drawLock();
    if (holding) text(ui.lock, lockIs.word);
    drawTrace();
  }
  function lockUp(on) {
    const h = holding;
    if (!h) return;
    if (h.fired) holding = null;
    else if (!on) letGo();
    else if (on.timeStamp - h.stamp >= HOLD_DIRECT_MS) letGo(lockDo("hold", "", "", h.at));
    else pressLock(h.word, h.at);
  }
  function pressLock(word, at) {
    const take = lockDo("press", word, "", at) === "take";
    listOpen = false;
    letGo(take ? `${word} …` : "");
    if (!take) return;
    const asTheyAre = (key) => {
      const all = [key, ...lockDo("devices", key).split("\n")].map((k) => network.peer(k)?.snapshot()).filter(Boolean);
      return JSON.parse(lock.plan(JSON.stringify(all.map(peerSnapshot)), key));
    };
    const number = crypto.getRandomValues(new Uint8Array(8));
    const apart = new Set();
    const asOneCall = (key, number) => {
      const peer = network.peer(key);
      if (!peer || peer.routes === null || apart.has(key) || peer.unsupported.has("take") || !view || !needRest()) return null;
      const all = [key, ...lockDo("devices", key).split("\n")].map((k) => network.peer(k)?.snapshot()).filter(Boolean);
      const bytes = lock.call(view.core, JSON.stringify(all.map(peerSnapshot)), key, number);
      if (!bytes.length) return null;
      const op = { method: "Take", args: [bytes] };
      op.got = (answer) => {
        if (takeUnheard(answer)) return apart.add(key) && "apart";
        op.nothing = !lock.answer(key, answer, clockNow());
      };
      return { ops: [op] };
    };
    for (const key of lockDo("devices").split("\n")) {
      network
        .edit(key, () => asOneCall(key, number) ?? asTheyAre(key), "take")
        .then(
          () => "",
          (e) => refusalText(e && e.message),
        )
        .then((why) => {
          lockDo("answered", `${key}\n${clockNow()}`, why);
          if (!lockDo("devices")) say("");
          draw();
          if (lockIs.failed && !lockDo("devices")) listOpen = true;
          queueDraw();
        });
    }
  }
  ui.lock.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    ui.lock.setPointerCapture(ev.pointerId);
    lockDown(ev);
  });
  const onLock = (ev) => {
    const b = ui.lock.getBoundingClientRect();
    return ev.clientX > b.left - 12 && ev.clientX < b.right + 12 && ev.clientY > b.top - 14 && ev.clientY < b.bottom + 14;
  };
  for (const type of ["pointermove", "pointerup", "pointercancel"]) {
    document.addEventListener(type, (ev) => {
      if (!holding || ev.pointerId !== holding.id) return;
      const on = type !== "pointercancel" && onLock(ev);
      if (type !== "pointermove") lockUp(on && ev);
      else if (!on && !holding.fired) letGo();
    });
  }
  ui.lock.addEventListener("blur", () => lockUp());
  ui.lock.addEventListener("contextmenu", (ev) => ev.preventDefault());
  ui.lock.addEventListener("click", (ev) => {
    if (ev.detail !== 0) return;
    listSeen();
    pressLock(lockIs.word, madeAtTime(ev));
  });
  document.addEventListener(
    "keydown",
    (ev) => {
      const acts = ["Enter", "Escape"].includes(ev.key) || (ev.key !== "Tab" && ev.target.matches?.('select[data-key], select[data-edit]:not([data-edit^="new"])'));
      if (ev.repeat && acts) drop(ev);
    },
    true,
  );
  for (const type of ["keydown", "keyup"]) {
    ui.lock.addEventListener(type, (ev) => {
      const down = type === "keydown";
      if ((ev.key !== " " && ev.key !== "Enter") || (down && (ev.ctrlKey || ev.metaKey))) return;
      ev.preventDefault();
      if (!down) lockUp(ev);
      else if (!ev.repeat) lockDown(ev);
    });
  }
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "Enter" || !(ev.ctrlKey || ev.metaKey) || !lockIs.planned || ui.dialog?.open) return;
    if (ev.target.matches?.("input, textarea")) return;
    ev.preventDefault();
    pressLock(lockIs.word, madeAtTime(ev));
  });
  const leave = () => {
    lockDo("away");
    drawLock();
  };
  document.addEventListener("visibilitychange", () => document.hidden && leave());
  window.addEventListener("pagehide", leave);
  const beat = (ev) => {
    const ended = lockDo("beat", "", "", Date.now());
    if (ended) say("");
    if (!ended && (ev || mode === "locked")) return;
    const was = JSON.stringify(lockIs);
    drawLock();
    if (JSON.stringify(lockIs) !== was) drawTrace();
  };
  setInterval(beat, 1000);
  for (const type of ["pointerdown", "keydown", "click"]) document.addEventListener(type, beat, true);
  ui.device.addEventListener("input", () => lockDo("pressed"));
  const toLock = () => ui.lock.focus({ preventScroll: true });
  const cancelEdits = () => {
    say(lockDo("cancel"));
    drawLock();
    drawTrace();
    toLock();
  };
  ui.cancel.addEventListener("click", cancelEdits);
  function undoTake() {
    const all = lockDo("undoing").split("\n");
    const number = crypto.getRandomValues(new Uint8Array(8));
    const parts = [];
    for (let i = 0; i + 1 < all.length; i += 2) {
      const [key, id] = [all[i], all[i + 1]];
      let is = { applied: false, since: 0, not: 0 };
      const op = { method: "Take", args: [takeOfSet(number, id)], got: (answer) => (op.nothing = !(is = takeAnswer(answer)).applied) };
      const name = network.peer(key)?.identity?.name ?? key;
      parts.push(network.edit(key, () => ({ ops: [op] }), "undo").then(() => ({ ...is, why: "" }), (e) => ({ ...is, why: `${name}: ${refusalText(e?.message)}` })));
    }
    listOpen = false;
    say("Undo …");
    draw();
    Promise.all(parts).then((done) => {
      const sum = (k) => done.reduce((n, d) => n + d[k], 0);
      const words = [done.some((d) => d.applied) ? "Undone" : "Not undone"];
      if (sum("since")) words.push(`${sum("since")} changed since`);
      if (sum("not")) words.push(`${sum("not")} not available`);
      say([...words, ...done.map((d) => d.why).filter(Boolean)].join(" · "));
      draw();
    });
  }
  ui.undo.addEventListener("click", undoTake);
  ui.more.addEventListener("click", () => {
    listOpen = true;
    lockDo("opened");
    drawLock();
    drawTrace();
    look();
    pageMoves = [];
  });
  ui.direct.addEventListener("click", () => {
    say(lockDo("hold"));
    drawLock();
    toLock();
  });
  $("trace-close").addEventListener("click", () => (traced === null && setsAt === null && lockIs.planned ? cancelEdits() : closeTrace()));
  ui.lock.addEventListener("mousedown", (ev) => ev.preventDefault());
  const screenChanged = () => {
    const to = screenNow();
    if (to === screen) return;
    screen = to;
    applyScreen();
    queueDraw();
  };
  const book = loadAlertBook(kept("anyway-route-alerts"));
  let trusted = trustedLeaders.read(kept("anyway-route-trusted-leaders"));
  const alarmsSeen = new Map();
  let ackedOpen = false;
  let cutoffs = (() => {
    try {
      return readCutoffs(JSON.parse(kept("anyway-route-events-cleared") || "{}"));
    } catch {
      return {};
    }
  })();
  let told = ["", ""];
  let toldAt = -Infinity;
  const own = {};
  const joins = new Map();
  const say = (t, strong = "") => {
    told = [strong, t];
    toldAt = now();
    drawLine();
  };
  const onMatrix = () => !deviceRoute(location.hash) && tabOf(location.hash) === "matrix";
  function drawLine() {
    const soon = lockIs.quiet.startsWith("Locks in");
    const broken = joins.size && !soon && now() - toldAt > 8000 ? (own.networks?.fault() ?? "") : "";
    const [strong, t] = lockIs.bad || broken ? ["", lockIs.bad || broken] : !soon && (told[0] || told[1]) ? told : ["", lockIs.quiet || (onMatrix() ? lockIs.hint : "")];
    if (ui.status.title !== strong + t || (ui.status.firstElementChild === null) !== (strong === "")) {
      ui.status.replaceChildren(...(strong ? [el("b", "", strong)] : []), t);
      ui.status.title = strong + t;
    }
    ui.status.classList.toggle("bad", lockIs.bad !== "" || broken !== "");
    ui.cancel.hidden = !lockIs.planned || listIn === "panel";
    const list = lockIs.planned || lockIs.failed;
    ui.more.hidden = listIn === "panel" || !list;
    ui.direct.hidden = list || mode !== "edit";
    ui.setsGo.hidden = !lock || !(network.peers.size && [...network.peers.values()].some((p) => p.routes != null));
    ui.readyGo.hidden = !lock;
    ui.undo.hidden = lockIs.planned || lockDo("undo") === "";
    ui.setsLine.hidden = ui.setsGo.hidden || screen !== "phone" || list || !onMatrix();
    if (!ui.setsLine.hidden && ui.status.scrollWidth > ui.status.clientWidth) ui.setsLine.hidden = true;
  }
  let words = null;
  const inWords = (t) => (words ? words.say(t) : t);
  const text = (el, t) => {
    const v = inWords(t ?? "");
    if (el.textContent !== v) el.textContent = v;
  };
  const attr = (el, name, v) => {
    if (v === null || v === undefined) el.removeAttribute(name);
    else if (el.getAttribute(name) !== (v = inWords(v))) el.setAttribute(name, v);
  };
  const el = (tag, cls, t) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (t !== undefined) e.textContent = inWords(t);
    return e;
  };
  let soonTimer = 0;
  let drawnAt = -Infinity;
  function queueSoon() {
    if (drawQueued || soonTimer) return;
    soonTimer = setTimeout(queueDraw, Math.max(0, drawnAt + SLOW_DRAW_MS - performance.now()));
  }
  function queueDraw() {
    clearTimeout(soonTimer);
    soonTimer = 0;
    if (drawQueued) return;
    drawQueued = true;
    requestAnimationFrame(() => {
      drawQueued = false;
      draw();
    });
  }
  function indexOf(v) {
    if (v._index) return v._index;
    const sends = new Map(v.sends.map((d) => [d.key, d]));
    const groups = new Map();
    const rowChannels = new Map();
    for (const d of v.sends) {
      for (const g of d.groups) {
        groups.set(`${d.key}${SEP}${g.key}`, g);
        for (const c of g.channels) rowChannels.set(c.key, c);
      }
    }
    const receives = new Map(v.receives.map((d) => [d.key, d]));
    const blocks = new Map();
    const colChannels = new Map();
    for (const d of v.receives) {
      for (const b of d.blocks) {
        blocks.set(b.key, b);
        for (const c of b.channels) colChannels.set(c.key, c);
      }
    }
    v._index = { sends, groups, rowChannels, receives, blocks, colChannels };
    return v._index;
  }
  function columnsOf(v) {
    const ix = indexOf(v);
    const where = new Map();
    for (const l of v.receiveLocations) for (const k of l.devices) where.set(k, { key: l.key, name: l.name });
    const list = JSON.parse((v.focused ?? v.core).columns(JSON.stringify([...folded]))).map((c) => {
      if (c.type === "location") {
        return { key: c.key, location: true, loc: { key: c.key.slice(2), name: c.name }, name: c.name, device: null, fold: c.fold.map((k) => ix.colChannels.get(k)), block: null };
      }
      const device = ix.receives.get(c.device);
      const loc = where.get(c.device) ?? { key: "", name: "" };
      if (c.type === "empty") return { key: c.key, device, loc, block: null, empty: true };
      const fold = c.fold && c.fold.map((k) => ix.colChannels.get(k));
      if (c.type === "folded") return { key: c.key, device, loc, fold, block: null };
      if (c.type === "more") return { key: c.key, device, loc, fold, block: null, more: c.count, open: c.open };
      return { key: c.key, device, loc, block: ix.blocks.get(c.block), ch: ix.colChannels.get(c.key) };
    });
    const last = list.at(-1);
    if (danteAble(v) && !v.focus && last && !(last.location && last.name === DANTE_OUT)) {
      const loc = !v.byLocation || last.loc.name === DANTE_OUT ? last.loc : { key: "add", name: DANTE_OUT };
      list.push({ key: "add", name: DANTE_OUT, add: true, empty: true, device: null, loc, block: null });
    }
    let before = null;
    for (const c of list) {
      if (!before || before.loc.key !== c.loc.key) c.edge = "bl-loc";
      else if (before.device !== c.device) c.edge = "bl-dev";
      else if (before.block !== c.block) c.edge = "bl-grp";
      else c.edge = "";
      before = c;
    }
    return list;
  }
  function rowsOf(v) {
    const ix = indexOf(v);
    const channels = (keys) => (keys ? keys.map((k) => ix.rowChannels.get(k)) : null);
    const list = JSON.parse((v.focused ?? v.core).rows(JSON.stringify([...folded]))).map((r) => {
      if (r.type === "location") return { type: "location", key: r.key, name: r.name, fold: channels(r.fold) };
      if (r.type === "device") {
        const d = ix.sends.get(r.device);
        const at = { place: d ? d.place : "", located: d ? d.located : "" };
        if (r.note) return { type: "device", key: r.key, device: r.device, name: r.name, ...at, note: r.note, noteTitle: r.noteTitle, fold: null };
        return { type: "device", key: r.key, device: r.device, name: r.name, ...at, fold: channels(r.fold) };
      }
      const group = ix.groups.get(`${r.device}${SEP}${r.group}`);
      if (r.type === "group") return { type: "group", key: r.key, device: r.device, group, fold: channels(r.fold) };
      return { type: "channel", key: r.key, device: r.device, group, ch: ix.rowChannels.get(r.key) };
    });
    return joins.size && own.networks ? own.networks.rows(v, list, folded, v.focused ? JSON.parse(v.focused.rows("[]")) : null) : list;
  }
  function routeAt(rowKey, colKey) {
    const m = view.routes.get(rowKey);
    return m ? (m.get(colKey) ?? null) : null;
  }
  function foldButton(key, label, title) {
    const b = el("button", "fold");
    b.type = "button";
    b.dataset.fold = key;
    b.setAttribute("aria-expanded", folded.has(key) ? "false" : "true");
    b.append(el("span", "chev", folded.has(key) ? "▸" : "▾"), el("span", "fold-name", label));
    if (title) b.title = title;
    return b;
  }
  function nameParts(name, place) {
    return place ? [el("span", "pre", `${place} / `), name] : [name];
  }
  function deviceHead(key, label, href, place = "", located = "") {
    const b = el("button", "fold");
    b.type = "button";
    b.dataset.fold = key;
    b.setAttribute("aria-expanded", folded.has(key) ? "false" : "true");
    b.setAttribute("aria-label", `${folded.has(key) ? "Unfold" : "Fold"} ${label}`);
    b.append(el("span", "chev", folded.has(key) ? "▸" : "▾"));
    const name = el(href ? "a" : "span", href ? "dev fold-name" : "fold-name");
    name.append(...nameParts(label, place));
    if (located) name.title = `${located} / ${label}`;
    if (href) name.href = href;
    return [b, name];
  }
  function noteOf(note, title, href, cls) {
    if (!title || !href) return el("span", cls, note);
    const a = el("a", `${cls} hint`.trim(), note);
    a.href = href;
    a.title = title;
    return a;
  }
  function deviceName(label, href, place = "", located = "") {
    const name = el(href ? "a" : "span", href ? "dev fold-name alone" : "fold-name alone");
    name.append(...nameParts(label, place));
    if (located) name.title = `${located} / ${label}`;
    if (href) name.href = href;
    return name;
  }
  function rowDeviceHref(v, key) {
    if (v.receives.some((d) => d.key === key)) return deviceHash("engine", key);
    const host = `\u0002host${SEP}`;
    if (key.startsWith(host) && key.length > host.length) return deviceHash("host", key.slice(host.length));
    return null;
  }
  function headName(...parts) {
    const h = el("span", "dh");
    h.append(...parts);
    return h;
  }
  let headSizes = null;
  const levels = new LevelBook();
  let meters = new Map();
  let stripMeters = new Map();
  function meter(key, into = meters, upright = false) {
    const m = el("span", upright ? "lv up" : "lv");
    m.setAttribute("aria-hidden", "true");
    into.set(key, m);
    paintMeter(key);
    return m;
  }
  function paintMeter(key) {
    const code = levels.code(key);
    for (const m of [meters.get(key), stripMeters.get(key)]) {
      if (!m) continue;
      m.dataset.l = code === 0 ? "none" : code === 1 ? "silent" : code === 255 ? "clip" : "on";
      const full = `${((code - 1) * 100) / 12}%`;
      m.style.backgroundSize = code > 1 && code < 255 ? (m.classList.contains("up") ? `100% ${full}` : `${full} 100%`) : "";
    }
  }
  function paintTraceLevels() {
    for (const n of document.querySelectorAll("[data-level-of]")) text(n, `level ${levels.words(n.dataset.levelOf)}`);
  }
  function followLevels() {
    if (network) network.wantLevels(document.hidden ? [] : traced !== null ? TRACE_LEVELS : MATRIX_LEVELS);
  }
  function nameLevel(b) {
    attr(b, "aria-label", `${b.dataset.called}, ${b.dataset.receive ? "receives" : "sends"}: ${levels.words(b.dataset.levelName)}`);
  }
  ui.matrix.addEventListener("focusin", (ev) => {
    const b = ev.target.closest("button[data-level-name]");
    if (b) nameLevel(b);
  });
  setInterval(() => {
    if (document.hidden) return;
    for (const b of ui.matrix.querySelectorAll("button[data-level-name]")) if (b !== document.activeElement) nameLevel(b);
  }, LEVEL_NAMES_MS);
  function levelsChanged(keys) {
    for (const k of keys) paintMeter(k);
  }
  function levelsTold(peer, kind, readings) {
    levelsChanged(levels.take(peer.key, kind, levelKeysOf(peer, kind), readings, performance.now()));
    if (traced !== null) paintTraceLevels();
  }
  const levelKeysMade = new WeakMap();
  function levelKeysOf(peer, kind) {
    let made = levelKeysMade.get(peer);
    if (!made) levelKeysMade.set(peer, (made = {}));
    const of = kind === "sends" ? [peer.endpoints, peer.sendStates] : [peer.ports];
    if (!made[kind] || made[kind].of.some((x, i) => x !== of[i])) made[kind] = { of, keys: levelKeys(peer, kind) };
    return made[kind].keys;
  }
  setInterval(() => {
    levelsChanged(levels.expire(performance.now()));
    if (traced !== null) paintTraceLevels();
  }, LEVELS_STALE_MS / 2);
  ui.matrix.addEventListener("pointerover", (ev) => {
    const th = ev.target.closest("th.rh[data-row]");
    const b = th?.querySelector("button[data-level-name]");
    if (!b) return;
    th.dataset.said ??= th.title;
    th.title = `${th.dataset.said}\nSends: ${levels.words(b.dataset.levelName)}`;
  });
  let table = { head: "", rows: new Map() };
  let placedRows = new Map();
  let placedCols = new Map();
  const gridOf = () => ({ rows: placedRows, cols: placedCols });
  function buildMatrix(v, columns, rowList) {
    const head = JSON.stringify([
      v.byLocation,
      columns.map((c) => [c.key, c.edge, c.location ? c.name : "", c.fold ? 1 : 0, c.empty ? 1 : 0, c.loc.key, c.loc.name, c.device ? [c.device.key, c.device.name, c.device.place, c.device.located, c.empty ? c.device.ready : 0] : 0, c.block ? [c.block.key, c.block.kind, c.block.name, c.block.words] : 0, c.ch ? c.ch.label : c.more ? [c.more, c.open] : ""]),
    ]);
    rows = new Map();
    for (const r of rowList) if (r.type === "channel") rows.set(r.key, r);
    const keyed = new Set(rowList.map((r) => r.key)).size === rowList.length;
    const same = keyed && head === table.head && ui.matrix.tBodies.length === 1;
    if (!same) {
      meters = new Map();
      buildHead(v, columns);
    }
    cols = new Map(columns.map((c) => [c.key, c]));
    const was = same ? table.rows : new Map();
    const now = new Map();
    for (const r of rowList) {
      const text = rowText(v, r);
      const old = was.get(r.key);
      now.set(r.key, old && old.text === text ? old : { text, shows: null, on: table.rows.get(r.key)?.on ?? new Map(), ...buildRow(v, r, columns) });
    }
    const tbody = same ? ui.matrix.tBodies[0] : ui.matrix.appendChild(el("tbody"));
    for (const [key, old] of was) {
      const kept = now.get(key);
      if (kept === old) continue;
      old.tr.remove();
      if (!kept) meters.delete(key);
    }
    let at = tbody.firstChild;
    for (const { tr } of now.values()) {
      if (tr === at) at = at.nextSibling;
      else tbody.insertBefore(tr, at);
    }
    table = { head, rows: now };
    placedRows = new Map([...now].filter(([key]) => rows.has(key)).map(([key, row]) => [key, row.tr]));
    if (!same) placedCols = new Map([...ui.matrix.querySelectorAll("thead th.ch[data-col]")].map((th) => [th.dataset.col, th]));
    if (press) press.redrawn = true;
  }
  function rowText(v, r) {
    const g = r.group;
    return JSON.stringify([
      r.type,
      r.fold ? 1 : 0,
      folded.has(r.key),
      r.name,
      r.note,
      r.noteTitle,
      r.place,
      r.located,
      r.device,
      r.href,
      r.bad,
      r.type === "device" ? rowDeviceHref(v, r.device) : "",
      g ? [g.key, g.kind, g.name, g.detail, g.title, g.missing, g.shared, g.late] : 0,
      r.ch ? [r.ch.key, r.ch.n, r.ch.label, r.ch.input] : 0,
    ]);
  }
  const axes = () => [el("span", "axis", `${WORDS.page_receive} →`), el("span", "axis", `${WORDS.page_send} ↓`)];
  function buildHead(v, columns) {
    const table = ui.matrix;
    const thead = el("thead");
    const h0 = el("tr", "h-loc");
    const h1 = el("tr", "h-device");
    const h2 = el("tr", "h-block");
    const h3 = el("tr", "h-channel");
    const corner = (cls, ...words) => {
      const th = el("th", `corner ${cls}`);
      th.append(...words);
      return th;
    };
    h0.append(corner("c0"));
    h1.append(corner("c1"));
    h2.append(corner("c2"));
    h3.append(corner("c3", ...axes(), el("span", "sent", WORDS.page_level_sent)));
    const runs = (list, same) => {
      const out = [];
      for (const c of list) {
        const last = out[out.length - 1];
        if (last && same(last[0], c)) last.push(c);
        else out.push([c]);
      }
      return out;
    };
    const withEdge = (th, c) => {
      if (c.edge) th.classList.add(c.edge);
      return th;
    };
    for (const inLoc of runs(columns, (a, b) => a.loc.key === b.loc.key)) {
      const first = inLoc[0];
      if (first.location) {
        const th = withEdge(el("th"), first);
        th.title = `${first.name}: folded`;
        const b = foldButton(first.key, "");
        b.querySelector(".fold-name").remove();
        b.setAttribute("aria-label", `Unfold ${first.name}`);
        th.append(b);
        h0.append(th);
        const nm = el("th", "locname");
        nm.title = first.name;
        nm.append(el("span", "vb", first.name));
        h1.append(nm);
        h2.append(withEdge(el("th", "blk"), first));
        const ch = withEdge(el("th", "ch folded"), first);
        ch.dataset.col = first.key;
        h3.append(ch);
        continue;
      }
      const lh = el("th");
      lh.colSpan = inLoc.length;
      lh.scope = "colgroup";
      if (v.byLocation) {
        lh.title = first.loc.name;
        lh.classList.toggle("onend", nameOnEnd(first.loc.name, inLoc.length));
        lh.append(first.add ? el("span", "fold-name", first.loc.name) : foldButton(`c:${first.loc.key}`, first.loc.name, first.loc.name));
      }
      h0.append(lh);
      for (const inDev of runs(inLoc, (a, b) => a.device === b.device)) {
        const c0 = inDev[0];
        const d = c0.device;
        const th = withEdge(el("th", "device"), c0);
        if (c0.add) {
          if (!v.byLocation) th.append(headName(el("span", "fold-name", DANTE_OUT)));
          const foot = withEdge(el("th", "ch"), c0);
          foot.dataset.col = `e:${c0.key}`;
          const b = el("button", "name add", "+");
          b.type = "button";
          b.setAttribute("aria-label", "Add Dante output block");
          foot.append(b);
          h1.append(th);
          h2.append(withEdge(el("th", "blk"), c0));
          h3.append(foot);
          continue;
        }
        th.colSpan = inDev.length;
        th.scope = "colgroup";
        th.dataset.engine = d.key;
        if (c0.empty) {
          th.append(headName(deviceName(d.name, deviceHash("engine", d.key), d.place, d.located)));
          h1.append(th);
          const a = withEdge(el("th", "blk"), c0);
          a.append(el("span", "b", NONE));
          a.title = d.ready ? `${d.name}: no outputs, no sends` : `${d.name}: being read`;
          const b = withEdge(el("th", "ch"), c0);
          b.dataset.col = `e:${d.key}`;
          h2.append(a);
          h3.append(b);
          continue;
        }
        th.append(headName(...deviceHead(`c:${d.key}`, d.name, d.dante ? deviceHash("block", d.uid) : deviceHash("engine", d.key), d.place, d.located)));
        h1.append(th);
        if (c0.fold && !c0.more) {
          const a = withEdge(el("th", "blk"), c0);
          const b = withEdge(el("th", "ch folded"), c0);
          b.dataset.col = c0.key;
          h2.append(a);
          h3.append(b);
          continue;
        }
        for (const inBlock of runs(inDev, (a, b) => a.block === b.block)) {
          const blk = inBlock[0].block;
          if (!blk) {
            const { key, more, open } = inBlock[0];
            const b = el("button", "fold more");
            b.type = "button";
            b.dataset.fold = key;
            b.setAttribute("aria-expanded", String(open));
            b.title = `${open ? "Fold" : "Unfold"} ${more} more ${more === 1 ? "output" : "outputs"} of ${d.name}`;
            b.setAttribute("aria-label", b.title);
            b.append(el("span", "chev", open ? "▾" : "▸"), String(more));
            const foot = withEdge(el("th", "ch folded"), inBlock[0]);
            foot.dataset.col = key;
            foot.append(b);
            h2.append(withEdge(el("th", "blk"), inBlock[0]));
            h3.append(foot);
            continue;
          }
          const th2 = withEdge(el("th", "blk"), inBlock[0]);
          if (blk.name) th2.append(el("span", "vb", blk.name));
          th2.colSpan = inBlock.length;
          th2.scope = "colgroup";
          th2.classList.toggle("gone", blk.gone);
          if (blk.words) th2.title = blk.gone || !blk.name ? blk.words : `${blk.name}: ${blk.words}`;
          h2.append(th2);
          for (const c of inBlock) {
            const th3 = withEdge(el("th", "ch"), c);
            th3.scope = "col";
            th3.dataset.col = c.ch.key;
            th3.title = d.dante ? c.ch.label : `${d.name} · ${c.ch.label}`;
            const nm = el("button", "name v", c.ch.short);
            nm.setAttribute("aria-label", c.ch.label);
            nm.type = "button";
            nm.dataset.receive = c.key;
            nm.dataset.called = c.ch.label;
            nm.dataset.levelName = c.key;
            th3.append(meter(c.key, meters, true), nm);
            h3.append(th3);
          }
        }
      }
    }
    thead.append(h0, h1, h2, h3);
    headSizes?.disconnect();
    if (typeof ResizeObserver === "function") {
      headSizes = new ResizeObserver(() => {
        table.style.setProperty("--h0", `${h0.getBoundingClientRect().height}px`);
        table.style.setProperty("--h1", `${h1.getBoundingClientRect().height}px`);
        table.style.setProperty("--h2", `${h2.getBoundingClientRect().height}px`);
      });
      headSizes.observe(h0);
      headSizes.observe(h1);
      headSizes.observe(h2);
    }
    table.replaceChildren(thead);
  }
  function buildRow(v, r, columns) {
    const width = columns.length;
    const crossings = [];
    const kind = r.type === "location" ? "loc" : r.type;
    const tr = el("tr", `${kind}${r.fold ? " folded" : ""}${r.net ? " net" : ""}`);
    const th = el("th", "rh");
    th.scope = r.type === "location" ? "rowgroup" : "row";
    if (r.type === "location") {
      th.title = r.name;
      th.append(foldButton(r.key, r.name, r.name));
      if (r.note) th.append(noteOf(r.note, r.noteTitle, r.href, r.bad ? "detail red" : "detail"));
    } else if (r.type === "device") {
      if (r.note) {
        th.append(deviceName(r.name, r.href ?? rowDeviceHref(v, r.device), r.place, r.located), noteOf(r.note, r.noteTitle, rowDeviceHref(v, r.device), "detail"));
      } else th.append(...deviceHead(r.key, r.name, rowDeviceHref(v, r.device), r.place, r.located));
      th.classList.toggle("missing", r.device === NOT_FOUND);
    } else if (r.type === "group") {
      const g = r.group;
      const b = foldButton(r.key, g.name, g.title);
      if (g.detail) b.append(el("span", "detail", g.detail));
      if (g.shared) b.append(el("span", "flag", "≡"));
      th.append(b);
      if (g.late) th.append(el("span", "late", g.late));
      tr.dataset.kind = g.kind;
    } else {
      const nm = el("button", "name label");
      nm.append(el("span", "n", r.ch.label), r.ch.input);
      nm.type = "button";
      nm.dataset.send = r.key;
      nm.dataset.levelName = r.ch.key;
      nm.dataset.called = [r.ch.label, r.ch.input].filter(Boolean).join(" ");
      th.append(nm);
      th.title = `${r.group.name} · channel ${r.ch.n}${r.ch.input ? ` · ${r.ch.input}` : ""}`;
      th.dataset.row = r.key;
      th.append(meter(r.ch.key));
    }
    tr.append(th);
    if (r.type !== "channel" && !r.fold) {
      const td = el("td", "rule");
      td.colSpan = Math.max(1, width);
      tr.append(td);
    } else {
      for (const c of columns) {
        const td = el("td");
        td.dataset.col = c.key;
        if (c.empty) td.className = "na";
        else if (r.type !== "channel" || c.fold) {
          td.className = "sum";
          td.dataset.rows = r.key;
        } else if (routable(r.ch.row, c.ch.col)) {
          const b = el("button", "x");
          b.type = "button";
          b.dataset.row = r.key;
          b.dataset.col = c.key;
          td.append(b);
          crossings.push([b, c.key]);
        } else td.className = "na";
        if (c.edge) td.classList.add(c.edge);
        tr.append(td);
      }
    }
    return { tr, crossings };
  }
  const strip = el("div", "strip");
  strip.setAttribute("aria-hidden", "true");
  const STRIP = 108;
  let stripSig = "";
  let touched = "";
  function drawStrip(columns, on) {
    strip.hidden = !on;
    if (!on) return;
    if (!strip.isConnected) ui.matrix.before(strip);
    const corner = ui.matrix.querySelector("thead th.corner")?.getBoundingClientRect().width ?? 0;
    const runs = [];
    for (const c of columns) {
      const key = c.device ? c.device.key : c.key;
      const w = placedCols.get(c.empty ? `e:${key}` : c.key)?.getBoundingClientRect().width ?? 0;
      if (runs.at(-1)?.key !== key) runs.push({ key, name: c.device ? c.device.name : c.name, w: 0, list: [] });
      runs.at(-1).w += w;
      runs.at(-1).list.push([c, w]);
    }
    const sig = JSON.stringify([corner, runs.map((r) => [r.key, r.name, r.list.map(([c, w]) => [c.key, w])])]);
    if (sig === stripSig) return placeStrip();
    stripSig = sig;
    stripMeters = new Map();
    const box = el("div", "in");
    const sc = el("div", "sc");
    sc.style.width = `${corner}px`;
    sc.append(...axes());
    box.append(sc);
    for (const r of runs) {
      const d = el("div", "d");
      const n = el("div", "ns");
      for (const [c, w] of r.list) {
        const x = el("span");
        x.style.width = `${w}px`;
        if (c.ch) {
          x.dataset.col = c.key;
          x.append(meter(c.key, stripMeters, true), el("span", "v", String(c.device.dante ? c.ch.n : c.ch.short)));
        }
        n.append(x);
      }
      const nm = el("div", "nm");
      nm.append(el("span", "vb", r.name));
      nm.firstChild.style.maxWidth = `${Math.max(0, r.w - 4)}px`;
      d.append(nm, n);
      box.append(d);
    }
    strip.replaceChildren(box);
    placeStrip();
    touch(touched, false);
  }
  const placeStrip = () => {
    const wrap = ui.matrix.parentElement;
    const top = () => Math.max(...[document.querySelector("header.top"), ui.line].map((e) => e.getBoundingClientRect().bottom));
    const under = strip.hidden ? 0 : Math.max(0, Math.round(top() - wrap.getBoundingClientRect().top));
    strip.style.top = `${under}px`;
    strip.classList.toggle("on", !strip.hidden && wrap.scrollTop + under >= (ui.matrix.tHead?.offsetHeight ?? Infinity) - STRIP);
  };
  for (const of of [ui.matrix.parentElement, window]) of.addEventListener("scroll", placeStrip, { passive: true });
  strip.addEventListener("click", (ev) => {
    const x = ev.target.closest("[data-col]") ?? ev.target.closest(".d")?.querySelector("[data-col]");
    if (x) touch(x.dataset.col, true);
  });
  function touch(col, tell) {
    touched = col;
    for (const x of strip.querySelectorAll("[data-col]")) x.classList.toggle("at", x.dataset.col === col);
    for (const d of strip.querySelectorAll(".d")) d.classList.toggle("at", d.querySelector(".at") !== null);
    const w = tell && view ? JSON.parse(view.core.columnWords(col)) : null;
    if (w) say(w[1], w[0]);
  }
  function updateMatrix(columns, rowList) {
    const at = performance.now();
    for (const [k, m] of mine) if (m.until < at) mine.delete(k);
    for (const [k, when] of flipped) if (at - when >= PRESS_SETTLE_MS) flipped.delete(k);
    for (const [k, when] of ownSeen) if (at - when >= 60_000) ownSeen.delete(k);
    const engines = new Map(columns.filter((c) => c.device).map((c) => [c.key, deviceOf(c)]));
    const usable = (d) => d.ready && !d.pending;
    const across = JSON.stringify([table.head, columns.map((c) => (c.fold ? c.fold.map((x) => x.key) : 0)), [...engines.values()].map(usable)]);
    const changed = [];
    for (const r of rowList) {
      if (!r.ch && !r.fold) continue;
      const under = (r.ch ? [r.ch] : r.fold).map((c) => c.key);
      const routed = under.filter((k) => view.routes.has(k)).map((k) => [k, view.routesRead[k]]);
      const row = table.rows.get(r.key);
      const shows = `${r.ch ? "" : under.join("\u0002")}\u0003${routed.length ? JSON.stringify(routed) : ""}`;
      if (row.across === across && row.shows === shows) continue;
      Object.assign(row, { across, shows });
      changed.push([r, row]);
    }
    if (changed.length) drawCells(columns, changed, engines, usable, at);
    if (madeShown) for (const th of ui.matrix.querySelectorAll("th.made")) th.classList.remove("made");
    madeShown = madeAt !== null;
    if (madeAt) {
      for (const th of ui.matrix.querySelectorAll("th.rh[data-row], th.ch[data-col]")) {
        if (th.dataset.row === madeAt.row || th.dataset.col === madeAt.col) th.classList.add("made");
      }
    }
    for (const th of ui.matrix.querySelectorAll("th.device")) {
      const d = view.receives.find((x) => x.key === th.dataset.engine);
      if (!d) continue;
      th.classList.toggle("busy", Boolean(d.pending));
      th.classList.toggle("lost", !d.reachable);
      const facts = [`${d.located} / ${d.name}`];
      if (!d.reachable) facts.push("not reachable");
      else if (!d.ready) facts.push("being read");
      if (d.pending) facts.push(`${d.pending}…`);
      if (d.error) facts.push(`not done: ${d.error}`);
      for (const l of d.links) facts.push(`${l.words} ${l.name}: ${l.detail}`);
      th.title = facts.join("\n");
    }
  }
  function drawCells(columns, changed, engines, usable, at) {
    const colAt = new Map(columns.map((x, i) => [x.key, i]));
    const channelKeys = (list) => JSON.stringify(list.map((x) => (x.ch ? x.key : "")));
    const labels = JSON.parse(view.core.labels(channelKeys(changed.map(([r]) => r)), channelKeys(columns)));
    changed.forEach(([{ key: rk }, row], i) => {
      const on = new Map();
      for (const [b, ck] of row.crossings) {
        const route = routeAt(rk, ck);
        const was = row.on.get(ck);
        on.set(ck, route !== null);
        if (was !== undefined && was !== (route !== null)) {
          const key = crossKey(rk, ck);
          if (mine.get(key)?.on === (route !== null)) {
            mine.delete(key);
            ownSeen.set(key, at);
          } else {
            flipped.set(key, at);
            settling();
          }
        }
        attr(b, "data-kind", route ? route.kind : null);
        attr(b, "aria-pressed", route ? "true" : "false");
        attr(b, "aria-disabled", usable(engines.get(ck)) ? null : "true");
        const x = labels[i]?.[colAt.get(ck)];
        if (x) {
          attr(b, "aria-label", x[0]);
          attr(b, "title", x[0]);
          b.parentElement?.classList.toggle("own", x[1]);
        }
      }
      row.on = on;
    });
    const under = (list) => JSON.stringify(list.map((x) => (x.ch ? [x.ch] : (x.fold ?? [])).map((c) => c.key)));
    const sums = new Map();
    for (const [i, k, problem] of JSON.parse(view.core.summaries(under(changed.map(([r]) => r)), under(columns)))) sums.set(crossKey(changed[i][0].key, columns[k].key), problem);
    for (const [r, { tr }] of changed) {
      for (const td of tr.querySelectorAll("td.sum")) {
        const problem = sums.get(crossKey(r.key, td.dataset.col));
        td.classList.toggle("on", problem !== undefined);
        td.classList.toggle("prob", problem === true);
      }
    }
  }
  function deviceOf(c) {
    return view.receives.find((x) => x.key === c.device.key) ?? { ...c.device, reachable: false, ready: false };
  }
  const tapOf = (target) => JSON.parse(view.core.tap(mode ?? "locked", JSON.stringify(target)));
  function opens(open, opener) {
    if (open.type === "trace") {
      if (["clocks", "alerts"].includes(tabOf(location.hash))) location.hash = "#";
      openTrace(open.from, opener);
    } else if (open.type === "device") openDevice(open.device, open.editable);
    else if (open.type === "clock") {
      if (open.device.startsWith("clock:")) location.hash = clockHash(open.device);
      else openDevice(open.device, false);
    } else if (open.type === "alert") location.hash = "#alerts";
  }
  function clickCell(b) {
    const r = rows.get(b.dataset.row);
    const c = cols.get(b.dataset.col);
    const x = r && c ? JSON.parse(view.core.crossing(mode, r.key, c.key) ?? "null") : null;
    if (!x) return say(MOVED);
    if (phoneQ.matches) touch(c.key, mode === "locked");
    const d = deviceOf(c);
    const what = x.short;
    const t = tapOf({ type: "cell", row: r.key, col: c.key });
    if (t.type === "open") return opens(t.open, b);
    if (t.type === "edit") {
      say(d.pending ? `${what}: ${d.name} is being read; try again in a moment` : lock.on("edit", view.core, r.key, c.key, now(), true));
      drawLock();
      return drawTrace();
    }
    lockDo("pressed");
    if (t.type !== "plan") return say(`${what}: ${t.why || "nothing to do"}`);
    if (!d.reachable) return say(`${what}: ${d.name} is not reachable`);
    if (!d.ready) return say(`${what}: ${d.name} is being read; try again in a moment`);
    if (t.plan.error) return say(`${what}: ${t.plan.error}`);
    const on = routeAt(r.key, c.key) !== null;
    let word = "off";
    const asked = [[crossKey(r.key, c.key), !on]];
    if (!on) {
      word = "on";
      for (const [rk, m] of view.routes) {
        if (rk === r.key || !m.get(c.key)) continue;
        const was = JSON.parse(view.core.crossing(mode, rk, c.key) ?? "null");
        word = `on, takes over from ${was ? was.short.split(" → ")[0] : "another"}`;
        asked.push([crossKey(rk, c.key), false]);
        break;
      }
    }
    if (t.also) word += `, also starts ${t.also}`;
    for (const [k, state] of asked) mine.set(k, { on: state, until: performance.now() + 10_000 });
    const made = network
      .route(t.device, { ...r.ch.row, output: c.ch.col.index }, !on)
      .then(() => {
        showMade(r.key, c.key);
        return word;
      })
      .finally(() => {
        for (const [k, state] of asked) if (mine.get(k)?.on === state) mine.set(k, { on: state, until: performance.now() + 1000 });
      });
    act(what, made);
  }
  const MADE_MS = 2500;
  let madeAt = null;
  let madeShown = false;
  function showMade(row, col) {
    if (madeAt) clearTimeout(madeAt.timer);
    madeAt = {
      row,
      col,
      timer: setTimeout(() => {
        madeAt = null;
        queueDraw();
      }, MADE_MS),
    };
  }
  const MOVED = "The matrix moved as you pressed. Nothing changed; press again.";
  const FLIPPED = "This route changed as you pressed. Nothing changed; press again.";
  const flipped = new Map();
  const mine = new Map();
  const ownSeen = new Map();
  const crossKey = (row, col) => `${row}\u0001${col}`;
  let stood = null;
  let userAt = -Infinity;
  let held = false;
  let scrolls = { viewAt: -Infinity, theirsAt: -Infinity };
  const scrolledBy = () => {
    let x = window.scrollX;
    let y = window.scrollY;
    for (let n = ui.matrix.parentElement; n && n !== document.documentElement; n = n.parentElement) {
      x += n.scrollLeft;
      y += n.scrollTop;
    }
    return { x, y };
  };
  let attend = () => {};
  function look(strict = false) {
    const now = performance.now();
    const was = stood;
    const root = document.documentElement;
    stood = { grid: gridPlaces(ui.matrix, gridOf()), controls: guarded().flatMap(controlPlaces), at: scrolledBy(), view: `${root.clientWidth}x${root.clientHeight}` };
    gridMoves = recentMoves(gridMoves, now);
    pageMoves = recentMoves(pageMoves, now);
    if (!was) return;
    const dx = stood.at.x - was.at.x;
    const dy = stood.at.y - was.at.y;
    const judged = scrollJudge(scrolls, { now, resized: stood.view !== was.view, scrolled: dx !== 0 || dy !== 0, input: held || now - userAt < USER_SCROLL_MS, strict });
    scrolls = judged;
    const users = judged.users;
    let moved = false;
    if (judged.takenBack) {
      gridMoves.push({ at: now, all: true, rows: new Set(), cols: new Set() });
      pageMoves.push({ at: now, was: was.controls });
      if (down) down.moved = true;
      moved = true;
    }
    const m = gridMoved(was.grid, stood.grid, users ? { dx, dy } : null);
    if (m.rows.size || m.cols.size) {
      gridMoves.push({ at: now, all: false, ...m });
      moved = true;
    }
    if (!users && !samePlaces(was.controls, stood.controls)) {
      pageMoves.push({ at: now, was: was.controls });
      if (down) down.moved = true;
      moved = true;
    }
    if (moved) settling();
  }
  function unsettled(b) {
    const now = performance.now();
    if (cellUnsettled(gridMoves, b.dataset.row, b.dataset.col, now)) {
      say(MOVED);
      return true;
    }
    const at = flipped.get(crossKey(b.dataset.row, b.dataset.col));
    if (at !== undefined && now - at < PRESS_SETTLE_MS) {
      say(FLIPPED);
      return true;
    }
    return false;
  }
  const MOVED_PAGE = "The page moved as you pressed. Nothing changed; press again.";
  const mainEl = document.querySelector("main");
  let gridMoves = [];
  let pageMoves = [];
  let down = null;
  let settleTimer = 0;
  let pointerAt = null;
  function settling() {
    document.documentElement.dataset.settling = "1";
    clearTimeout(settleTimer);
    settleTimer = setTimeout(() => {
      delete document.documentElement.dataset.settling;
    }, PRESS_SETTLE_MS);
  }
  const guarded = () => [mainEl, ui.line, ...(listIn === "sheet" ? [sheetEl] : [])];
  const controlOf = (n) => {
    const c = n && n.closest ? n.closest(CONTROLS) : null;
    return c && !c.classList.contains("x") && guarded().some((g) => g.contains(c)) ? c : null;
  };
  const drop = (ev) => {
    ev.stopImmediatePropagation();
    ev.preventDefault();
  };
  document.addEventListener(
    "pointerdown",
    (ev) => {
      attend(ev);
      if (!ev.isPrimary) return;
      look();
      if (ev.pointerType === "mouse") held = true;
      pointerAt = { x: ev.clientX, y: ev.clientY };
      const c = controlOf(ev.target);
      down = { key: c ? controlKey(c) : null, at: ev.target, refused: false, moved: false, held: Boolean(c) };
      const t = ev.target;
      if (!c && t.closest && ui.views.matrix.contains(t) && !t.closest("tbody") && !t.closest(CONTROLS) && recentMoves(gridMoves, performance.now()).length) say(MOVED);
      if (c && otherWasThere(pageMoves, down.key, ev.clientX, ev.clientY, performance.now())) {
        down.refused = true;
        ev.preventDefault();
        say(MOVED_PAGE);
      }
    },
    true,
  );
  document.addEventListener(
    "pointermove",
    (ev) => {
      attend(ev);
      if (ev.isPrimary) pointerAt = { x: ev.clientX, y: ev.clientY };
      if (held && ev.pointerType === "mouse" && ev.buttons === 0) held = false;
      if (down && ev.pointerType === "mouse" && ev.buttons === 0) down.held = false;
    },
    true,
  );
  document.addEventListener(
    "pointerup",
    (ev) => {
      attend(ev);
      if (ev.pointerType === "touch") pointerAt = null;
      if (held) {
        look();
        held = false;
        userAt = performance.now();
      }
      const d = down;
      if (d?.held) setTimeout(() => ((d.held = false), queueDraw()), 100);
      if (down && (down.moved || !down.at.isConnected) && !down.refused && down.key !== null) {
        const now = controlOf(document.elementFromPoint(ev.clientX, ev.clientY));
        if (!down.at.isConnected || !now || controlKey(now) !== down.key) {
          down.refused = true;
          say(MOVED_PAGE);
        }
      }
    },
    true,
  );
  document.addEventListener(
    "click",
    (ev) => {
      if (ev.detail === 0 || !down) return;
      const d = down;
      down = null;
      if (d.refused) return drop(ev);
      if (d.moved && d.key === null && controlOf(ev.target)) {
        drop(ev);
        say(MOVED_PAGE);
      }
    },
    true,
  );
  window.addEventListener("hashchange", () => {
    pageMoves = [];
  });
  for (const type of ["wheel", "touchmove"]) {
    document.addEventListener(
      type,
      () => {
        userAt = performance.now();
        look();
      },
      { capture: true, passive: true },
    );
  }
  document.addEventListener(
    "keydown",
    () => {
      look();
      userAt = performance.now();
    },
    true,
  );
  document.addEventListener("pointercancel", () => {
    held = false;
    if (down) down.held = false;
  });
  document.addEventListener(
    "scroll",
    () => {
      const now = performance.now();
      const theirs = held || now - userAt < USER_SCROLL_MS;
      look();
      if (theirs) userAt = now;
    },
    true,
  );
  window.addEventListener("resize", () => look());
  document.addEventListener("visibilitychange", () => look());
  let pointerIn = false;
  let pointerSeen = -Infinity;
  let lookTimer = 0;
  const attended = () => !document.hidden && (pointerIn || performance.now() - pointerSeen < ATTENDED_MS);
  attend = (ev) => {
    pointerSeen = performance.now();
    if (ev.pointerType === "mouse") pointerIn = ev.type !== "pointerleave";
    if (lookTimer || !attended()) return;
    look();
    document.documentElement.dataset.looking = "1";
    lookTimer = setInterval(() => {
      if (attended()) return look();
      clearInterval(lookTimer);
      lookTimer = 0;
      delete document.documentElement.dataset.looking;
    }, PLACE_SAMPLE_MS);
  };
  document.documentElement.addEventListener("pointerleave", (ev) => attend(ev));
  function anchorNow(places) {
    if (!places) return null;
    const wrap = ui.matrix.parentElement.getBoundingClientRect();
    const names = ui.matrix.querySelector("tbody th.rh");
    const top = Math.max(wrap.top, headFoot(ui.matrix));
    const left = names ? names.getBoundingClientRect().right : wrap.left;
    let rowAt = null;
    let colAt = null;
    const under = pointerAt ? document.elementFromPoint(pointerAt.x, pointerAt.y) : null;
    const td = under && ui.matrix.contains(under) ? under.closest("td") : null;
    if (td) {
      rowAt = td.parentElement.querySelector("th.rh[data-row]")?.dataset.row ?? null;
      colAt = td.dataset.col ?? null;
    }
    const from = (map, key, least) => {
      const keys = [...map.keys()];
      const i = key !== null && map.has(key) ? keys.indexOf(key) : keys.findIndex((k) => map.get(k) >= Math.floor(least));
      return i < 0 ? [] : keys.slice(i).map((k) => [k, map.get(k)]);
    };
    return { rows: from(places.rows, rowAt, top), cols: from(places.cols, colAt, left) };
  }
  function keepAnchor(anchor) {
    if (!anchor || ui.matrix.getClientRects().length === 0) return;
    const now = gridOf();
    const delta = (list, elements, edge) => {
      const kept = list.find(([k]) => elements.has(k));
      return kept ? Math.round(elements.get(kept[0]).getBoundingClientRect()[edge]) - kept[1] : 0;
    };
    let dy = delta(anchor.rows, now.rows, "top");
    let dx = delta(anchor.cols, now.cols, "left");
    if (!dx && !dy) return;
    const wrap = ui.matrix.parentElement;
    const [x0, y0] = [wrap.scrollLeft, wrap.scrollTop];
    wrap.scrollBy(dx, dy);
    dx -= Math.round(wrap.scrollLeft - x0);
    dy -= Math.round(wrap.scrollTop - y0);
    if (dx || dy) window.scrollBy(dx, dy);
  }
  let traced = null;
  let press = null;
  let tracer = null;
  let tracedCell = null;
  let tracedIn = null;
  let listIn = null;
  let tracedSig = "";
  let tracerSel = null;
  function selectorOf(n) {
    const d = n && n.dataset;
    if (!d) return null;
    if (d.row && d.col) return ["button.x", { row: d.row, col: d.col }];
    if (d.send) return ["button.name", { send: d.send }];
    if (d.receive) return ["button.name", { receive: d.receive }];
    if (d.tree) return ["button.open", { tree: d.tree }];
    return null;
  }
  function focusBack(back, sel) {
    let n = back && back.isConnected ? back : sel ? byData(document, ...sel) : null;
    if (!n) n = ui.matrix.querySelector("button, a[href]") ?? (traceEl.hidden ? null : $("trace-close"));
    if (n) n.focus();
  }
  const PANEL_KEYS = "a, button, input, select";
  const traceEl = $("trace");
  const sheetEl = $("sheet");
  const scrimEl = $("scrim");
  const modalOff = ["header.top", "nav.tabs", "main", "footer.foot"];
  function openTrace(from, opener) {
    const within = opener && (traceEl.contains(opener) || sheetEl.contains(opener));
    traced = from;
    if (!within) {
      tracer = opener ?? null;
      tracerSel = selectorOf(opener);
      tracedCell = opener && opener.dataset && opener.dataset.row && opener.dataset.col ? { row: opener.dataset.row, col: opener.dataset.col } : null;
    }
    if (view) drawTrace();
    else drawTraceBlock();
  }
  function closeTrace() {
    if (traced === null && setsAt !== null) {
      const from = { ready: [ui.readyGo], report: [ui.reportGo] }[setsAt.at] ?? [];
      setsAt = ["list", "ready", "report"].includes(setsAt.at) ? null : { at: "list" };
      drawTrace();
      if (setsAt === null) ([...from, ui.setsGo, ui.setsLine].find((b) => b.getClientRects().length > 0) ?? ui.lock).focus({ preventScroll: true });
      return;
    }
    const list = traced === null;
    if (list) {
      lockDo("opened");
      drawLock();
    }
    traced = null;
    tracedCell = null;
    listOpen = false;
    drawTrace();
    const back = tracer;
    const sel = tracerSel;
    tracer = null;
    tracerSel = null;
    if (!list) focusBack(back, sel);
    else if (ui.more.hidden) toLock();
    else ui.more.focus({ preventScroll: true });
  }
  function drawTraceBlock() {
    ui.block.classList.toggle("with-trace", tracedIn === "panel" || (traced !== null && screen === "desktop"));
  }
  const traceTime = (ms) => timeIn(ms, { hour: "2-digit", minute: "2-digit", second: "2-digit" }, true);
  function tapSaid(target, opener) {
    const t = tapOf(target);
    if (t.type !== "open") {
      if (t.why) say(t.why);
      return;
    }
    if (t.open.type !== "trace" && tracedIn === "sheet") {
      const back = tracer;
      const sel = tracerSel;
      traced = null;
      tracer = null;
      tracerSel = null;
      drawTrace();
      focusBack(back, sel);
    }
    opens(t.open, opener);
  }
  function saidNode(x) {
    if (x.levelOf) {
      const n = el("span", "", x.words);
      n.dataset.levelOf = x.levelOf;
      return n;
    }
    const words = x.atMs != null ? traceTime(x.atMs) : x.words;
    if (!x.opens) return document.createTextNode(words);
    const a = el("a", "ctx", words);
    a.href = "#";
    a.addEventListener("click", (ev) => {
      ev.preventDefault();
      tapSaid(x.opens, a);
    });
    return a;
  }
  function traceNodes(tv) {
    const out = [];
    out.push(...[tv.what && el("p", "what", tv.what), tv.sub && el("p", "sub", tv.sub)].filter(Boolean));
    for (const sec of tv.sections) {
      if (sec.heading !== "") out.push(el("h3", "", sec.heading));
      const ol = el("ol", "steps");
      for (const st of sec.steps) {
        const li = el("li", st.dest ? "dest" : "");
        li.append(el("span", "k", st.kind));
        const w = el("span", "");
        w.append(...st.what.map(saidNode));
        li.append(w);
        for (const ln of st.lines) {
          const s = el("span", "s");
          const head = ln.problem ? el("span", "problem") : s;
          if (ln.mark) {
            const m = el(st.cancel ? "button" : "span", "mk");
            m.dataset.kind = ln.mark;
            if (st.cancel) {
              m.type = "button";
              attr(m, "aria-label", (m.title = st.cancel));
              m.addEventListener("click", () => {
                say(lockDo("drop", String(st.n)));
                drawLock();
                drawTrace();
              });
            }
            head.append(m);
          }
          const parts = ln.parts.map(saidNode);
          if (ln.problem) {
            head.append(...parts.slice(0, 1));
            s.append(head);
          }
          s.append(...(ln.problem ? parts.slice(1) : parts));
          li.append(s);
        }
        ol.append(li);
      }
      out.push(ol);
    }
    if (tv.tools.length) {
      const p = el("p", "tools");
      for (const t of tv.tools) {
        const b = el("button", "text", t.words);
        b.type = "button";
        if (t.opens) b.addEventListener("click", () => tapSaid(t.opens, b));
        if (t.again) {
          b.addEventListener("click", () => {
            const note = lock.on("again", view.core, "", "", now(), true);
            closeTrace();
            say(note);
            drawLock();
            drawTrace();
          });
        }
        p.append(b);
      }
      out.push(p);
    }
    if (tv.note) out.push(el("p", "quiet", tv.note));
    return out;
  }
  let litOf = { rows: new Set(), cols: new Set() };
  let litShown = false;
  function applyLit() {
    if (traced === null && !litShown) return outlinePress();
    litShown = traced !== null;
    for (const n of ui.matrix.querySelectorAll("td.lit, td.tapped, th.hl[data-trace]")) {
      n.classList.remove("lit", "tapped");
      if (n.dataset.trace) {
        n.classList.remove("hl");
        delete n.dataset.trace;
      }
    }
    if (traced === null) return outlinePress();
    const rowOf = new Map();
    for (const rh of ui.matrix.querySelectorAll("tbody th.rh[data-row]")) rowOf.set(rh.parentElement, rh.dataset.row);
    for (const td of ui.matrix.querySelectorAll("tbody td")) {
      if (litOf.cols.has(td.dataset.col) || litOf.rows.has(rowOf.get(td.parentElement))) td.classList.add("lit");
    }
    for (const th of ui.matrix.querySelectorAll("th.rh[data-row], th.ch[data-col]")) {
      if (litOf.rows.has(th.dataset.row) || litOf.cols.has(th.dataset.col)) {
        th.classList.add("hl");
        th.dataset.trace = "1";
      }
    }
    if (tracedCell) {
      const b = byData(ui.matrix, "button.x", tracedCell);
      if (b && b.parentElement) b.parentElement.classList.add("tapped");
    }
    outlinePress();
  }
  function outlinePress() {
    if (!press || !press.fired) return;
    const { row, col } = press.b.dataset;
    const b = byData(ui.matrix, "button.x", { row, col });
    if (b && b.parentElement) b.parentElement.classList.add("tapped");
    const tr = b && b.closest("tr");
    const mark = (n, cls) => {
      n.classList.add(cls);
      n.dataset.press = cls;
    };
    for (const td of ui.matrix.querySelectorAll("tbody td")) if (td.dataset.col === col || td.parentElement === tr) mark(td, "lit");
    for (const th of ui.matrix.querySelectorAll("th.rh[data-row], th.ch[data-col]")) if (th.dataset.row === row || th.dataset.col === col) mark(th, "hl");
  }
  function setSheet(on) {
    scrimEl.hidden = !on;
    sheetEl.hidden = !on;
    for (const q of modalOff) for (const n of document.querySelectorAll(q)) n.inert = on;
  }
  function listView() {
    const [[title, sub, again], ...steps] = JSON.parse(lock.list());
    const sections = [];
    steps.forEach(([heading, kind, what, mark, red, after, cancel, also], n) => {
      if (sections.at(-1)?.heading !== heading) sections.push({ heading, steps: [] });
      const lines = [{ mark, problem: red !== "", parts: [{ words: red || after }] }];
      if (red && after) lines.push({ parts: [{ words: after }] });
      if (also) lines.push({ parts: [{ words: also }] });
      sections.at(-1).steps.push({ kind, what: [{ words: what }], lines, cancel, n });
    });
    const why = screen === "desktop" && lockIs.off && !steps.some((x) => x[4] === lockIs.bad) ? lockIs.bad : sub;
    return { ...waitingTrace(""), title, sub: why, sections, tools: again ? [{ words: again, again: true }] : [] };
  }
  let setsAt = null;
  let setsReading = false;
  let setsRetryAt = 0;
  let showSet = "";
  const checksOf = new Map();
  let checksAt = -Infinity;
  const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  const setsCall = (what, arg = {}) => {
    const home = network.peer(network.homeKey);
    const how = { seed: hex(crypto.getRandomValues(new Uint8Array(16))), at: Date.now(), by: `Page of ${home?.identity?.name || "an engine"}` };
    return JSON.parse(lock.sets(what, view.core, JSON.stringify({ ...how, ...arg })));
  };
  const setsPeers = () => [...network.peers.values()].filter((p) => p.reachable && p.routes != null && !p.unsupported.has("sets"));
  async function readSets() {
    if (setsReading) return;
    setsReading = true;
    try {
      for (let round = 0; setsAt !== null && round < 4; round++) {
        const peers = setsPeers();
        lock.sets("only", view.core, peers.map((p) => p.key).join("\n"));
        await Promise.all(
          peers
            .filter((p) => p.setsStale !== false)
            .map(async (p) => {
              p.setsStale = false;
              try {
                if (lock.setsBytes("list", p.key, await p.askRoutes(3))[0] !== 1) p.unsupported.add("sets");
              } catch (e) {
                if (memberMissing(e?.message)) p.unsupported.add("sets");
                else p.setsStale = true;
              }
            }),
        );
        queueDraw();
        for (let next; setsAt !== null && (next = lock.sets("wants", view.core, "")); ) {
          const [key, id, edit] = next.split("\n");
          const bytes = await Promise.resolve(network.peer(key)?.askRoutes(4, 1, inputBytes(["a", id]))).catch(() => null);
          lock.setsBytes("set", `${key}\n${edit}`, bytes ?? new Uint8Array(0));
          queueDraw();
        }
        if (setsAt === null || mode === "locked" || peers.some((p) => p.setsStale !== false)) break;
        const alike = setsCall("sync");
        if (!alike.engines?.length || (await putSets(alike.engines))) break;
      }
    } finally {
      setsReading = false;
      setsRetryAt = now() + 2000;
      queueDraw();
    }
  }
  async function putSets(engines) {
    const all = engines.map((key, i) => [key, lock.setsBytes("put", String(i), new Uint8Array(0))]);
    const why = await Promise.all(
      all.map(async ([key, bytes]) => {
        const peer = network.peer(key);
        try {
          if (!peer?.reachable) throw new Error("not reachable");
          await peer.askRoutes(5, 1, bytes);
          peer.setsStale = true;
          return "";
        } catch (e) {
          if (peer) peer.setsStale = true;
          return `${peer?.identity?.name ?? key}: ${refusalText(e?.message)}`;
        }
      }),
    );
    return [...new Set(why.filter(Boolean))].join(" · ");
  }
  async function changeSets(what, arg, to = { at: "list" }) {
    const r = setsCall(what, arg);
    if (r.ask) setsAt = { ...setsAt, ask: "replace", words: r.ask };
    if (r.error) setsAt = { ...setsAt, error: r.error };
    lockDo("pressed");
    drawTrace();
    if (!r.engines) return;
    const why = await putSets(r.engines);
    if (r.said) say(why ? `${r.said} · ${why}` : r.said);
    if (setsAt) setsAt = to.at === "one" && r.id ? { ...to, id: r.id } : to;
    await readSets();
    queueDraw();
  }
  function readChecks() {
    checksAt = now();
    for (const p of network.peers.values()) {
      if (!p.reachable || p.device === null) continue;
      p.askChecks()
        .then((bytes) => (bytes.length > 0xffff ? checksOf.delete(p.key) : checksOf.set(p.key, { at: now(), bytes })))
        .catch((e) => (memberMissing(e?.message) ? checksOf.set(p.key, { at: now(), bytes: [] }) : checksOf.delete(p.key)))
        .then(queueDraw);
    }
  }
  function readyView() {
    if (now() - checksAt >= CHECKS_MS) readChecks();
    const bytes = [];
    for (const { at, bytes: b } of checksOf.values()) bytes.push(Math.min(255, Math.ceil((now() - at) / 1000)), b.length >> 8, b.length & 255, ...b);
    const lost = network.goneDevices().map((g) => g.name.replace(/\n/g, " "));
    const d = lock.ready(view.core, [showSet, ...checksOf.keys(), ...lost].join("\n"), Uint8Array.from(bytes)).split("\n");
    return { ...waitingTrace(""), title: "Ready check", d, sections: [], tools: [], nodes: () => setsNodes("ready", d, "", false) };
  }
  const OWN = {
    replace: ["Replace a computer", () => import("./replace.mjs").then((m) => m.replaceScreen({ el, network, inputBytes, refusalText, queueDraw, used: (p) => subscriptionsOf(p.snapshot()).length }))],
    networks: ["Join two networks", () => import("./networks.mjs").then((m) => m.networksScreen({ el, network, inputBytes, refusalText, queueDraw, joins, view: () => view }))],
    report: ["Report", () => import("./report.mjs").then((m) => m.reportScreen({ el, network, refusalText, queueDraw }))],
  };
  let ownWords = "";
  const loadOwn = (at) => (own[at] ? Promise.resolve() : OWN[at][1]().then((s) => (own[at] ??= s)));
  const joinAt = new Map();
  function lookForJoins() {
    if (document.hidden) return;
    for (const key of joins.keys()) if (!network.peers.has(key) && joins.delete(key)) queueDraw();
    for (const p of network.peers.values()) {
      const o = p.reachable ? p.findRole("Networks") : null;
      if (o === null || now() < (joinAt.get(p.key) ?? 0)) continue;
      joinAt.set(p.key, now() + (joins.has(p.key) ? 1500 : 10_000));
      p.raw(o, 5, 1, 0, new Uint8Array(0)).then(
        (b) => {
          const facts = b.length > 2 ? JSON.parse(decodeAnswer(b, "text")) : {};
          if (!facts.join) return joins.delete(p.key) && queueDraw();
          const was = JSON.stringify(joins.get(p.key));
          joins.set(p.key, facts);
          if (was !== JSON.stringify(facts)) loadOwn("networks").then(queueDraw, () => {});
        },
        () => {},
      ).catch(() => {});
    }
  }
  setInterval(lookForJoins, 1000);
  let inNetworks = false;
  const onNetworks = () => !deviceRoute(location.hash) && tabOf(location.hash) === "networks";
  function drawNetworks() {
    if (!onNetworks()) {
      if (inNetworks && setsAt?.at === "networks") setsAt = null;
      inNetworks = false;
    } else if (!inNetworks || (setsAt === null && traced === null && !listOpen)) {
      inNetworks = true;
      openOwn("networks");
    }
  }
  function openOwn(at, arg = "") {
    traced = null;
    setsAt = { at };
    ownWords = "Loading …";
    drawTrace();
    loadOwn(at).then(
      () => own[at].open(arg),
      () => {
        ownWords = "Not loaded: no connection to the engine of this page.";
        queueDraw();
      },
    );
  }
  function ownView(at) {
    const d = own[at] && own[at].data(mode === "locked" ? "Locked: unlock to edit" : "");
    return { ...waitingTrace(ownWords), title: OWN[at][0], d, sections: [], tools: [], nodes: () => setsNodes(at, d, "", false) };
  }
  function setsView() {
    if (setsAt.at === "ready") return readyView();
    if (OWN[setsAt.at]) return ownView(setsAt.at);
    if (!setsReading && now() >= setsRetryAt && setsPeers().some((p) => p.setsStale !== false)) readSets();
    const there = setsPeers();
    lock.sets("only", view.core, there.map((p) => p.key).join("\n"));
    const s = setsAt;
    const off = mode === "locked" ? "Locked: unlock to edit" : "";
    let d;
    if (s.at === "one") d = setsCall("one", { id: (showSet = s.id), scope: s.scope ?? "" });
    else if (s.at === "save") d = setsCall("making", { name: s.first, scope: s.scope ?? "" });
    else if (s.at === "file") d = setsCall("loading");
    else d = setsCall("list");
    if (d.error) d = { ...setsCall("list"), gone: d.error };
    const at = d.gone ? "list" : s.at;
    const title = { one: d.name, save: "Save set", file: "Load sets" }[at] ?? "Sets";
    const kept = there.length > 0;
    return { ...waitingTrace(""), title, d, s, off, mode, kept, reading: setsReading, sections: [], tools: [], nodes: () => setsNodes(at, d, off, kept) };
  }
  function setsNodes(at, d, off, kept) {
    const out = [];
    const small = screen === "phone";
    const steps = (heading, rows) => {
      if (heading) out.push(el("h3", "", heading));
      const ol = el("ol", "steps");
      for (const [kind, what, ...lines] of rows) {
        const li = el("li");
        const w = el("span", "");
        w.append(what);
        li.append(el("span", "k", kind), w, ...lines.filter(Boolean).map((t) => el("span", "s", t)));
        ol.append(li);
      }
      out.push(ol);
    };
    const button = (words, press, cls = "text", why = off) => {
      const b = el("button", cls, words);
      b.type = "button";
      b.disabled = why !== "";
      if (why) b.title = why;
      b.addEventListener("click", press);
      return b;
    };
    const tools = (...all) => {
      const p = el("p", "tools");
      p.append(...all.filter(Boolean));
      out.push(p);
    };
    const show = (to) => {
      setsAt = to;
      drawTrace();
    };
    const name = (value, change, input) => {
      const i = el("input");
      i.type = "text";
      i.maxLength = 64;
      i.value = value;
      i.disabled = off !== "";
      i.setAttribute("aria-label", "Name");
      if (input) i.addEventListener("input", () => input(i.value));
      if (change) i.addEventListener("change", () => change(i.value));
      return i;
    };
    const scope = (label) => {
      const sel = el("select");
      sel.setAttribute("aria-label", label);
      for (const [value, words] of d.scopes) {
        const o = el("option", "", words);
        o.value = value;
        sel.append(o);
      }
      sel.value = setsAt.scope ?? "";
      sel.addEventListener("change", () => show({ ...setsAt, scope: sel.value, ask: "", error: "" }));
      return sel;
    };
    const s = setsAt;
    if (OWN[at]) {
      if (d) own[at].nodes(d, { steps, button, tools, out });
      else out.push(el("p", "sub", ownWords));
      return out;
    }
    if (s.error) out.push(el("p", "problem", s.error));
    if (at === "ready") {
      const [verdict, seen, dante, ...lines] = d;
      out.push(el("p", verdict.startsWith("Not") ? "problem" : "name", verdict));
      for (const [level, heading] of [["3", "Faults"], ["0", "Not checked"], ["2", "Warnings"]]) {
        const all = lines.map((l) => l.split("\t")).filter((l) => l[0] === level);
        if (all.length) steps(`${heading} ${all.length}`, all.map(([, who, fact]) => ["", el(level === "3" ? "b" : "span", "", fact), who]));
      }
      steps("Devices", [
        ["Seen", seen],
        ["Not seen", `${dante ? `Dante: ${dante} · ` : ""}Dante receivers, receivers of other makers, loudspeakers`],
      ]);
      return out;
    }
    if (at === "list") {
      const listed = d.kept.length ? `Kept on ${d.kept.join(", ")}` : setsReading ? "Loading …" : "No device here can keep sets.";
      out.unshift(el("p", "sub", listed));
      if (d.gone) out.push(el("p", "quiet", d.gone));
      steps("", d.rows.map(([id, words, info, state, plays]) => [plays ? "Now" : "", button(words, () => show({ at: "one", id }), "name set", ""), info, state]));
      if (d.kept.length && !d.rows.length && !setsReading) out.push(el("p", "quiet", "No sets saved."));
      const first = dayIn(Date.now());
      const none = kept ? off : "No device here can keep sets.";
      tools(
        button("Save set", () => show({ at: "save", first, scope: lockIs.planned ? "planned" : "" }), "box", none),
        d.undo ? button(`Undo: ${d.undo}`, () => changeSets("undo", {})) : null,
        d.rows.length && !small ? button("Download", downloadSets, "text", "") : null,
        small ? button("Ready check", openReady, "text", "") : button("Load", openSets, "text", none),
      );
      tools(button("Replace a computer", () => openOwn("replace"), "text", ""), button("Join two networks", () => openOwn("networks"), "text", ""));
    } else if (at === "save") {
      const named = s.name ?? d.name;
      steps("", [
        ["Name", name(named, null, (v) => (setsAt = { ...setsAt, name: v }))],
        ["What", scope("What")],
      ]);
      steps("Contents", [
        ["On", String(d.on)],
        ["Off", String(d.off)],
      ]);
      if (d.left.length) steps(`Left out ${d.left.length}`, d.left.map((w) => ["", w]));
      const save = (over) => changeSets("save", { name: setsAt.name ?? d.name, scope: setsAt.scope ?? "", over });
      if (s.ask === "replace") {
        out.push(el("p", "what", s.words));
        tools(button("Replace", () => save(true), "box"), button("Cancel", () => show({ ...setsAt, ask: "" })));
      } else tools(button("Save", () => save(false), "box"));
      out.push(el("p", "quiet", "Routes only: no names, clocks or send settings."));
    } else if (at === "file") {
      steps("", [
        ["New", String(d.new)],
        ["Replaced", String(d.replaced)],
      ]);
      tools(button("Load", () => changeSets("load", {}), "box"));
    } else {
      const saved = dayIn(d.at);
      const here = { at: "one", id: s.id, scope: s.scope };
      out.unshift(el("p", "sub", d.sub));
      steps("", [
        ["Name", name(d.name, (v) => changeSets("rename", { id: s.id, name: v }, here))],
        ["Recall", scope("Recall")],
        ["Saved", `${saved} · ${d.by}`],
      ]);
      const why = off || (mode === "direct" ? "Recall is planned in Edit, not in Direct" : d.differs.length ? "" : "Nothing differs");
      const ask = { over: `Replace ${d.name} with what plays now${lockIs.planned ? " and what is planned" : ""}?`, delete: `Delete ${d.name}?`, protect: "" }[s.ask];
      if (ask) {
        out.push(el("p", "what", ask));
        if (d.protected) out.push(el("p", "quiet", "This set is protected."));
        const go = () => changeSets(s.ask, { id: s.id }, s.ask === "over" ? here : { at: "list" });
        tools(button(s.ask === "over" ? "Replace" : "Delete", go, "box"), button("Cancel", () => show({ ...setsAt, ask: "" })));
      } else tools(button("Recall", () => recallSet(s, d), "box", why));
      if (why && !ask) out.push(el("p", "quiet", why));
      if (d.left.length) steps(`Not available ${d.left.length}`, d.left.map((w) => ["", w]));
      if (d.differs.length) steps(`Differs ${d.differs.length}`, d.differs.map(([output, to, was, note]) => [output, to, `now ${was}`, note]));
      tools(
        button("Save over", () => show({ ...setsAt, ask: "over" })),
        small ? null : button(d.protected ? "Unprotect" : "Protect", () => changeSets("protect", { id: s.id }, here)),
        button("Delete", () => show({ ...setsAt, ask: "delete" })),
      );
    }
    return out;
  }
  function recallSet(s, d) {
    const r = setsCall("recall", { id: s.id, scope: s.scope ?? "" });
    lockDo("pressed");
    if (r.error || !r.planned) {
      setsAt = { ...s, error: r.error ?? "Nothing planned" };
      return drawTrace();
    }
    setsAt = null;
    listOpen = true;
    say(` · ${r.planned} planned${r.left.length ? ` · ${r.left.length} not available` : ""}`, d.name);
    draw();
  }
  function downloadSets() {
    const a = el("a");
    a.href = URL.createObjectURL(new Blob([lock.setsBytes("file", "", new Uint8Array(0))], { type: "application/octet-stream" }));
    a.download = `anyway-sets-${new Date().toISOString().slice(0, 10)}.sets`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 60000);
  }
  function openSets() {
    const i = el("input");
    i.type = "file";
    i.accept = ".sets";
    i.addEventListener("change", async () => {
      const file = i.files[0];
      if (!file) return;
      const ok = file.size <= 16 * 1024 * 1024 && lock.setsBytes("open", "", new Uint8Array(await file.arrayBuffer()))[0] === 1;
      setsAt = ok ? { at: "file" } : { at: "list", error: `${file.name}: not a file of sets` };
      drawTrace();
    });
    i.click();
  }
  for (const b of [ui.setsGo, ui.setsLine]) {
    b.addEventListener("click", () => {
      traced = null;
      setsAt = { at: "list" };
      drawTrace();
      if (needRest(() => setsAt && readSets())) readSets();
    });
  }
  function openReady() {
    traced = null;
    setsAt = { at: "ready" };
    checksOf.clear();
    checksAt = -Infinity;
    drawTrace();
  }
  ui.readyGo.addEventListener("click", openReady);
  ui.reportGo.addEventListener("click", () => openOwn("report"));
  function drawTrace() {
    let tv = null;
    const beside = screen === "desktop" && onMatrix();
    const sets = traced === null && setsAt !== null && lock !== null && Boolean(view && view.core);
    const list = !sets && traced === null && lock !== null && (lockIs.planned ? listOpen || beside : listOpen && lockIs.failed);
    if (list) tv = needRest(queueDraw) ? listView() : { ...waitingTrace(restWords("list")), title: "List" };
    if (sets) tv = needRest(queueDraw) ? setsView() : { ...waitingTrace(restWords("sets")), title: "Sets" };
    if (traced !== null && view && view.core && !needRest(queueDraw)) {
      tv = waitingTrace(restWords("trace"));
    } else if (traced !== null && view && view.core) {
      try {
        const r = JSON.parse(view.core.traceView(JSON.stringify(traced), JSON.stringify({ phone: screen === "phone" })));
        if (r && Array.isArray(r.sections)) tv = joins.size && own.networks ? own.networks.trace(r) : r;
      } catch {
        tv = null;
      }
    }
    const on = tv !== null;
    const where = !on ? null : sets && setsAt.at === "networks" && onNetworks() ? "tab" : beside ? "panel" : "sheet";
    listIn = list ? where : null;
    for (const h of document.querySelectorAll(".trace-title")) text(h, tv?.title ?? "Trace");
    const close = sets && !["list", "ready", "report"].includes(setsAt.at) ? "All sets" : "Close";
    text($("trace-close"), list && lockIs.planned ? "Cancel" : close);
    text($("sheet-close"), close);
    const sig = `${where}|${JSON.stringify(tv)}`;
    const wasIn = tracedIn;
    const focused = traceEl.contains(document.activeElement) || sheetEl.contains(document.activeElement);
    if (sig !== tracedSig) {
      tracedSig = sig;
      const bodies = { sheet: $("sheet-body"), tab: $("networks-body"), panel: $("trace-body") };
      const body = bodies[where ?? "panel"];
      const at = document.activeElement;
      let idx = -1;
      for (const b of Object.values(bodies)) if (at && b.contains(at)) idx = [...b.querySelectorAll(PANEL_KEYS)].indexOf(at);
      const caret = idx >= 0 && at.type === "text" ? [at.selectionStart, at.selectionEnd] : null;
      for (const b of Object.values(bodies)) b.replaceChildren();
      if (tv) body.replaceChildren(...(tv.nodes ? tv.nodes() : traceNodes(tv)));
      if (idx >= 0 && where !== null && wasIn === where) {
        const all = [...body.querySelectorAll(PANEL_KEYS)];
        const n = all[Math.min(idx, all.length - 1)] ?? $(where === "sheet" ? "sheet-close" : "trace-close");
        n.focus();
        if (caret && n.type === "text") n.setSelectionRange(...caret);
      }
    }
    litOf = { rows: new Set(tv ? tv.rows : []), cols: new Set(tv ? tv.cols : []) };
    followLevels();
    paintTraceLevels();
    traceEl.hidden = where !== "panel";
    if (where !== "sheet") setSheet(false);
    else if (tracedIn !== "sheet") {
      setSheet(true);
      $("sheet-close").focus();
    }
    if (wasIn === "sheet" && where === "panel") {
      const at = document.activeElement;
      if (!at || at === document.body || sheetEl.contains(at)) $("trace-close").focus();
    }
    if (focused && !where) toLock();
    tracedIn = where;
    drawTraceBlock();
    applyLit();
    drawLine();
  }
  $("sheet-close").addEventListener("click", () => closeTrace());
  scrimEl.addEventListener("click", () => closeTrace());
  sheetEl.addEventListener("keydown", (ev) => {
    if (ev.key !== "Tab") return;
    const f = [...sheetEl.querySelectorAll("button, a[href], input, select")];
    if (!f.length) return;
    const first = f[0];
    const last = f[f.length - 1];
    if (ev.shiftKey && document.activeElement === first) {
      ev.preventDefault();
      last.focus();
    } else if (!ev.shiftKey && document.activeElement === last) {
      ev.preventDefault();
      first.focus();
    }
  });
  let deviceEditable = false;
  function openDevice(key, editable) {
    deviceEditable = Boolean(editable);
    const kind = view && view.receives.some((x) => x.key === key) ? "engine" : "host";
    location.hash = deviceHash(kind, key);
  }
  function act(what, promise, after) {
    lockDo("pressed");
    say(`${what} …`);
    promise
      .then((r) => say(`${what} · ${typeof r === "string" && r ? r : "done"}`))
      .catch((err) => {
        const why = refusalText(err && err.message);
        say(why === NOT_SENT ? `No answer: nothing was sent. ${what}` : why.startsWith("No answer") ? `${why} ${what}` : `${what} · not done: ${why}`);
      })
      .finally(() => {
        if (after) after();
        queueDraw();
      });
    queueDraw();
  }
  ui.matrix.addEventListener("click", (ev) => {
    const fold = ev.target.closest("button.fold");
    if (fold) {
      toggleFold(fold.dataset.fold);
      return;
    }
    const add = ev.target.closest("button.add");
    if (add) return addForm(add);
    const b = ev.target.closest("button.x");
    if (b) return ev.detail === 0 ? clickCell(b) : undefined;
    const nm = ev.target.closest("button.name");
    if (nm && view && mode !== null) {
      const r = rows.get(nm.dataset.send);
      const c = cols.get(nm.dataset.receive);
      const of = r
        ? { type: "send", name: r.ch.row.name, destination: r.ch.row.destination ?? "", channel: r.ch.row.channel }
        : c && c.ch ? { type: "receive", device: c.device.key, output: c.ch.col.index } : null;
      if (!of) return;
      const t = tapOf({ type: "value", of });
      if (t.type === "open") opens(t.open, nm);
      else say(t.why || "nothing to do");
      return;
    }
    const dev = ev.target.closest("a.dev");
    if (dev && view && mode !== null && !ev.metaKey && !ev.ctrlKey && !ev.shiftKey && ev.button === 0) {
      const route = deviceRoute(dev.getAttribute("href"));
      if (!route || route.kind === "block") return;
      ev.preventDefault();
      const t = tapOf({ type: "deviceName", device: route.id });
      if (t.type === "open") opens(t.open, dev);
      else say(t.why || "nothing to do");
    }
  });
  let marked = [];
  ui.matrix.addEventListener("pointerover", (ev) => {
    for (const m of marked) if (!m.dataset.trace) m.classList.remove("hl");
    marked = [];
    const td = ev.target.closest("td, th.ch");
    if (!td) return;
    const col = td.dataset.col;
    const tr = td.closest("tr");
    const rh = tr && tr.querySelector("th.rh[data-row]");
    if (rh && td.tagName === "TD") marked.push(rh);
    if (col) {
      const h = byData(ui.matrix, "th.ch", { col });
      if (h) marked.push(h);
    }
    for (const m of marked) m.classList.add("hl");
  });
  ui.matrix.addEventListener("pointerleave", () => {
    for (const m of marked) if (!m.dataset.trace) m.classList.remove("hl");
    marked = [];
  });
  function toggleFold(key) {
    if (folded.has(key)) folded.delete(key);
    else folded.add(key);
    save();
    draw();
    const again = byData(document, "button.fold", { fold: key });
    if (again) again.focus();
  }
  const HOLD_MS = 500;
  const FINGER = 44;
  const clearPress = () => {
    if (!press) return;
    clearTimeout(press.timer);
    if (press.callout) press.callout.remove();
    const was = press.b;
    const lit = press.fired;
    press = null;
    if (was.parentElement && !(tracedCell && was.dataset.row === tracedCell.row && was.dataset.col === tracedCell.col)) was.parentElement.classList.remove("tapped");
    if (!lit) return;
    for (const n of ui.matrix.querySelectorAll("[data-press]")) {
      n.classList.remove(n.dataset.press);
      delete n.dataset.press;
    }
    applyLit();
  };
  function showCallout(b) {
    const x = JSON.parse(view.core.crossing(mode, b.dataset.row, b.dataset.col) ?? "null");
    if (!x) return null;
    const callout = el("div", "callout");
    callout.setAttribute("role", "tooltip");
    callout.append(el("p", "from", x.from), el("p", "", x.to), el("p", "then", x.then));
    b.parentElement.classList.add("tapped");
    placeOver(callout, b);
    return callout;
  }
  function placeOver(box, b) {
    const wrap = ui.matrix.parentElement;
    wrap.append(box);
    const w = wrap.getBoundingClientRect();
    const c = b.getBoundingClientRect();
    const k = box.getBoundingClientRect();
    const left = Math.max(wrap.scrollLeft, Math.min(c.left - w.left + wrap.scrollLeft + c.width / 2 - k.width / 2, wrap.scrollLeft + w.width - k.width));
    let top = c.top - w.top + wrap.scrollTop - k.height - 4;
    if (top < wrap.scrollTop) top = c.bottom - w.top + wrap.scrollTop + 4;
    box.style.left = `${left}px`;
    box.style.top = `${top}px`;
  }
  const shownAtCell = ({ dataset: { row, col } }) => `${routeAt(row, col) !== null}${marks.get(crossKey(row, col))?.[0] ?? ""}`;
  const pressedCell = () => {
    const b = press.b;
    return b.isConnected ? b : byData(ui.matrix, "button.x", { row: b.dataset.row, col: b.dataset.col });
  };
  ui.matrix.addEventListener("pointerdown", (ev) => {
    if (press && ev.pointerType === "touch") return clearPress();
    if (press) clearPress();
    if (!ev.isPrimary || (ev.pointerType === "mouse" && ev.button !== 0)) return;
    const phone = ev.pointerType === "touch" && phoneQ.matches;
    if (phone && ev.target.closest("th")) return;
    const b = phone ? nearestCell(ui.matrix, ev.clientX, ev.clientY) : ev.target.closest("button.x");
    if (!b) {
      const bare = ev.target.closest("tbody") && !ev.target.closest(CONTROLS);
      if (bare && recentMoves(gridMoves, performance.now()).length) say(MOVED);
      return;
    }
    if (unsettled(b)) return;
    const on = shownAtCell(b);
    press = { id: ev.pointerId, b, phone, on, at: performance.now(), fired: false, redrawn: false, callout: null, timer: 0 };
    if (!phone) return;
    press.timer = setTimeout(() => {
      if (!press) return;
      press.fired = true;
      press.callout = showCallout(b);
      outlinePress();
    }, HOLD_MS);
  });
  ui.matrix.addEventListener("pointermove", (ev) => {
    if (!press || !press.phone || ev.pointerId !== press.id) return;
    const cell = pressedCell();
    if (!cell) return clearPress();
    const r = cell.getBoundingClientRect();
    const halfW = Math.max(r.width, FINGER) / 2;
    const halfH = Math.max(r.height, FINGER) / 2;
    if (Math.abs(ev.clientX - (r.left + r.width / 2)) > halfW || Math.abs(ev.clientY - (r.top + r.height / 2)) > halfH) {
      press.moved = true;
      clearPress();
    }
  });
  document.addEventListener("pointerup", (ev) => {
    if (!press || ev.pointerId !== press.id) return;
    const { phone, redrawn, on: wasOn, at: downAt } = press;
    const again = pressedCell();
    clearPress();
    if (again && shownAtCell(again) !== wasOn) {
      const own = ownSeen.get(crossKey(again.dataset.row, again.dataset.col));
      if (own === undefined || own < downAt) return say(FLIPPED);
    }
    let on = false;
    if (again && phone) {
      const r = again.getBoundingClientRect();
      on = Math.abs(ev.clientX - (r.left + r.width / 2)) <= Math.max(r.width, FINGER) / 2 && Math.abs(ev.clientY - (r.top + r.height / 2)) <= Math.max(r.height, FINGER) / 2;
    } else if (again) {
      const under = document.elementFromPoint(ev.clientX, ev.clientY);
      on = Boolean(under) && under.closest("button.x") === again;
    }
    if (on) clickCell(again);
    else if (redrawn) say(MOVED);
  });
  document.addEventListener("pointercancel", () => clearPress());
  ui.matrix.addEventListener("contextmenu", (ev) => {
    if (phoneQ.matches) ev.preventDefault();
  });
  function drawClocks(v) {
    const body = ui.clocks.tBodies[0];
    const parts = [];
    for (const c of v.clocks) {
      const tr = el("tr", "clock");
      const name = el("th", "name");
      name.scope = "row";
      const link = el("a", "dev", c.name);
      link.href = clockHash(c.key);
      link.dataset.clock = c.key;
      name.append(link);
      const role = el("td", "role");
      if (c.settable) {
        const sel = el("select");
        sel.setAttribute("aria-label", `${c.name} clock role`);
        for (const [value, t] of [["auto", "Auto"], ["primary", "Primary"], ["backup", "Backup"]]) sel.append(new Option(t, value));
        sel.value = c.role;
        sel.dataset.key = c.key;
        role.append(sel);
      } else role.textContent = NONE;
      const s = c.summary;
      const state = el("td", "state", s.state);
      if (s.title) state.title = s.title;
      if (s.warning) {
        const w = el("span", "warn", " !");
        w.title = s.warning;
        state.append(w);
      }
      tr.append(name, role, state, el("td", "num", s.offset), el("td", "num", s.rank));
      parts.push(tr);
      if (s.alarm) {
        const a = el("tr", "alarm");
        const td = el("td", "warn", s.warning);
        td.colSpan = 5;
        a.append(td);
        parts.push(a);
      }
    }
    const leaders = v.leadersNow ?? [];
    ui.clocksTrust.hidden = leaders.length === 0 || leaders.every((id) => trusted.has(id));
    ui.clocksForget.hidden = trusted.size === 0;
    text(ui.clocksForget, `Forget ${trusted.size} trusted`);
    ui.clocksTools.hidden = ui.clocksTrust.hidden && ui.clocksForget.hidden;
    const active = document.activeElement;
    if (active && active.tagName === "SELECT" && body.contains(active)) return;
    const sig = JSON.stringify(v.clocks);
    if (sig === clocksSig) return;
    clocksSig = sig;
    const at = active && active.dataset && active.dataset.clock && body.contains(active) ? active.dataset.clock : null;
    body.replaceChildren(...parts);
    const back = at && byData(body, "a[data-clock]", { clock: at });
    if (back) back.focus();
  }
  ui.clocksTrust.addEventListener("click", () => {
    const now = view ? view.leadersNow : [];
    trusted = new Set([...trusted, ...now]);
    keep("anyway-route-trusted-leaders", JSON.stringify([...trusted]));
    say(`Trusted: ${now.join(", ")}`);
    draw();
  });
  ui.clocksForget.addEventListener("click", () => {
    ask(`Forget the ${trusted.size} trusted clocks? A leader not an engine or a Dante device found is then an unknown leader again.`, () => {
      trusted = new Set();
      keep("anyway-route-trusted-leaders", "[]");
      say("Trusted clocks forgotten");
      draw();
    }, "Forget");
  });
  ui.clocks.addEventListener("change", (ev) => {
    const sel = ev.target.closest("select");
    if (!sel) return;
    const c = view.clocks.find((x) => x.key === sel.dataset.key);
    const name = c ? c.name : "";
    say(`${name} clock role …`);
    network
      .setClockRole(sel.dataset.key, sel.value)
      .then(() => say(`${name} clock role · done`))
      .catch((err) => say(`${name} clock role · not done: ${refusalText(err && err.message)}`))
      .finally(() => {
        sel.blur();
        clocksSig = "";
        draw();
      });
  });
  function settleNodes(key, id, about, settle) {
    const button = (words, says, right) => {
      const b = el("button", "text", words);
      b.type = "button";
      b.dataset.accept = `${key} ${id} ${settle.name} ${right} ${settle.asked}`;
      b.setAttribute("aria-label", [`${words}: ${about}`, says].filter(Boolean).join(". "));
      b.addEventListener("click", () => act(`${about}: ${words}`, network.edit(key, (p) => settlePlan(p, id, settle, right), words), () => queueDraw()));
      return says ? [" ", b, " ", el("span", "detail", says)] : [" ", b];
    };
    return [...button(settle.words, settle.says, false), ...(settle.right ? button(settle.right, "", true) : [])];
  }
  function toReplace(words, name, broken) {
    const b = el("button", "text", words);
    b.type = "button";
    b.dataset.replace = broken;
    b.setAttribute("aria-label", `${words}: ${name}`);
    b.addEventListener("click", () => {
      location.hash = "#";
      openOwn("replace", broken);
    });
    return b;
  }
  const awaySince = new Map();
  let awaySig = "";
  function away() {
    const gone = [...network.peers.values()].filter((p) => !p.reachable && p.deviceInfo && p.identity?.name && p.routes != null);
    const here = new Set([...network.peers.values()].filter((p) => p.reachable).map(engineId));
    for (const k of awaySince.keys()) if (!gone.some((p) => p.key === k)) awaySince.delete(k);
    for (const p of gone) if (!awaySince.has(p.key)) awaySince.set(p.key, Date.now());
    return gone.filter((p) => !here.has(engineId(p)) && Date.now() - awaySince.get(p.key) >= AWAY_MS).map((p) => ({ id: engineId(p), name: p.identity.name, since: awaySince.get(p.key) }));
  }
  function drawAway() {
    const list = away();
    const sig = JSON.stringify(list);
    if (sig === awaySig) return list.length;
    awaySig = sig;
    const at = document.activeElement?.dataset?.replace;
    ui.alertsAway.replaceChildren(
      ...list.map((d) => {
        const li = el("li", "alert");
        const what = el("span", "what", "No answer ");
        what.append(toReplace("Replace", d.name, d.id));
        li.append(el("span", "level", "AWAY"), el("span", "who", d.name), what, el("span", "when", formatHeard(d.since)));
        return li;
      }),
    );
    if (at) byData(ui.alertsAway, "button[data-replace]", { replace: at })?.focus();
    return list.length;
  }
  function alertItem(a, ended, list) {
    const li = el("li", "alert");
    li.dataset.level = a.level;
    const when = ended ? `${formatHeard(a.since)}–${formatHeard(a.ended)}` : formatHeard(a.since);
    const what = el("span", "what");
    if (a.opens) {
      const link = el("a", "ctx", a.text);
      link.href = "#";
      link.dataset.alert = a.id;
      link.dataset.list = list;
      link.addEventListener("click", (ev) => {
        ev.preventDefault();
        if (a.about === "networks") location.hash = "#networks";
        else tapSaid(a.opens, link);
      });
      what.append(link);
    } else what.textContent = a.text;
    if (a.settle && !ended && mode !== "locked") what.append(...settleNodes(a.engineKey, a.subscription, a.about, a.settle));
    if (!ended && (network.peer(a.engineKey)?.alerts ?? []).some((x) => x.kind === PLACE_TAKEN && x.text === a.text)) what.append(" ", toReplace("Play here or new identity", a.engine, ""));
    if (a.movesSpeakers && !ended && mode !== "locked") {
      const { id, ops, words } = a.movesSpeakers;
      const b = el("button", "text", words);
      b.type = "button";
      b.addEventListener("click", () => act(`${a.engine}: speakers`, ops ? network.edit(a.engineKey, backPlan, words) : network.moveSpeakers(a.engineKey, id)));
      what.append(" ", b);
    }
    li.append(el("span", "level", a.level.toUpperCase()), el("span", "who", `${a.engine} · ${a.about}`), what, el("span", "when", when));
    if (ended) li.title = `ended ${formatHeard(a.ended)}`;
    return li;
  }
  function alertsRead() {
    const out = new Set();
    for (const p of network.snapshots()) if (p.isAnyway && p.reachable && Array.isArray(p.alerts)) out.add(engineId(p));
    out.add("clocks");
    return out;
  }
  function drawAlerts(v) {
    observeAlerts(book, v.alerts, alertsRead(), Date.now());
    keep("anyway-route-alerts", saveAlertBook(book));
    const s = alertSections(book, v.alerts);
    const sig = JSON.stringify([s, mode]);
    if (sig !== alertsSig) {
      alertsSig = sig;
      const active = document.activeElement;
      const at = active && active.dataset && active.dataset.alert ? { alert: active.dataset.alert, list: active.dataset.list } : null;
      const lists = { standing: ui.alerts, resolved: ui.alertsResolved, acknowledged: ui.alertsAckedList };
      const place = at ? [...lists[at.list].querySelectorAll("a[data-alert]")].indexOf(active) : -1;
      ui.alerts.replaceChildren(...s.standing.map((a) => alertItem(a, false, "standing")));
      ui.alertsResolved.replaceChildren(...s.resolved.map((a) => alertItem(a, true, "resolved")));
      ui.alertsAckedList.replaceChildren(...s.acknowledged.map((a) => alertItem(a, false, "acknowledged")));
      if (at) {
        const links = [...lists[at.list].querySelectorAll("a[data-alert]")];
        const back = byData(ui.views.alerts, "a[data-alert]", at) ?? byData(ui.views.alerts, "a[data-alert]", { alert: at.alert }) ?? links[Math.min(place, links.length - 1)];
        if (back) back.focus();
      }
    }
    const any = drawAway() + s.standing.length + s.resolved.length + s.acknowledged.length > 0;
    const note = v.alertsNote && v.alertsNote !== NONE ? v.alertsNote : any ? "" : NONE;
    ui.emptyAlerts.hidden = note === "";
    text(ui.emptyAlerts, note);
    ui.alertsClear.hidden = s.standing.length + s.resolved.length === 0;
    ui.alertsAcked.hidden = s.acknowledged.length === 0;
    text(ui.alertsAcked, `${s.acknowledged.length} acknowledged ${ackedOpen ? "−" : "+"}`);
    attr(ui.alertsAcked, "aria-expanded", ackedOpen ? "true" : "false");
    ui.alertsAckedList.hidden = !ackedOpen || s.acknowledged.length === 0;
    ui.alertsTools.hidden = ui.alertsClear.hidden && ui.alertsAcked.hidden;
    standing = s.standing.length;
  }
  function drawTabs() {
    const onDevice = Boolean(deviceRoute(location.hash));
    document.body.classList.toggle("on-device", onDevice);
    const tab = onDevice ? "" : tabOf(location.hash);
    for (const t of TABS) ui.views[t].hidden = t !== (tab || "matrix");
    const shown = TABS.filter((t) => t !== "networks" || joins.size || t === tab);
    const shape = `${screen === "phone"}|${tab}|${standing}|${shown.length}`;
    if (shape === tabsShape) return;
    tabsShape = shape;
    const link = (t) => {
      const a = el("a", "", TAB_WORDS[t]);
      a.href = t === "matrix" ? "#" : `#${t}`;
      if (t === tab) a.setAttribute("aria-current", "page");
      if (t === "alerts" && standing > 0) {
        a.append(el("span", "count red", String(standing)));
        a.setAttribute("aria-label", `Alerts, ${standing} standing`);
      }
      return a;
    };
    if (screen === "phone") {
      const end = el("span", "end");
      end.append(link("alerts"), link("clocks"));
      ui.tabs.replaceChildren(link("matrix"), link("tree"), ...(shown.includes("networks") ? [link("networks")] : []), end);
    } else {
      ui.tabs.replaceChildren(...shown.map(link));
    }
  }
  ui.alertsClear.addEventListener("click", () => {
    const ask = clearAlerts(book, view ? view.alerts : []);
    keep("anyway-route-alerts", saveAlertBook(book));
    draw();
    if (!ask.length) {
      say("Alerts cleared");
      return;
    }
    const asked = Promise.allSettled(ask.map((a) => network.acknowledgeAlert(a.engineKey, a.seq, a.text))).then((all) => {
      const missing = new Set(ask.filter((_, i) => all[i].status === "rejected" && memberMissing(all[i].reason && all[i].reason.message)).map((a) => a.engineKey));
      if (missing.size) {
        clearAlerts(book, (view ? view.alerts : []).filter((a) => missing.has(a.engineKey)).map((a) => ({ ...a, engineKeeps: false })));
        keep("anyway-route-alerts", saveAlertBook(book));
      }
      const refused = all.filter(
        (r) => r.status === "rejected" && !/ParameterOutOfRange/.test(String(r.reason && r.reason.message)) && !memberMissing(r.reason && r.reason.message),
      );
      if (refused.length) throw refused[0].reason;
    });
    act("Alerts cleared", asked);
  });
  ui.alertsAcked.addEventListener("click", () => {
    ackedOpen = !ackedOpen;
    draw();
  });
  function drawEvents(v) {
    const parts = v.events.map((e) => {
      const li = el("li", "event");
      li.append(el("span", "when", formatHeard(e.time)), el("span", "what", `${e.engine}: ${localTimes(e.text)}`), el("span", "who", e.source || ""));
      return li;
    });
    ui.events.replaceChildren(...parts);
    text(ui.eventsCount, v.events.length ? String(v.events.length) : "");
    ui.emptyEvents.hidden = v.eventsNote === "";
    text(ui.emptyEvents, v.eventsNote);
    ui.eventsTools.hidden = v.events.length === 0;
  }
  ui.eventsClear.addEventListener("click", () => {
    const engines = network.snapshots().filter((p) => p.isAnyway);
    cutoffs = clearEvents(engines, cutoffs);
    keep("anyway-route-events-cleared", JSON.stringify(cutoffs));
    draw();
    const kept = engines.filter((p) => p.reachable && engineKeepsEvents(p));
    if (!kept.length) {
      say("Events cleared");
      return;
    }
    const asked = Promise.allSettled(kept.map((p) => network.clearEngineEvents(p.key))).then((all) => {
      const missing = new Set(kept.filter((_, i) => all[i].status === "rejected" && memberMissing(all[i].reason && all[i].reason.message)).map((p) => p.key));
      if (missing.size) {
        cutoffs = clearEvents(
          network.snapshots().filter((p) => missing.has(p.key)),
          cutoffs,
        );
        keep("anyway-route-events-cleared", JSON.stringify(cutoffs));
      }
      const refused = all.filter((r) => r.status === "rejected" && !memberMissing(r.reason && r.reason.message));
      if (refused.length) throw refused[0].reason;
    });
    act("Events cleared", asked);
  });
  function drawOrphans(v) {
    const parts = [];
    const line = (d, id, words, label) => {
      const li = el("li");
      const b = el("button", "small", "Remove");
      b.type = "button";
      b.dataset.engine = d.key;
      b.dataset.id = id;
      b.setAttribute("aria-label", label);
      li.append(el("span", "", words), b);
      parts.push(li);
    };
    for (const d of v.receives) {
      if (!d.orphans.length || !d.reachable) continue;
      const subs = subscriptionsOf(network.peer(d.key).snapshot());
      for (const id of d.orphans) {
        const name = subs.find((s) => s.id === id)?.name || `Subscription ${id}`;
        line(d, id, `${d.name} · ${name}`, `Remove ${name} on ${d.name}`);
      }
      if (d.orphans.length <= 3) continue;
      const all = plural(d.orphans.length, "subscription", "subscriptions");
      line(d, "", `${d.name} · ${all} on no output`, `Remove the ${all} on ${d.name} that play on no output`);
    }
    const active = document.activeElement;
    const keyOf = (b) => `${b.dataset.id} ${b.dataset.engine}`;
    const focusKey = active && ui.orphans.contains(active) ? keyOf(active) : null;
    ui.orphans.replaceChildren(...parts);
    ui.orphans.hidden = parts.length === 0;
    if (focusKey) {
      const again = [...ui.orphans.querySelectorAll("button")].find((x) => keyOf(x) === focusKey);
      if (again) again.focus();
    }
  }
  ui.orphans.addEventListener("click", (ev) => {
    const b = ev.target.closest("button");
    if (!b) return;
    const d = view.receives.find((x) => x.key === b.dataset.engine);
    if (!d || !d.orphans.length) return;
    const one = b.dataset.id !== "";
    const ids = one ? [Number(b.dataset.id)] : [...d.orphans];
    const what = one ? b.previousSibling.textContent.slice(d.name.length + 3) : plural(ids.length, "subscription", "subscriptions");
    ask(
      one
        ? `Remove ${what} on ${d.name}? It plays on no output. No Undo.`
        : `Remove the ${what} on ${d.name} that play on no output? Another controller may have made them and be about to give them outputs.`,
      () => act(`${d.name}: remove ${what}`, network.removeOrphans(d.key, ids)),
    );
  });
  const DANTE_OUT = "Dante out";
  const DANTE_HELP = "https://github.com/Anyway-Audio/anyway-route/wiki/Dante-lines";
  let danteShown = "";
  let dragged = null;
  function danteAble(v) {
    const all = network.snapshots();
    return v.receives.length > 0 && all.some((p) => p.danteBlocks) && all.some((p) => p.danteBlocks?.blocks.length > 0 || p.devicesFound?.some(isDanteFound));
  }
  const danteOut = () => JSON.parse(view.core.danteOut(network.homeKey));
  const changeBlocks = (what, key, m, ...inputs) => act(what, network.changeBlocks(key, m, ...inputs));
  function danteButton(words, focus, able, press, label = "") {
    const b = el("button", "text", words);
    b.type = "button";
    b.dataset.focus = focus;
    b.disabled = !able;
    if (mode === "locked") b.title = LOCKED_WHY;
    if (label) b.setAttribute("aria-label", label);
    b.addEventListener("click", press);
    return b;
  }
  function choice(label, options, value) {
    const s = el("select");
    s.setAttribute("aria-label", label);
    for (const [v, words] of options) s.append(new Option(words, v));
    s.value = value;
    return s;
  }
  function drawDante(v) {
    const able = danteAble(v);
    ui.dante.hidden = !able;
    ui.danteGo.hidden = !able;
    const plus = ui.matrix.querySelector("button.add");
    if (plus) {
      plus.disabled = mode === "locked";
      plus.title = plus.disabled ? LOCKED_WHY : "Add Dante output block";
    }
    if (mode === "locked" || !able || (!plus && adding && !ui.dante.contains(adding))) closeAdd();
    adding?.refresh();
    if (!able || !ui.dante.open || dragged) return;
    if (!needRest(queueDraw)) {
      text(ui.danteBody, restWords("view"));
      danteShown = "";
      return;
    }
    const p = danteOut();
    const sig = JSON.stringify([p, mode === "locked"]);
    if (sig === danteShown) return;
    danteShown = sig;
    const free = mode !== "locked" && Boolean(network.peer(p.engine)?.reachable);
    const list = el("ol", "blocks");
    for (const r of p.list) list.append(blockRow(p, r, free));
    const parts = [];
    const line = (words, cls = "quiet") => words && parts.push(el("p", cls, words));
    if (p.list.length) {
      line(p.hint);
      parts.push(list);
    }
    parts.push(danteButton("+ Add Dante output block", "add", mode !== "locked" && !p.add.whyNot, (ev) => addForm(ev.currentTarget)));
    line(p.limits);
    line(p.add.whyNot);
    if (p.rebalance.offered) parts.push(danteButton("Rebalance", "rebalance", free, () => ask(p.rebalance.question, () => changeBlocks("Rebalance", p.engine, "rebalanceDanteBlocks"), "Rebalance")));
    if (p.chain.length) parts.push(el("h3", "", "Engines"), chainList(p, free));
    for (const n of p.notes) line(n);
    const had = ui.danteBody.contains(document.activeElement) ? document.activeElement.dataset.focus : "";
    ui.danteBody.replaceChildren(...parts);
    if (had) danteFocus(had);
  }
  function danteFocus(had) {
    const [kind, id] = had.split(" ");
    const next = { up: `down ${id}`, down: `up ${id}` }[kind];
    const all = [...ui.danteBody.querySelectorAll("[data-focus]")].filter((x) => !x.disabled);
    const its = [had, next, `name ${id}`].map((f) => all.find((x) => x.dataset.focus === f)).find(Boolean);
    (its ?? ui.dante.querySelector("summary")).focus({ preventScroll: true });
  }
  function dropped(p, uids) {
    if (!uids) return;
    if (danteOut().list.map((x) => x.uid).join() !== p.list.map((x) => x.uid).join()) return say("The blocks have changed meanwhile. Look, and move it again.");
    const send = (order, takeOver) => changeBlocks("order of the blocks", p.engine, "setDanteBlockOrder", ["A", order], ["b", takeOver]);
    dropBlocks(JSON.parse(view.core.blockOrder(network.homeKey, uids.join(" "))), uids, ask, send);
  }
  function blockRow(p, r, free) {
    const li = el("li", "blk-row");
    const uids = p.list.map((x) => x.uid);
    const at = r.place - 1;
    const move = (by) => dropped(p, movedTo(uids, r.uid, at + by));
    const place = danteButton(String(r.place), `place ${r.uid}`, free, () => {}, `${r.name}, place ${r.place} of ${uids.length}: Alt and an arrow key move it`);
    place.classList.add("grip");
    const name = el("a", "dev", r.name);
    name.href = deviceHash("block", r.uid);
    name.dataset.focus = `name ${r.uid}`;
    li.addEventListener("keydown", (ev) => {
      const by = { ArrowUp: -1, ArrowDown: 1 }[ev.key];
      if (!ev.altKey || !by) return;
      ev.preventDefault();
      if (free) move(by);
    });
    place.addEventListener("pointerdown", (ev) => {
      if (!free || !ev.isPrimary || ev.button !== 0) return;
      const rows = [...li.parentElement.children];
      let y = ev.clientY;
      dragged = { uid: r.uid, to: at };
      place.setPointerCapture(ev.pointerId);
      li.classList.add("moving");
      const look = () => {
        const mids = rows.filter((x) => x !== li).map((x) => x.getBoundingClientRect()).map((b) => b.top + b.height / 2);
        dragged.to = mids.filter((m) => m < y).length;
        rows.forEach((x, i) => x.classList.toggle("to", i === dragged.to && i !== at));
      };
      place.onpointermove = (e) => {
        y = e.clientY;
        look();
      };
      window.addEventListener("scroll", look, true);
      const end = (go) => {
        look();
        window.removeEventListener("scroll", look, true);
        const { to } = dragged;
        dragged = null;
        place.onpointermove = place.onpointerup = place.onpointercancel = null;
        li.classList.remove("moving");
        for (const x of rows) x.classList.remove("to");
        if (go && mode !== "locked") dropped(p, movedTo(uids, r.uid, to));
        queueDraw();
      };
      place.onpointerup = () => end(true);
      place.onpointercancel = () => end(false);
    });
    const tools = el("span", "tools");
    tools.append(danteButton("↑", `up ${r.uid}`, free && at > 0, () => move(-1), `Move ${r.name} up`), danteButton("↓", `down ${r.uid}`, free && r.place < uids.length, () => move(1), `Move ${r.name} down`));
    li.append(place, name, el("span", "", r.size), el("span", "", r.sentBy), el("span", r.bad ? "bad" : "mute", r.state), tools);
    return li;
  }
  function chainList(p, free) {
    const list = el("ol", "blocks");
    const RANKS = ["", "primary", "secondary"];
    const send = (rows) => changeBlocks("engines", p.engine, "setDanteChain", ["A", rows.map((c) => c.deviceId)], ["B", rows.map((c) => RANKS.indexOf(c.rank))]);
    p.chain.forEach((c, i) => {
      const li = el("li", "blk-row");
      const move = (to) => send(movedTo(p.chain, c, to));
      const tools = el("span", "tools");
      tools.append(danteButton("↑", `up ${c.deviceId}`, free && i > 0, () => move(i - 1), `Move ${c.name} up`), danteButton("↓", `down ${c.deviceId}`, free && i + 1 < p.chain.length, () => move(i + 1), `Move ${c.name} down`));
      if (c.kind === "conductor") {
        const rank = choice(`${c.name} rank`, [["", NONE], ["primary", "Primary"], ["secondary", "Secondary"]], c.rank);
        rank.disabled = !free;
        rank.dataset.focus = `rank ${c.deviceId}`;
        rank.addEventListener("change", () => send(p.chain.map((x) => (x === c ? { ...x, rank: rank.value } : x.rank === rank.value ? { ...x, rank: "" } : x))));
        tools.append(rank);
      }
      if (c.takeOver) tools.append(danteButton("Take over now", `take ${c.deviceId}`, free, () => ask(c.takeOver, () => changeBlocks(`${c.name} takes over`, p.engine, "takeOverDanteBlocks", ["a", c.deviceId]), "Take over")));
      if (p.chain.length > 1) tools.append(danteButton("Remove", `out ${c.deviceId}`, free, () => ask(`Remove ${c.name} from the engines that send Dante out?`, () => send(p.chain.filter((x) => x !== c))), `Remove ${c.name}`));
      const kind = el("span", "mute", [c.kind, c.rank].filter(Boolean).join(", "));
      const says = el("span", c.bad || c.update ? "bad" : "", c.update || [c.state, c.sends].filter(Boolean).join(" · "));
      says.title = c.limits;
      li.append(el("span", "", String(i + 1)), el("b", "", c.name), kind, says, tools);
      list.append(li);
    });
    if (p.others.length) {
      const li = el("li", "blk-row");
      const add = choice("Add an engine", [["", "Add an engine"], ...p.others.map((o) => [o.id, o.name])], "");
      add.disabled = !free;
      add.dataset.focus = "add engine";
      add.addEventListener("change", () => add.value && send([...p.chain, { deviceId: add.value, rank: "" }]));
      li.append(el("span"), add);
      list.append(li);
    }
    return list;
  }
  let adding = null;
  function closeAdd(back = false) {
    const here = Boolean(adding && ui.dante.contains(adding));
    adding?.remove();
    adding = null;
    if (back) (here ? ui.danteBody.querySelector('[data-focus="add"]') : ui.matrix.querySelector("button.add"))?.focus({ preventScroll: true });
  }
  function addForm(at) {
    const here = ui.dante.contains(at);
    if (adding) {
      const same = ui.dante.contains(adding) === here;
      closeAdd(same);
      if (same) return;
    }
    if (mode === "locked" || !needRest(() => at.isConnected && addForm(at))) return;
    const box = el("form", "callout form");
    box.setAttribute("aria-label", "Add Dante output block");
    const name = field("", "Name", "new-block", {}, "");
    name.placeholder = "Name";
    const sizes = el("p", "sizes");
    const home = choice("Home", [], "");
    const from = el("label", "", "Home ");
    from.append(home);
    const note = el("p", "mute");
    const go = el("button", "small", "Add");
    let size = 0;
    let read = "";
    let engine = "";
    const refresh = () => {
      const p = danteOut();
      const sig = JSON.stringify([p.engine, p.add, p.limits]);
      if (sig === read) return;
      read = sig;
      engine = p.engine;
      if (!p.add.sizes.includes(size)) size = p.add.sizes.at(-1);
      if (p.add.sizes.join() !== [...sizes.children].map((b) => b.value).join()) {
        sizes.replaceChildren(
          ...p.add.sizes.map((n) => {
            const b = danteButton(`${n} ch`, "", true, () => {
              size = n;
              for (const x of sizes.children) x.setAttribute("aria-pressed", String(x === b));
            });
            b.value = String(n);
            return b;
          }),
        );
      }
      for (const b of sizes.children) b.setAttribute("aria-pressed", String(b.value === String(size)));
      const chosen = p.add.homes.some((h) => h.id === home.value) ? home.value : p.add.home;
      home.replaceChildren(...p.add.homes.map((h) => new Option(h.name, h.id)));
      home.value = chosen;
      text(note, p.add.whyNot || p.limits);
      go.disabled = Boolean(p.add.whyNot);
    };
    refresh();
    box.refresh = refresh;
    box.append(name, sizes, from, note, go);
    box.addEventListener("submit", (ev) => {
      ev.preventDefault();
      const problem = labelProblem(name.value, { most: BLOCK_NAME_BYTES });
      if (problem) {
        say(problem);
        return name.focus();
      }
      closeAdd(true);
      changeBlocks(`${name.value} added`, engine, "addDanteBlock", ["s", name.value], ["h", size], ["a", home.value]);
    });
    box.addEventListener("keydown", (ev) => {
      if (ev.key !== "Escape") return;
      ev.preventDefault();
      ev.stopPropagation();
      closeAdd(true);
    });
    adding = box;
    if (here) {
      box.classList.add("here");
      ui.danteBody.after(box);
    } else placeOver(box, at);
    name.focus({ preventScroll: here ? false : true });
  }
  function blockView(d) {
    const held = mode === "locked" ? LOCKED_WHY : d.reachable ? "" : d.state;
    const its = { uid: d.uid, engine: d.engine };
    const change = (what, m, ...inputs) => changeBlocks(`${d.name}: ${what}`, d.engine, m, ["a", d.uid], ...inputs);
    const home = choice("Home", d.homes.map((h) => [h.id, h.name]), d.home);
    home.disabled = Boolean(held);
    home.title = held;
    Object.assign(home.dataset, its, { edit: "block-home", was: d.home });
    const delay = el("span");
    for (const ms of d.delaysMs) {
      const b = danteButton(`${ms} ms`, `delay ${ms}`, !held, () => ms !== d.delayMs && ask(`${d.name} is silent for a moment while its delay is changed to ${ms} ms.`, () => change(`delay ${ms} ms`, "setDanteBlockDelay", ["h", ms]), "Change"));
      b.classList.toggle("now", ms === d.delayMs);
      b.setAttribute("aria-pressed", String(ms === d.delayMs));
      delay.append(b, " ");
    }
    const steps = el("div", "do");
    for (let i = 0; i < d.steps.length; i += 4) {
      const [where, what, value, more] = d.steps.slice(i);
      const b = el("b", "", value);
      if (more) b.append(" ", el("i", "", more));
      steps.append(el("span", "mute", where), el("span", "", what), b);
    }
    const right = d.right.map((s) => {
      const b = danteButton("It is the right one", `right ${s.channel}`, !held, () => change("accepted", "setDanteRoute", ["h", s.channel], ["s", s.stream], ["s", s.origin], ["Q", s.session], ["h", s.from]));
      b.title = `${s.stream}: the device that sends it now is the right one, for every channel that has it`;
      return { label: s.stream, node: b };
    });
    const remove = danteButton("Remove", "remove", !held, () =>
      ask(d.removeAsk, () => {
        location.hash = "#";
        changeBlocks(`${d.name} removed`, d.engine, "removeDanteBlock", ["a", d.uid]);
      }),
    );
    return [
      block(
        DANTE_OUT,
        facts([
          { label: "Name", node: field(d.name, "Name", "block-name", its, held) },
          { label: "Size", value: `${d.size} ch` },
          { label: "Home", node: home },
          { label: "Sent by", value: d.sender || NONE },
          { label: "Delay", node: delay },
          { label: "Address", value: d.address },
          { label: "State", value: d.state, problem: d.bad },
          ...right,
        ]),
        remove,
      ),
      block("Labels", facts(d.labels.map((l, i) => ({ label: String(i + 1), node: field(l, `Channel ${i + 1}`, "block-label", { ...its, id: i + 1 }, held) })))),
      block("Once, in Dante Controller", steps, el("p", "quiet", d.help), danteGuide()),
    ];
  }
  function blockEdit(t) {
    const { uid, engine, edit, id, was } = t.dataset;
    if (t.value === was) return;
    const label = edit === "block-label";
    const problem = edit === "block-home" ? "" : labelProblem(t.value, label ? { empty: true, most: BLOCK_LABEL_BYTES, comma: false } : { most: BLOCK_NAME_BYTES });
    if (problem) {
      t.value = was;
      return say(problem);
    }
    const call = { "block-name": ["renameDanteBlock", ["a", uid], ["s", t.value]], "block-label": ["setDanteLabel", ["a", uid], ["h", Number(id)], ["s", t.value]], "block-home": ["setDanteBlockHome", ["a", uid], ["a", t.value]] }[edit];
    act(label ? `channel ${id} ${t.value || "without a label"}` : edit === "block-name" ? `${was} renamed` : "home", network.changeBlocks(engine, ...call), () => {
      t.blur();
      draw();
    });
  }
  ui.dante.addEventListener("toggle", () => queueDraw());
  ui.danteGo.addEventListener("click", () => {
    ui.dante.open = true;
    draw();
    ui.dante.scrollIntoView({ block: "start" });
    ui.dante.querySelector("summary").focus({ preventScroll: true });
  });
  const TIP_MS = 300;
  let tip = null;
  let tipOpen = 0;
  let tipClose = 0;
  function redLine(b) {
    const c = cols.get(b?.dataset.col);
    const route = c?.device?.dante ? routeAt(b.dataset.row, b.dataset.col) : null;
    if (!route || (route.kind !== "dropouts" && route.kind !== "nosound")) return null;
    return { route, uid: c.device.uid, engine: c.ch?.col.engine ?? "" };
  }
  function hideTip(back = false) {
    clearTimeout(tipOpen);
    clearTimeout(tipClose);
    if (!tip) return;
    const { box, b } = tip;
    tip = null;
    box.remove();
    if (b.dataset.tipTitle !== undefined && !b.hasAttribute("title")) b.title = b.dataset.tipTitle;
    delete b.dataset.tipTitle;
    if (back && b.isConnected) b.focus({ preventScroll: true });
  }
  function showTip(b) {
    const red = redLine(b);
    if (!red || (tip && tip.b === b)) return;
    hideTip();
    const x = JSON.parse(view.core.crossing(mode, b.dataset.row, b.dataset.col) ?? "null");
    const peer = network.peer(red.engine);
    const now = peer?.danteBlocks?.blocks.find((x) => x.uid === red.uid)?.delay;
    const ms = lateRemedy(red.route.reason, now);
    const box = el("div", "callout late");
    box.setAttribute("role", "group");
    box.setAttribute("aria-label", "Why it is red");
    box.append(el("p", "from", x ? `${red.route.words} · ${x.short}` : red.route.words), el("p", "", red.route.reason || NONE));
    if (ms !== null) {
      const go = el("button", "text", `Use ${ms} ms`);
      go.type = "button";
      go.dataset.delay = String(ms);
      const free = mode !== "locked" && Boolean(peer?.reachable);
      go.disabled = !free;
      if (mode === "locked") go.title = LOCKED_WHY;
      go.addEventListener("click", () => {
        hideTip(true);
        act(`delay to Dante ${ms} ms`, network.changeBlocks(red.engine, "setDanteBlockDelay", ["a", red.uid], ["h", ms]));
      });
      const then = el("p", "then");
      then.append(go, " ", el("span", "detail", "this block, with a short gap"));
      box.append(then);
    }
    box.addEventListener("pointerenter", () => clearTimeout(tipClose));
    box.addEventListener("pointerleave", () => closeTipSoon());
    box.addEventListener("keydown", (ev) => {
      if (ev.key !== "Escape") return;
      ev.preventDefault();
      ev.stopPropagation();
      hideTip(true);
    });
    b.dataset.tipTitle = b.title;
    b.removeAttribute("title");
    tip = { box, b };
    placeOver(box, b);
  }
  const closeTipSoon = () => {
    clearTimeout(tipClose);
    tipClose = setTimeout(() => {
      if (tip && !tip.box.matches(":hover") && !tip.box.contains(document.activeElement)) hideTip();
    }, TIP_MS);
  };
  ui.matrix.addEventListener("pointerover", (ev) => {
    if (ev.pointerType === "touch") return;
    const b = ev.target.closest("button.x");
    if (tip && b === tip.b) return clearTimeout(tipClose);
    if (tip) closeTipSoon();
    clearTimeout(tipOpen);
    if (b && redLine(b)) tipOpen = setTimeout(() => b.isConnected && b.matches(":hover") && showTip(b), TIP_MS);
  });
  ui.matrix.addEventListener("pointerout", (ev) => {
    const b = ev.target.closest("button.x");
    if (b && !b.contains(ev.relatedTarget)) clearTimeout(tipOpen);
    if (tip && b === tip.b && !tip.box.contains(ev.relatedTarget)) closeTipSoon();
  });
  ui.matrix.addEventListener("focusin", (ev) => {
    const b = ev.target.closest?.("button.x");
    if (b && ev.target.matches(":focus-visible") && redLine(b)) showTip(b);
    else if (tip && !tip.box.contains(ev.target)) hideTip();
  });
  ui.matrix.addEventListener("focusout", (ev) => {
    if (tip && !tip.box.contains(ev.relatedTarget) && ev.relatedTarget !== tip.b) closeTipSoon();
  });
  ui.matrix.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && tip) hideTip(true);
  });
  ui.matrix.addEventListener("click", (ev) => {
    const b = ev.target.closest("button.x");
    if (b && mode === "locked" && redLine(b)) showTip(b);
  });
  function ask(question, go, yes = "Remove", no = () => {}) {
    const dialog = ui.dialog;
    const from = ui.danteBody.contains(document.activeElement) ? document.activeElement : null;
    if (dialog && typeof dialog.showModal === "function") {
      text(ui.dialogText, question);
      text(ui.dialogYes, yes);
      text(ui.dialogNo, yes === "Remove" ? "Keep" : "Cancel");
      dialog.returnValue = "";
      dialog.onclose = () => {
        dialog.onclose = null;
        if (from && !from.isConnected) danteFocus(from.dataset.focus);
        if (dialog.returnValue === "remove") go();
        else no();
      };
      dialog.showModal();
    } else if (window.confirm(question)) go();
    else no();
  }
  let shownDetail = "";
  function block(title, ...body) {
    const sec = el("section", "block");
    sec.append(el("h2", "", title));
    const b = el("div", "body");
    b.append(...body);
    sec.append(b);
    return sec;
  }
  function facts(rows) {
    const dl = el("dl", "facts");
    for (const r of rows) {
      const dd = el("dd", r.problem ? "problem" : "");
      if (r.node) dd.append(r.node);
      else if (r.href) {
        const a = el("a", "", r.value);
        a.href = r.href;
        a.dataset.focus = `link-${r.label}`;
        dd.append(a);
      } else {
        dd.textContent = shown(r.value);
        if (shown(r.value) !== r.value) dd.title = r.value;
      }
      dl.append(el("dt", "", r.label), dd);
    }
    return dl;
  }
  function grid(label, head, rows) {
    const wrap = el("div", "device-table");
    const t = el("table", "grid");
    t.setAttribute("aria-label", label);
    const tr = el("tr");
    for (const h of head) {
      const th = el("th", h.startsWith("#") ? "num" : "", h.replace(/^#/, ""));
      th.scope = "col";
      tr.append(th);
    }
    const thead = el("thead");
    thead.append(tr);
    const tbody = el("tbody");
    for (const r of rows) {
      const row = el("tr");
      r.forEach((c, i) => {
        const td = el("td", head[i].startsWith("#") ? "num" : "");
        if (c instanceof Node) td.append(c);
        else if (c && typeof c === "object") {
          td.textContent = c.text;
          if (c.problem) td.classList.add("problem");
          if (c.title) td.title = c.title;
          if (c.wrap) td.classList.add("wrap");
        } else td.textContent = c ?? NONE;
        row.append(td);
      });
      tbody.append(row);
    }
    t.append(thead, tbody);
    wrap.append(t);
    return wrap;
  }
  function field(value, label, edit, data, disabledWhy) {
    const i = el("input", "edit");
    i.type = "text";
    i.value = value;
    i.dataset.was = value;
    i.dataset.edit = edit;
    Object.assign(i.dataset, data);
    i.setAttribute("aria-label", label);
    i.spellcheck = false;
    if (disabledWhy) {
      i.disabled = true;
      i.title = disabledWhy;
    }
    return i;
  }
  function checkbox(on, label, edit, data, disabledWhy) {
    const c = el("input");
    c.type = "checkbox";
    c.checked = on;
    c.dataset.edit = edit;
    Object.assign(c.dataset, data);
    c.setAttribute("aria-label", label);
    if (disabledWhy) {
      c.disabled = true;
      c.title = disabledWhy;
    }
    return c;
  }
  const LOCKED_WHY = "Locked: unlock to edit";
  const peersJson = () => JSON.stringify(network.snapshots().map(peerSnapshot));
  function locationField(d, why) {
    const wrap = el("div", "loc-field");
    const editing = locEdit && locEdit.key === d.id ? locEdit : null;
    const i = field(editing ? editing.typed : d.location, "Location", "location", {}, why);
    i.dataset.was = d.location;
    i.setAttribute("role", "combobox");
    i.setAttribute("aria-autocomplete", "list");
    i.setAttribute("aria-controls", "loc-suggest");
    i.setAttribute("aria-expanded", "false");
    const list = el("ul", "suggest");
    list.id = "loc-suggest";
    list.setAttribute("role", "listbox");
    list.setAttribute("aria-label", "Locations in use");
    list.hidden = true;
    wrap.append(i, list);
    if (editing && editing.question) {
      const q = editing.question;
      const dup = el("div", "dup");
      dup.id = "loc-dup";
      i.setAttribute("aria-describedby", "loc-dup");
      const tools = el("p", "tools");
      for (const [word, edit] of [[q.take, "loc-take"], [q.keep, "loc-keep"]]) {
        const b = el("button", edit === "loc-take" ? "text take" : "text", word);
        b.type = "button";
        b.dataset.edit = edit;
        tools.append(b);
      }
      dup.append(el("p", "", q.ask), el("p", "why", q.why), tools);
      wrap.append(dup);
    }
    return wrap;
  }
  function suggestLocations(t) {
    const list = t.parentElement.querySelector("ul.suggest");
    if (!needRest()) return;
    const all = JSON.parse(core.locationSuggest(peersJson(), openEngine(), t.value));
    const items = (Array.isArray(all) ? all : []).map((x, n) => {
      const li = el("li");
      li.id = `loc-s${n}`;
      li.setAttribute("role", "option");
      li.setAttribute("aria-selected", "false");
      const b = el("button", "");
      b.type = "button";
      b.tabIndex = -1;
      b.dataset.text = x.text;
      const name = el("span", "");
      name.append(el("span", "lvl", x.parent), document.createTextNode(x.last));
      b.append(name, el("span", "in-use", x.inUse));
      li.append(b);
      return li;
    });
    list.replaceChildren(...items);
    list.hidden = items.length === 0;
    t.setAttribute("aria-expanded", items.length ? "true" : "false");
    t.removeAttribute("aria-activedescendant");
  }
  function closeSuggest(t) {
    const list = t.parentElement && t.parentElement.querySelector("ul.suggest");
    if (list) {
      list.hidden = true;
      list.replaceChildren();
    }
    t.setAttribute("aria-expanded", "false");
    t.removeAttribute("aria-activedescendant");
  }
  function moveSuggest(t, by) {
    const list = t.parentElement.querySelector("ul.suggest");
    const items = [...list.children];
    if (list.hidden || !items.length) return false;
    const at = items.findIndex((li) => li.getAttribute("aria-selected") === "true");
    const next = at < 0 ? (by > 0 ? 0 : items.length - 1) : (at + by + items.length) % items.length;
    items.forEach((li, n) => li.setAttribute("aria-selected", n === next ? "true" : "false"));
    t.setAttribute("aria-activedescendant", items[next].id);
    return true;
  }
  function engineView(d) {
    const asked = pickAsked?.key === d.id ? pickAsked : null;
    const held = mode === "locked" ? LOCKED_WHY : "";
    const op = held || d.whyReason;
    const admin = held || d.adminWhyReason;
    const able = network.peer(d.id);
    const parts = [];
    const head = [
      { label: "Name", node: field(d.name, "Engine name", "name", {}, admin) },
      { label: "Location", node: locationField(d, admin) },
      ...d.facts,
    ];
    const intro = [facts(head)];
    if (d.why) intro.unshift(el("p", "quiet", `Read only · ${d.why}`));
    if (able && !able.reachable && able.deviceInfo && able.routes != null) intro.push(toReplace("Replace this computer", d.name, engineId(able)));
    if (able?.identify) {
      const b = el("button", "text", "Identify");
      b.type = "button";
      b.dataset.edit = "identify";
      b.title = op || "shows which computer this is, for 10 s";
      b.disabled = Boolean(op);
      intro.push(b);
    }
    parts.push(block("Device", ...intro));
    const sendRows = d.sends.map((x) => {
      const ch = el("select");
      ch.dataset.edit = "send-ch";
      ch.dataset.id = String(x.id);
      ch.dataset.was = String(x.channels);
      ch.setAttribute("aria-label", `${x.name} channels`);
      for (let n = 1; n <= SEND_MAX_CHANNELS; n++) ch.append(new Option(String(n), String(n)));
      ch.value = String(x.channels);
      if (op) {
        ch.disabled = true;
        ch.title = op;
      }
      const addr = el("span", "send-to");
      const to = able?.routes && x.destination !== NONE ? field(x.destination, `${x.name} address`, "send-address", { id: String(x.id), name: x.name }, op) : el("span", "", x.destination);
      addr.append(to, document.createTextNode(" "));
      const again = el("button", "text", "New");
      again.type = "button";
      again.dataset.edit = "repick";
      again.dataset.id = String(x.id);
      again.dataset.name = x.name;
      again.setAttribute("aria-label", `New address for ${x.name}`);
      if (op) {
        again.disabled = true;
        again.title = op;
      }
      addr.append(again);
      const sdp = el("button", "text", "SDP");
      sdp.type = "button";
      sdp.dataset.focus = "sdp";
      sdp.dataset.id = String(x.id);
      sdp.setAttribute("aria-label", `Stream description of ${x.name}`);
      sdp.setAttribute("aria-expanded", String(sdpOf === `${d.id} ${x.id}`));
      const pick = el("span", "picks-inline");
      x.inputs.forEach((input, i) => {
        const k = i + 1;
        const sel = el("select");
        sel.dataset.edit = "send-pick";
        sel.dataset.id = String(x.id);
        sel.dataset.k = String(k);
        sel.setAttribute("aria-label", `${x.name} channel ${k}`);
        if (input.missing) sel.append(new Option(`In ${input.index} (missing)`, String(input.index)));
        if (!input.index || x.inputs.some((o) => o !== input && o.index)) sel.append(new Option(WORDS.page_no_input, "0"));
        for (const p of d.inputs) sel.append(new Option(p.name, String(p.index)));
        sel.value = String(input.index);
        if (input.missing) sel.classList.add("problem");
        if (op) {
          sel.disabled = true;
          sel.title = op;
        }
        pick.append(sel);
        if (asked?.id !== x.id || asked.k !== k) return;
        sel.value = String(asked.input);
        const dup = el("span", "dup");
        dup.id = "pick-dup";
        sel.setAttribute("aria-describedby", dup.id);
        dup.append(el("b", "", "Changes the sound now"));
        for (const word of ["Change", "Cancel"]) {
          const b = el("button", "text", word);
          b.type = "button";
          b.dataset.edit = `pick-${word.toLowerCase()}`;
          dup.append(b);
        }
        pick.append(dup);
      });
      if (x.inputs.some((i) => !i.index)) pick.append(el("span", "dup gap", WORDS.page_numbers_stay));
      return [
        field(x.name, `${x.name} name`, "send-name", { id: String(x.id) }, admin),
        ch,
        pick,
        addr,
        checkbox(x.on, `${x.name} on`, "send-on", { id: String(x.id), name: x.name }, op),
        { text: x.words, problem: x.problem },
        x.sdp ? sdp : NONE,
      ];
    });
    const sendParts = [d.sends.length ? grid("Sends", ["Name", "#Ch", "Inputs", "Address", "On", "State", "Description"], sendRows) : el("p", "empty", NONE)];
    const open = d.sends.find((x) => x.sdp && sdpOf === `${d.id} ${x.id}`);
    if (open) {
      const copy = el("button", "text", "Copy");
      copy.type = "button";
      copy.dataset.focus = "sdp-copy";
      sendParts.push(sdpForm(`Stream description (SDP) of ${open.name}`, open.sdp, true, copy));
    }
    if (d.inputs.length) {
      const form = el("p", "new-send");
      const name = field(newSend.name, "New send name", "new-send-name", {}, op);
      name.placeholder = "New send";
      const count = el("select");
      count.dataset.edit = "new-send-ch";
      count.setAttribute("aria-label", "New send channels");
      for (let n = 1; n <= Math.min(SEND_MAX_CHANNELS, d.inputs.length); n++) count.append(new Option(`${n} ch`, String(n)));
      count.value = String(Math.min(newSend.channels, d.inputs.length));
      const from = el("select");
      from.dataset.edit = "new-send-from";
      from.setAttribute("aria-label", "New send first input");
      for (const p of d.inputs) from.append(new Option(`from ${p.name}`, String(p.index)));
      from.value = d.inputs.some((p) => p.index === newSend.from) ? String(newSend.from) : String(d.inputs[0].index);
      const add = el("button", "text", "Add");
      add.type = "button";
      add.dataset.edit = "new-send";
      add.setAttribute("aria-label", "Add the new send");
      for (const c of [count, from, add]) {
        if (op) {
          c.disabled = true;
          c.title = op;
        }
      }
      form.append(name, count, from, add);
      sendParts.push(form);
    }
    parts.push(block("Sends", ...sendParts));
    const path2 = (x) => {
      if (x.path2) {
        const cell = el("span", x.path2.problem ? "problem" : "");
        cell.append(el("span", "", x.path2.destination), document.createTextNode(" "));
        if (x.path2.words) cell.title = x.path2.words;
        const rm = el("button", "text", "Remove");
        rm.type = "button";
        rm.dataset.edit = "path2-remove";
        rm.dataset.id = String(x.id);
        rm.dataset.name = x.name;
        rm.setAttribute("aria-label", `Remove the second path of ${x.name}`);
        if (op) {
          rm.disabled = true;
          rm.title = op;
        }
        cell.append(rm);
        return cell;
      }
      const f = field("", `${x.name} second path`, "path2", { id: String(x.id), name: x.name, set: x.inSet ? "1" : "" }, op);
      f.placeholder = NONE;
      if (!op) f.title = "a second path (ST 2022-7): its address, a.b.c.d:port";
      return f;
    };
    const delayField = (x) => {
      const f = field(x.delaySet, `${x.name} delay in milliseconds`, "sub-delay", { id: String(x.id), name: x.name }, op);
      f.placeholder = x.delay;
      f.inputMode = "decimal";
      if (!op) f.title = `plays at ${x.delay} · 1 to 250 ms, empty: automatic`;
      return f;
    };
    const recRows = d.receives.map((x) => [
      x.name,
      field(x.label, `${x.name} label`, "sub-label", { id: String(x.id) }, admin),
      { text: x.outputs, wrap: true },
      path2(x),
      able?.routes ? delayField(x) : { text: x.delay },
      checkbox(x.on, `${x.name} on`, "sub-on", { id: String(x.id), name: x.name }, op),
      { text: x.words, problem: x.problem },
    ]);
    const replaced = d.receives
      .filter((x) => x.settle)
      .map((x) => {
        const p = el("p", "problem", x.replaced || x.name);
        if (!op) p.append(...settleNodes(d.id, x.id, x.name, x.settle));
        return p;
      });
    const add = el("button", "text", "Add");
    add.type = "button";
    add.dataset.edit = "sdp-add";
    add.setAttribute("aria-label", "Add the stream described");
    add.disabled = Boolean(op);
    const its = pasted.key === d.id ? pasted : { text: "", why: "" };
    const paste = sdpForm("Paste a stream description (SDP)", its.text, Boolean(op), add, its.why);
    if (op) add.title = paste.firstChild.title = op;
    parts.push(
      block(
        "Receives",
        d.receives.length ? grid("Receives", ["Stream", "Label", "Outputs", "Path 2", "#Delay", "On", "State"], recRows) : el("p", "empty", NONE),
        ...replaced,
        paste,
      ),
    );
    const ports = (all, dir) => {
      const list = dir === "out" ? cardOutputs(all) : all;
      const what = dir === "out" ? "outputs" : "inputs";
      let count;
      if (d.settable) {
        const sel = el("select");
        sel.dataset.edit = "port-count";
        sel.dataset.dir = dir;
        sel.dataset.was = String(list.length);
        sel.setAttribute("aria-label", `${d.name} ${what}`);
        for (let n = 0; n <= MAX_SETTABLE_PORTS; n++) sel.append(new Option(String(n), String(n)));
        sel.value = String(list.length);
        if (admin) {
          sel.disabled = true;
          sel.title = admin;
        }
        count = { label: "Count", node: sel };
      } else count = { label: "Count", value: d.ready ? `${list.length} (hardware)` : NONE };
      const split = el("div", "split");
      for (const g of dir === "out" ? d.outputGroups : d.inputGroups) {
        const col = el("div");
        if (g.kind) col.append(el("h3", "", g.kind));
        const dl = el("dl");
        for (const x of g.ports) {
          const dd = el("dd");
          dd.append(field(x.name, `${dir === "out" ? "Output" : "Input"} ${x.index} name`, "port-name", { id: String(x.index), dir }, admin));
          dl.append(el("dt", "", String(x.index)), dd);
        }
        col.append(dl);
        split.append(col);
      }
      return [facts([count]), ...(split.children.length ? [split] : [])];
    };
    parts.splice(1, 0, block("Inputs", ...ports(d.inputs, "in")), block("Outputs", ...ports(d.outputs, "out")));
    const role = el("select");
    role.dataset.edit = "clock-role";
    role.setAttribute("aria-label", `${d.name} clock role`);
    for (const [value, t] of [["auto", "Auto"], ["primary", "Primary"], ["backup", "Backup"]]) role.append(new Option(t, value));
    role.value = d.clock.role;
    if (!d.clock.settable || held) {
      role.disabled = true;
      role.title = admin || "this engine's clock is not read yet";
    }
    parts.push(block("Clock", facts([{ label: "Role", node: role }, ...d.clock.rows])));
    const hist = el("ul", "events");
    hist.setAttribute("aria-label", "History, newest first");
    for (const h of d.history) {
      const li = el("li", "event");
      li.append(el("span", "when", formatHeard(h.time)), el("span", "what", `${h.about}: ${localTimes(h.text)}`), el("span", "who", h.who));
      hist.append(li);
    }
    parts.push(block("History", d.history.length ? hist : el("p", "empty", NONE)));
    return parts;
  }
  let sdpOf = "";
  let pasted = { key: "", text: "", why: "" };
  function sdpForm(label, text, fixed, button, why = "") {
    const form = el("div", "sdp");
    const field = el("textarea");
    Object.assign(field, { value: text, readOnly: fixed, placeholder: label, spellcheck: false, rows: text ? 8 : 2 });
    field.setAttribute("aria-label", label);
    if (button.dataset.edit) field.dataset.edit = "sdp-text";
    else field.dataset.focus = "sdp-own";
    form.append(field, button);
    if (why) form.append(el("p", "problem", why));
    return form;
  }
  function sdpPress(b) {
    const key = openEngine();
    const field = b.parentElement.querySelector("textarea");
    if (b.dataset.focus === "sdp") {
      const its = `${key} ${b.dataset.id}`;
      sdpOf = sdpOf === its ? "" : its;
    } else if (b.dataset.focus === "sdp-copy") {
      field.select();
      const copied = document.execCommand("copy");
      say(copied ? "Stream description copied" : "Copy · not done: refused by the browser");
      if (copied) field.blur();
    } else {
      if (!needRest()) return;
      const peer = network.peer(key)?.snapshot();
      if (!peer) return;
      const { text } = pasted.key === key ? pasted : { text: "" };
      const plan = pastePlan(peer, text);
      pasted = { key, text, why: plan.error ?? "" };
      if (plan.ops) {
        act(`${plan.said}: added to the matrix`, network.edit(key, (p) => pastePlan(p, text), "a stream description").then(() => {
          if (pasted.text === text) pasted = { key: "", text: "", why: "" };
        }));
      }
    }
    queueDraw();
  }
  function danteGuide() {
    const guide = el("a", "help", "Help");
    return Object.assign(guide, { href: DANTE_HELP, target: "_blank", rel: "noopener" });
  }
  function danteSteps(v, host) {
    if (!needRest(queueDraw)) return el("p", "empty", restWords("view"));
    const list = el("ol", "do src");
    for (const line of v.core.danteSource(host).split("\n").slice(0, -1)) {
      const [mark, where, what, value, more, state] = line.split("\t");
      const li = el("li");
      const b = el("b", "", value);
      if (more) b.append(" ", el("i", "", more));
      const says = el("span", ["mute", "done", "", "bad"][mark], mark === "1" ? `Done · ${state}` : state);
      li.append(el("span", "mute", where), el("span", "", what), b, says);
      list.append(li);
    }
    return list;
  }
  let products = [];
  let productsAt = -Infinity;
  function readProducts() {
    if (now() - productsAt < 5000) return;
    productsAt = now();
    const all = [...network.peers.values()].filter((p) => p.reachable && p.device !== null);
    Promise.all(all.map((p) => p.danteProducts().catch(() => ""))).then((t) => {
      if (t.join("\0") === products.join("\0")) return;
      products = t;
      queueDraw();
    });
  }
  function hostView(v, d) {
    if (d.dante) readProducts();
    const rows = d.streams.map((x) => [x.name, String(x.channels), x.format, x.destination, x.seenBy]);
    const none = el("p", "empty", d.dante ? DANTE_ONLY_SHORT : NONE);
    return [
      block("Device", el("p", "quiet", d.dante ? "Read only · Dante device" : "Read only · not an Anyway engine"), facts([...d.facts, ...(d.dante ? productFacts(products, d.key.slice(5)) : [])])),
      ...(d.dante ? [block("Receive steps", danteSteps(v, d.key.slice(5)), danteGuide())] : []),
      block("Streams", rows.length ? grid("Streams", ["Name", "#Ch", "Format", "Destination", "Seen by"], rows) : none),
    ];
  }
  function clockView(v, identity) {
    const c = v.clocks.find((x) => x.key === `clock:${identity}`);
    return [
      block(
        "Clock",
        el("p", "quiet", "Read only · not an Anyway engine"),
        facts([{ label: "Identity", value: identity }, ...(c ? c.rows : []), { label: "Followed by", value: v.followedBy.get(identity) || NONE }]),
      ),
    ];
  }
  function drawDevice(v) {
    const route = deviceRoute(location.hash);
    const key = route && route.kind === "engine" ? route.id : "";
    network.showDetail(key);
    const routeKey = route ? `${route.kind}:${route.id}` : "";
    const moved = routeKey !== shownDetail;
    shownDetail = routeKey;
    if (moved) locEdit = null;
    if (pickAsked && (pickAsked.key !== key || !pickStands(pickAsked, network.peer(key)?.snapshot()))) {
      if (pickAsked.key === key) say(`${pickAsked.name} channel ${pickAsked.k} · not done: ${SINCE}`);
      pickAsked = null;
    }
    ui.overview.hidden = Boolean(route);
    ui.device.hidden = !route;
    if (!route) {
      if (ui.device.firstChild) ui.device.replaceChildren();
      return;
    }
    if (!moved && down?.held && down.at.closest("#device :is(button, a, label, [type=checkbox])")) return;
    const active = document.activeElement;
    if (moved && active && ui.device.contains(active)) active.blur();
    else if (active && ui.device.contains(active) && ((active.tagName === "INPUT" && active.type === "text") || active.tagName === "TEXTAREA")) return;
    let name = route.id;
    let parts;
    if (route.kind === "engine" && !needRest(queueDraw)) {
      parts = [block("Device", el("p", "empty", restWords("view")))];
    } else if (route.kind === "engine") {
      const d = JSON.parse(v.core.devicePage(route.id));
      parts = d && d.id ? engineView(d) : [block("Device", el("p", "empty", "Not found"))];
      if (d) name = d.name;
    } else if (route.kind === "block") {
      const d = needRest(queueDraw) ? JSON.parse(v.core.blockView(network.homeKey, route.id)) : null;
      parts = d?.uid ? blockView(d) : [block(DANTE_OUT, el("p", "empty", d ? "Not found" : restWords("view")))];
      name = d?.name || DANTE_OUT;
    } else if (route.kind === "host") {
      const d = hostDetail(network.snapshots(), route.id);
      parts = hostView(v, d);
      name = d.name;
    } else {
      parts = clockView(v, route.id);
      name = `Clock ${route.id}`;
    }
    const crumb = el("p", "crumb");
    const back = el("a", "", "Matrix");
    back.href = "#";
    back.dataset.focus = "crumb";
    crumb.append(back, document.createTextNode(` / ${name}`));
    const focusOf = (x) => [x.dataset.edit ?? x.dataset.focus, x.dataset.id, x.dataset.k].join();
    const focusKey = !moved && active && ui.device.contains(active) && focusOf(active);
    ui.device.replaceChildren(crumb, ...parts);
    ui.device.dataset.engine = key;
    if (focusKey) {
      const again = [...ui.device.querySelectorAll("[data-edit], [data-focus]")].find((x) => focusOf(x) === focusKey);
      if (again) again.focus();
    }
  }
  let newSend = { name: "", channels: 2, from: 1 };
  const openEngine = () => ui.device.dataset.engine ?? "";
  function deviceEdit(t) {
    if (t.dataset.uid) return blockEdit(t);
    const key = openEngine();
    if (!key) return;
    const id = Number(t.dataset.id);
    if (!needRest()) return;
    const d = view && JSON.parse(view.core.devicePage(key));
    if (!d || !d.id) return;
    const done = () => {
      t.blur();
      draw();
    };
    switch (t.dataset.edit) {
      case "name": {
        if (t.value === t.dataset.was) return;
        act(`${d.name} renamed`, network.renameEngine(key, t.value), done);
        return;
      }
      case "location": {
        if (t.dataset.done) return;
        t.dataset.done = "1";
        closeSuggest(t);
        const typed = t.value;
        const text = JSON.parse(core.locationParse(typed)).text;
        if (text === d.location) {
          locEdit = null;
          return;
        }
        const q = JSON.parse(core.locationQuestion(peersJson(), key, typed));
        if (q && q.ask) {
          locEdit = { key, typed, question: q };
          t.blur();
          draw();
          ui.device.querySelector("button[data-edit='loc-take']")?.focus();
          return;
        }
        locEdit = null;
        const write = network.setLocation(key, text).catch((err) => {
          delete t.dataset.done;
          throw err;
        });
        act(`${d.name} location`, write, done);
        return;
      }
      case "send-name": {
        if (t.value === t.dataset.was) return;
        const name = t.value;
        ask(
          `Rename ${t.dataset.was} to ${name}? What receives it by name goes silent until pointed at the new name.`,
          () => act(`${t.dataset.was} renamed`, network.edit(key, (p) => sendNamePlan(p, id, name), "renaming a send"), done),
          "Rename",
          () => {
            t.value = t.dataset.was;
            t.blur();
          },
        );
        return;
      }
      case "sub-delay": {
        const typed = t.value.trim().replace(/\s*ms$/, "").replace(",", ".");
        if (typed === t.dataset.was) return;
        const ms = typed === "" ? 0 : Number(typed);
        if (typed !== "" && !(ms >= 1 && ms <= 250)) {
          t.value = t.dataset.was;
          say(`${t.dataset.name} delay · not done: 1 to 250 ms, or empty for automatic`);
          return;
        }
        act(`${t.dataset.name} delay ${typed === "" ? "automatic" : `${typed} ms`}`, network.on(key, "setDelay", id, Math.round(ms * 1000)), done);
        return;
      }
      case "send-address": {
        if (t.value.trim() === t.dataset.was) return;
        const back = () => {
          t.value = t.dataset.was;
          t.blur();
        };
        const at = parseAddress(t.value);
        if (!at) {
          back();
          say(`${t.dataset.name} address · not done: a.b.c.d:port`);
          return;
        }
        const address = `${at.group}:${at.port}`;
        ask(
          `Send ${t.dataset.name} to ${address}? What receives it goes silent until it follows the new address.`,
          () => act(`${t.dataset.name} address ${address}`, network.on(key, "setSendAddress", id, at), done),
          "Change",
          back,
        );
        return;
      }
      case "sub-label": {
        if (t.value === t.dataset.was) return;
        const sub = d.receives.find((x) => x.id === id);
        act(`${sub ? sub.name : "subscription"} label`, network.edit(key, (p) => subLabelPlan(p, id, t.value), "a label"), done);
        return;
      }
      case "send-ch": {
        const n = Number(t.value);
        const was = Number(t.dataset.was);
        const s = d.sends.find((x) => x.id === id);
        const go = () => act(`${s ? s.name : "send"}: ${n} ch`, network.edit(key, (p) => sendChannelsPlan(p, id, n), "channels"), done);
        const keepIt = () => {
          t.value = t.dataset.was;
          t.blur();
        };
        if (n < was) {
          const which = n + 1 === was ? `channel ${was}` : `channels ${n + 1} to ${was}`;
          ask(`Drop ${which} of ${s ? s.name : "this send"}? What receives ${n + 1 === was ? "it" : "them"} goes silent.`, go, "Drop", keepIt);
        } else {
          ask(`Give ${s ? s.name : "this send"} ${n} channels? What receives it drops out briefly while it joins again.`, go, "Change", keepIt);
        }
        return;
      }
      case "send-on":
      case "sub-on": {
        const on = t.checked;
        const what = `${t.dataset.name} ${on ? "on" : "off"}`;
        const go = () => act(what, network.edit(key, (p) => enablePlan(p, id, on), what), done);
        if (on) go();
        else {
          const q =
            t.dataset.edit === "send-on"
              ? `Turn ${t.dataset.name} off? Everything that receives it goes silent.`
              : `Turn ${t.dataset.name} off? Its outputs go silent.`;
          ask(q, go, "Turn off", () => {
            t.checked = true;
            t.blur();
          });
        }
        return;
      }
      case "clock-role": {
        act(`${d.name} clock role`, network.setClockRole(key, t.value), done);
        return;
      }
      case "new-send-name": {
        newSend.name = t.value;
        t.dataset.was = t.value;
        return;
      }
      case "new-send-ch": {
        newSend.channels = Number(t.value);
        return;
      }
      case "new-send-from": {
        newSend.from = Number(t.value);
        return;
      }
      case "send-pick": {
        const k = Number(t.dataset.k);
        const input = Number(t.value);
        const s = d.sends.find((x) => x.id === id);
        if (!input && k === s?.inputs.length) {
          const go = () => act(`${s.name} channel ${k}`, network.pick(key, id, k, 0), done);
          const keepIt = () => {
            t.value = t.dataset.was;
            t.blur();
          };
          ask(`Drop channel ${k} of ${s.name}? What receives it goes silent.`, go, "Drop", keepIt);
          return;
        }
        const sure = s?.silent && network.notes().notOpened === 0;
        if (mode === "edit" && s && !sure) {
          const was = s.inputs[k - 1]?.index;
          pickAsked = input === was ? null : { key, who: engineId(network.peer(key)?.snapshot()), id, k, input, name: s.name, was };
          t.blur();
          draw();
          setTimeout(() => ui.device.querySelector("button[data-edit='pick-cancel']")?.focus(), 0);
          return;
        }
        pickAsked = null;
        act(`${s ? s.name : "send"} channel ${k}`, network.pick(key, id, k, input), done);
        return;
      }
      case "port-count": {
        const output = t.dataset.dir === "out";
        const n = Number(t.value);
        const was = Number(t.dataset.was);
        const what = output ? "outputs" : "inputs";
        const go = () => act(`${d.name}: ${n} ${what}`, network.edit(key, (p) => portCountPlan(p, output, n), what), done);
        if (n < was) {
          ask(
            `Take ${what} ${n + 1}${n + 1 === was ? "" : ` to ${was}`} away from ${d.name}? Routes on them are kept in the patch, missing, until they are back.`,
            go,
            "Take away",
            () => {
              t.value = t.dataset.was;
              t.blur();
            },
          );
        } else go();
        return;
      }
      case "port-name": {
        if (t.value === t.dataset.was) return;
        const output = t.dataset.dir === "out";
        act(`${output ? "Output" : "Input"} ${id} renamed`, network.renamePort(key, output, id, t.value), done);
        return;
      }
      case "path2": {
        const address = t.value.trim();
        if (!address) return;
        const name = t.dataset.name;
        const keepIt = () => {
          t.value = "";
          t.blur();
        };
        const q = t.dataset.set
          ? `Add a second path for ${name} at ${address}? It joins the stream again: a short fade.`
          : `Add a second path for ${name} at ${address}? It is made again to take one: its outputs drop out briefly.`;
        ask(
          q,
          () => act(`${name}: second path`, network.edit(key, (p) => secondPathPlan(p, id, address), "a second path"), done),
          "Add",
          keepIt,
        );
        return;
      }
      default:
    }
  }
  ui.device.addEventListener("change", (ev) => {
    const t = ev.target.closest("[data-edit]");
    if (t && t.tagName !== "BUTTON") deviceEdit(t);
  });
  ui.device.addEventListener("input", (ev) => {
    const t = ev.target;
    if (t.dataset.edit === "sdp-text") pasted = { key: openEngine(), text: t.value, why: "" };
    if (!(t instanceof HTMLInputElement) || t.dataset.edit !== "location") return;
    delete t.dataset.done;
    if (locEdit && locEdit.question) {
      locEdit = null;
      t.parentElement.querySelector(".dup")?.remove();
      t.removeAttribute("aria-describedby");
    }
    suggestLocations(t);
  });
  function focusLocation() {
    draw();
    ui.device.querySelector("input[data-edit='location']")?.focus();
  }
  ui.device.addEventListener("keydown", (ev) => {
    const t = ev.target;
    if (ev.key === "Escape" && pickAsked && t instanceof Element && t.closest(".picks-inline")) {
      ev.preventDefault();
      ev.stopPropagation();
      answerPick(false);
      return;
    }
    if (ev.key === "Escape" && t instanceof Element && t.closest(".dup") && locEdit) {
      ev.preventDefault();
      ev.stopPropagation();
      locEdit = null;
      focusLocation();
      return;
    }
    if (!(t instanceof HTMLInputElement) || t.type !== "text") return;
    if (t.dataset.edit === "location") {
      const list = t.parentElement.querySelector("ul.suggest");
      const open = list && !list.hidden;
      if ((ev.key === "ArrowDown" || ev.key === "ArrowUp") && moveSuggest(t, ev.key === "ArrowDown" ? 1 : -1)) {
        ev.preventDefault();
        return;
      }
      if (ev.key === "Enter") {
        const at = open && list.querySelector("li[aria-selected='true'] button");
        if (at) t.value = at.dataset.text;
        ev.preventDefault();
        deviceEdit(t);
        t.blur();
        return;
      }
      if (ev.key === "Escape" && open) {
        ev.preventDefault();
        ev.stopPropagation();
        closeSuggest(t);
        return;
      }
      if (ev.key === "Escape" && locEdit) {
        locEdit = null;
        t.value = t.dataset.was;
        t.blur();
        draw();
        return;
      }
    }
    if (ev.key === "Enter") {
      ev.preventDefault();
      t.blur();
    } else if (ev.key === "Escape") {
      t.value = t.dataset.was;
      t.blur();
    }
  });
  ui.device.addEventListener("mousedown", (ev) => {
    if (ev.target.closest("ul.suggest")) ev.preventDefault();
  });
  function answerPick(yes) {
    const q = pickAsked;
    pickAsked = null;
    const back = () => {
      draw();
      ui.device.querySelector(`select[data-edit="send-pick"][data-id="${q.id}"][data-k="${q.k}"]`)?.focus();
    };
    if (!yes) return back();
    const plan = (p) => (pickStands(q, p) ? pickPlan(p, q.id, q.k, q.input) : { error: SINCE });
    act(`${q.name} channel ${q.k}`, network.edit(q.key, plan, "an input"), back);
  }
  ui.device.addEventListener("click", (ev) => {
    const said = ev.target.closest(".picks-inline button");
    if (said && pickAsked) return answerPick(said.dataset.edit === "pick-change");
    const offer = ev.target.closest("ul.suggest button");
    if (offer) {
      const t = offer.closest(".loc-field").querySelector("input");
      t.value = offer.dataset.text;
      deviceEdit(t);
      t.blur();
      return;
    }
    const answer = ev.target.closest("button[data-edit='loc-take'], button[data-edit='loc-keep']");
    if (answer && locEdit) {
      if (!needRest()) return;
      const key = openEngine();
      const e = locEdit;
      locEdit = null;
      const text = answer.dataset.edit === "loc-take" ? e.question.text : JSON.parse(core.locationParse(e.typed)).text;
      const d = view && JSON.parse(view.core.devicePage(key));
      act(`${d && d.name ? d.name : "engine"} location`, network.setLocation(key, text), focusLocation);
      return;
    }
    const add = ev.target.closest("button[data-edit='new-send']");
    if (add) {
      if (!needRest()) return;
      const key = openEngine();
      const d = view && JSON.parse(view.core.devicePage(key));
      if (!d || !d.id) return;
      const name = (ui.device.querySelector("[data-edit='new-send-name']")?.value ?? newSend.name).trim();
      const first = d.inputs.findIndex((p) => p.index === newSend.from);
      const picked = d.inputs.slice(Math.max(0, first)).concat(d.inputs).slice(0, Math.min(newSend.channels, d.inputs.length)).map((p) => p.index);
      act(`${name || "send"} added`, network.edit(key, (p) => newSendPlan(p, name, picked), "a new send"), () => {
        newSend = { name: "", channels: 2, from: 1 };
        draw();
      });
      return;
    }
    const sdp = ev.target.closest("button[data-edit='sdp-add'], button[data-focus^='sdp']");
    if (sdp) return sdpPress(sdp);
    const rm = ev.target.closest("button[data-edit='path2-remove']");
    if (rm) {
      const key = openEngine();
      const id = Number(rm.dataset.id);
      ask(
        `Remove the second path of ${rm.dataset.name}? It joins the stream again on one path: a short fade.`,
        () => act(`${rm.dataset.name}: second path removed`, network.edit(key, (p) => removePathPlan(p, id), "removing a second path"), () => draw()),
        "Remove",
      );
      return;
    }
    if (ev.target.closest("button[data-edit='identify']")) {
      const on = openEngine();
      const go = () => act("Identify, 10 s", network.on(on, "identifyNow"));
      network.on(on, "identifyBy").then(
        (by) => (by === "Tone" ? ask("A quiet tone for 10 s, on the outputs with no route?", go, "Play the tone") : by === "Nothing to show" ? say("Identify · not done: that computer has no screen or free output") : go()),
        (err) => say(`Identify · not done: ${refusalText(err && err.message)}`),
      );
      return;
    }
    const b = ev.target.closest("button[data-edit='repick']");
    if (!b) return;
    const key = openEngine();
    const id = Number(b.dataset.id);
    ask(
      `Give ${b.dataset.name} a new address? What receives it goes silent until it follows the new one.`,
      () =>
        act(
          `${b.dataset.name}: new address`,
          network.repickSend(key, id),
        ),
      "New address",
    );
  });
  window.addEventListener("hashchange", () => {
    if (tracedIn === "sheet" && deviceRoute(location.hash)) {
      traced = null;
      tracer = null;
      tracerSel = null;
    }
    draw();
    window.scrollTo(0, 0);
  });
  document.addEventListener("keydown", (ev) => {
    const typing = ev.target instanceof HTMLTextAreaElement || (ev.target instanceof HTMLInputElement && ev.target.type === "text");
    if (ev.key !== "Escape" || typing || (ui.dialog && ui.dialog.open)) return;
    if (traced !== null || listOpen) closeTrace();
    else if (deviceRoute(location.hash)) location.hash = "";
  });
  let lastFocused = null;
  let focus = kept("anyway-route-focus") ?? "";
  let focusSig = "";
  function drawFocus(v) {
    const devices = JSON.parse(v.core.devices()).map((d) => [d.key, d.name]);
    const at = readFocus(focus, devices.map((d) => d[0]));
    const sig = JSON.stringify([devices, at]);
    if (sig !== focusSig) {
      focusSig = sig;
      ui.focus.replaceChildren(...[["", "All devices"], ...devices].map(([k, n]) => {
        const o = el("option", "", n);
        o.value = k;
        return o;
      }));
      ui.focus.value = at;
    }
    ui.focus.disabled = mode === "locked";
    ui.side.hidden = phoneQ.matches;
    v.focused = at && !phoneQ.matches ? v.core.focus(at) : null;
    lastFocused = v.focused;
    v.focus = at;
  }
  ui.focus.addEventListener("change", () => {
    focus = ui.focus.value;
    keep("anyway-route-focus", focus);
    queueDraw();
  });
  let treeOptions = (() => {
    try {
      const v = JSON.parse(kept("anyway-route-tree") || "{}");
      return { problemsOnly: v.problemsOnly === true, fromHere: typeof v.fromHere === "string" ? v.fromHere : "" };
    } catch {
      return { problemsOnly: false, fromHere: "" };
    }
  })();
  let treeDevice = treeOptions.fromHere;
  let treeSig = "";
  const keepTree = () => keep("anyway-route-tree", JSON.stringify(treeOptions));
  function stateOf(step, square) {
    const s = el("span", "");
    if (square) {
      const m = el("span", "mk");
      m.dataset.kind = square;
      s.append(m);
    }
    s.append(document.createTextNode(step.mark === "afterProblem" ? "after a problem" : step.words));
    return s;
  }
  const countOf = (n) => (n === null || n === undefined ? "—" : String(n));
  const pre = (t) => el("span", "pre", t);
  const rootName = (r) => (r.device === NOT_FOUND || r.device === DESCRIBED ? [document.createTextNode(r.name)] : [document.createTextNode(r.deviceName), pre(` · ${r.name}`)]);
  function openButton(tree, from, ...kids) {
    const b = el("button", "open");
    b.type = "button";
    b.dataset.tree = tree;
    b.append(...kids);
    b.addEventListener("click", () => openTrace(from, b));
    return b;
  }
  function chevron(key, label, folded_) {
    const b = foldButton(key, "");
    b.querySelector(".fold-name").remove();
    b.setAttribute("aria-label", `${folded_ ? "Unfold" : "Fold"} ${label}`);
    return b;
  }
  function treeRow(cls, cells) {
    const tr = el("tr", cls);
    tr.append(...cells);
    return tr;
  }
  const td = (cls, ...kids) => {
    const c = el("td", cls);
    c.append(...kids);
    return c;
  };
  const blank = () => td("");
  function treeRows(t) {
    const rows = [];
    const prefix = (loc, place) => [loc, place].filter(Boolean).join(" / ");
    if (t.here) {
      const h = t.here;
      const loc = (words) => {
        const c = td("");
        c.colSpan = 5;
        c.textContent = words;
        return treeRow("loc", [c]);
      };
      rows.push(loc("Feeds it"));
      for (const { location, root: r } of h.above) {
        const b = r.branches[0];
        const where = prefix(location, r.place);
        rows.push(
          treeRow("branch", [
            td("", openButton(`a:${r.key}`, r.from, ...(where ? [pre(`${where} / `)] : []), ...rootName(r), pre(b ? ` · ch ${b.channels}` : ""))),
            td(r.step.mark === "problem" ? "problem" : "", stateOf(r.step, r.square)),
            blank(),
            blank(),
            td("", r.step.clock),
          ]),
        );
      }
      rows.push(
        treeRow("here", [
          td("", ...(h.located ? [pre(`${h.located} / `)] : []), document.createTextNode(h.deviceName)),
          blank(),
          blank(),
          blank(),
          td("", h.clock),
        ]),
      );
      for (const [word, lines] of [["Receives", h.receives], ["Sends", h.sends]]) {
        for (const ln of lines) {
          const counts = ln.step.kind === "receive" ? [td("num", countOf(ln.step.lost)), td("num", countOf(ln.step.late))] : [blank(), blank()];
          rows.push(treeRow("root", [td("", document.createTextNode(`${word} `), pre(`· ${ln.words}`)), td(ln.step.mark === "problem" ? "problem" : "", stateOf(ln.step, ln.square)), ...counts, blank()]));
        }
      }
      rows.push(loc("It feeds"));
      for (const { root, branch: b } of h.below) {
        rows.push(
          treeRow("branch", [
            td("", openButton(`b:${root}\u0001${b.device}`, b.from, ...(b.place ? [pre(`${b.place} / `)] : []), document.createTextNode(b.deviceName), pre(` · ch ${b.channels}`))),
            td(b.step.mark === "problem" ? "problem" : "", stateOf(b.step, b.square)),
            td("num", countOf(b.step.lost)),
            td("num", countOf(b.step.late)),
            td("", b.step.clock),
          ]),
        );
      }
      return rows;
    }
    for (const l of t.locations) {
      const c = td("");
      c.colSpan = 5;
      c.append(foldButton(`t:${l.key}`, l.name, l.name));
      rows.push(treeRow("loc", [c]));
      for (const r of l.roots) {
        const g = el("span", "g");
        if (r.branches.length || r.folded) g.append(chevron(`t:${r.key}`, `${r.deviceName} · ${r.name}`, r.folded));
        else g.textContent = "▸";
        const name = openButton(`r:${r.key}`, r.from, ...(r.place ? [pre(`${r.place} / `)] : []), ...rootName(r), pre(` · ${r.count} ch`));
        const state = td(r.step.mark === "problem" ? "problem" : "", stateOf(r.step, r.square));
        if (!r.branches.length && !r.folded) state.append(document.createTextNode(" "), pre("· no receives"));
        rows.push(treeRow("root", [td("", g, name), state, blank(), blank(), td("", r.step.clock)]));
        for (const b of r.branches) {
          rows.push(
            treeRow("branch", [
              td("", openButton(`b:${r.key}\u0001${b.device}`, b.from, ...(b.place ? [pre(`${b.place} / `)] : []), document.createTextNode(b.deviceName), document.createTextNode(` · ch ${b.channels}`))),
              td(b.step.mark === "problem" ? "problem" : "", stateOf(b.step, b.square)),
              td("num", countOf(b.step.lost)),
              td("num", countOf(b.step.late)),
              td("", b.step.clock),
            ]),
          );
          for (const run of b.runs) {
            rows.push(treeRow("leaf", [td("", el("span", "kind", run.kind), document.createTextNode(run.labels.join(" · "))), td(run.mark === "problem" ? "problem" : "", document.createTextNode(run.words)), blank(), blank(), blank()]));
          }
        }
      }
    }
    return rows;
  }
  function treeItems(t) {
    const items = [];
    const li = (cls, ...kids) => {
      const n = el("li", cls);
      n.append(...kids);
      return n;
    };
    const v = (...kids) => {
      const s = el("span", "v");
      s.append(...kids);
      return s;
    };
    const line = (name, tail, step, square, clock = true) => {
      const counts = step.kind === "receive" ? ` · ${countOf(step.lost)} lost · ${countOf(step.late)} late` : "";
      const second = el("span", "v");
      const state = stateOf(step, square);
      if (step.mark === "problem") state.className = "problem";
      second.append(state, document.createTextNode(`${counts}${clock && step.clock ? ` · clock ${step.clock}` : ""}`));
      const first = el("span", "");
      first.append(...name, v(document.createTextNode(tail)));
      return [first, second];
    };
    const prefix = (loc, place) => [loc, place].filter(Boolean).join(" / ");
    if (t.here) {
      const h = t.here;
      const hd = (words) => li("loc", document.createTextNode(words));
      items.push(hd("Feeds it"));
      for (const { location, root: r } of h.above) {
        const w = prefix(location, r.place);
        const b = r.branches[0];
        items.push(li("branch", openButton(`a:${r.key}`, r.from, ...line([...(w ? [pre(`${w} / `)] : []), ...rootName(r)], b ? ` · ch ${b.channels}` : "", r.step, r.square))));
      }
      items.push(li("root", el("span", "", `${h.located ? `${h.located} / ` : ""}${h.deviceName}${h.clock ? ` · clock ${h.clock}` : ""}`)));
      for (const [word, lines] of [["Receives", h.receives], ["Sends", h.sends]])
        for (const ln of lines) items.push(li("branch", ...line([document.createTextNode(word)], ` · ${ln.words}`, ln.step, ln.square)));
      items.push(hd("It feeds"));
      for (const { root, branch: b } of h.below) {
        const w = b.place;
        items.push(li("branch", openButton(`b:${root}\u0001${b.device}`, b.from, ...line([...(w ? [pre(`${w} / `)] : []), document.createTextNode(b.deviceName)], ` · ch ${b.channels}`, b.step, b.square))));
      }
      return items;
    }
    for (const l of t.locations) {
      items.push(li("loc", foldButton(`t:${l.key}`, l.name, l.name)));
      for (const r of l.roots) {
        const row = el("span", "row");
        const parts = line([...(r.place ? [pre(`${r.place} / `)] : []), ...rootName(r)], ` · ${r.count} ch`, r.step, r.square, false);
        if (r.branches.length || r.folded) {
          const b = el("button", "fold root-line");
          b.type = "button";
          b.dataset.fold = `t:${r.key}`;
          b.setAttribute("aria-expanded", r.folded ? "false" : "true");
          b.setAttribute("aria-label", `${r.folded ? "Unfold" : "Fold"} ${r.deviceName} · ${r.name}`);
          if (r.folded) parts[0].prepend(el("span", "g", "▸ "));
          b.append(...parts);
          row.append(b);
        } else {
          row.append(el("span", "g", "▸"));
          row.append(openButton(`r:${r.key}`, r.from, ...parts));
        }
        items.push(li("root", row));
        for (const b of r.branches) {
          items.push(li("branch", openButton(`b:${r.key}\u0001${b.device}`, b.from, ...line([...(b.place ? [pre(`${b.place} / `)] : []), document.createTextNode(b.deviceName)], ` · ch ${b.channels}`, b.step, b.square))));
          for (const run of b.runs) {
            items.push(li("leaf", el("span", "kind", run.kind), el("span", run.mark === "problem" ? "problem" : "", `${run.labels.join(" · ")}${run.words ? ` · ${run.words}` : ""}`)));
          }
        }
      }
    }
    return items;
  }
  function drawTree(v) {
    const on = !deviceRoute(location.hash) && tabOf(location.hash) === "tree";
    if (!on) return;
    if (!needRest(queueDraw)) {
      const td = el("td", "quiet", restWords("view"));
      const tr = el("tr");
      tr.append(td);
      ui.tree.replaceChildren(tr);
      [ui.tree.hidden, ui.ptree.hidden, treeSig] = [false, true, ""];
      return;
    }
    const devices = JSON.parse(v.core.devices());
    const keys = devices.map((d) => d.key);
    const here = treeOptions.fromHere && keys.includes(treeOptions.fromHere) ? treeOptions.fromHere : "";
    if (!treeDevice || !keys.includes(treeDevice)) treeDevice = keys[0] ?? "";
    const small = phoneQ.matches;
    const t = JSON.parse(v.core.tree(JSON.stringify({ problemsOnly: treeOptions.problemsOnly, fromHere: here || null, folds: [...folded] })));
    const sig = JSON.stringify([t, small, devices, here, treeDevice, treeOptions.problemsOnly]);
    if (sig === treeSig) return;
    treeSig = sig;
    const active = document.activeElement;
    const at = active && active.dataset && (active.dataset.fold || active.dataset.tree) ? active.dataset : null;
    ui.treeSide.hidden = small;
    ui.treeTools.hidden = !small;
    ui.treePick.hidden = !small || !here;
    ui.tree.hidden = small;
    ui.ptree.hidden = !small;
    $("tree-problems").checked = treeOptions.problemsOnly;
    $("tree-here").checked = here !== "";
    attr($("tree-problems-b"), "aria-pressed", treeOptions.problemsOnly ? "true" : "false");
    attr($("tree-here-b"), "aria-pressed", here ? "true" : "false");
    for (const sel of [$("tree-device"), $("tree-device-b")]) {
      sel.replaceChildren(
        ...devices.map((d) => {
          const o = el("option", "", d.name);
          o.value = d.key;
          return o;
        }),
      );
      sel.value = here || treeDevice;
      sel.disabled = !here && sel === $("tree-device-b");
    }
    $("tree-device").disabled = here === "";
    if (small) {
      ui.ptree.replaceChildren(...treeItems(t));
    } else {
      const head = el("tr", "");
      const heads = t.here ? [`From here · ${t.here.deviceName}, one step each way`, "State", "Lost", "Late", "Clock"] : ["Send → receive → where it goes", "State", "Lost", "Late", "Clock"];
      heads.forEach((w, i) => {
        const th = el("th", i === 2 || i === 3 ? "num" : "", w);
        th.scope = "col";
        if (i === 2 || i === 3) th.title = "In the last 2 s";
        head.append(th);
      });
      const thead = el("thead");
      thead.append(head);
      const tbody = el("tbody");
      tbody.append(...treeRows(t));
      ui.tree.replaceChildren(thead, tbody);
    }
    if (at) {
      const again = at.fold ? byData(document, "button.fold", { fold: at.fold }) : byData(document, "button.open", { tree: at.tree });
      if (again) again.focus();
    }
  }
  $("tree-problems").addEventListener("change", (ev) => {
    treeOptions.problemsOnly = ev.target.checked;
    keepTree();
    queueDraw();
  });
  $("tree-problems-b").addEventListener("click", () => {
    treeOptions.problemsOnly = !treeOptions.problemsOnly;
    keepTree();
    queueDraw();
  });
  const hereOn = (on) => {
    treeOptions.fromHere = on ? treeDevice : "";
    keepTree();
    queueDraw();
  };
  $("tree-here").addEventListener("change", (ev) => hereOn(ev.target.checked));
  $("tree-here-b").addEventListener("click", () => hereOn(!treeOptions.fromHere));
  for (const id of ["tree-device", "tree-device-b"]) {
    $(id).addEventListener("change", (ev) => {
      treeDevice = ev.target.value;
      if (treeOptions.fromHere) treeOptions.fromHere = treeDevice;
      keepTree();
      queueDraw();
    });
  }
  for (const root of [ui.tree, ui.ptree]) {
    root.addEventListener("click", (ev) => {
      const fold = ev.target.closest("button.fold");
      if (fold) toggleFold(fold.dataset.fold);
    });
  }
  function draw() {
    if (!network) return;
    words?.names([...network.peers.values()].map((p) => peerSnapshot(p)));
    look();
    drawIdentify(network.peer(network.homeKey));
    drawAll();
    look(true);
    drawnAt = performance.now();
  }
  let homeSeen = false;
  let listCache = null;
  let toGive = [];
  function giveLists(peers) {
    const idle = toGive.length === 0;
    toGive = peers.map((p) => p.key);
    if (idle) setTimeout(giveNext, 0);
  }
  function giveNext() {
    const key = toGive.shift();
    const p = key === undefined ? null : network.peer(key);
    if (p && listCache && !listCache.holds(p)) listCache.give(p);
    if (toGive.length) setTimeout(giveNext, 0);
    else queueSoon();
  }
  function drawAll() {
    const last = view;
    view = buildView(network.snapshots(), { eventCutoffs: cutoffs, knownLeaders: trusted, now: Date.now(), alarmsSeen, settleMs: 10_000, home: network.homeKey, lists: (listCache ??= new ListCache()), later: giveLists });
    if (last && last.core) last.core.free();
    if (lastFocused) lastFocused.free();
    lastFocused = null;
    drawFocus(view);
    drawDevice(view);
    const small = phoneQ.matches;
    const columns = columnsOf(view);
    const rowList = rowsOf(view);
    const own = network.peer(network.homeKey);
    drawListen(own);
    homeSeen ||= !own || own.isAnyway === false || ["waiting", "closed"].includes(own.link.state) || view.receives.some((d) => d.key === network.homeKey && d.ready);
    const empty = view.receives.length === 0 || !homeSeen;
    ui.emptyRouting.hidden = !empty;
    ui.matrix.hidden = empty;
    $("grid-key").hidden = empty;
    const late = rowList.some((r) => r.group?.late);
    if (late === $("over-key").hidden) $("over-key").hidden = !late;
    const { followed, of } = network.levelEngines;
    text($("levels-of"), followed < of ? `Levels of ${followed} of ${of} devices` : "");
    ui.matrix.parentElement.classList.toggle("phone-grid", small);
    const sig = JSON.stringify([
      columns.map(
        (c) =>
          c.key +
          c.edge +
          (c.ch ? c.ch.label : "") +
          (c.empty ? String(c.device?.ready) : "") +
          (c.more ? c.more + String(c.open) : "") +
          (c.device ? c.device.name + c.device.place + c.device.located : c.name) +
          c.loc.name +
          (c.block ? c.block.name + (c.block.words ?? "") : ""),
      ),
      rowList.map((r) => [r.key, r.type === "group" ? [r.group.name, r.group.detail, r.group.title, r.group.missing, r.group.shared] : r.type === "channel" ? r.ch.label + "\0" + r.ch.input : [r.name, r.note ?? "", r.place ?? "", r.located ?? "", r.bad ?? ""]]),
      view.byLocation,
      view.focus,
    ]);
    if (sig !== shape) {
      const active = document.activeElement;
      const at =
        active && active.dataset
          ? { row: active.dataset.row, col: active.dataset.col, fold: active.dataset.fold, add: active.matches("button.add") }
          : null;
      const anchor = anchorNow(stood ? stood.grid : gridPlaces(ui.matrix, gridOf()));
      buildMatrix(view, columns, rowList);
      keepAnchor(anchor);
      shape = sig;
      if (at && (at.row || at.fold || at.add)) {
        const again = at.add ? ui.matrix.querySelector("button.add") : at.fold ? byData(document, "button.fold", { fold: at.fold }) : byData(document, "button.x", { row: at.row, col: at.col });
        if (again && again !== document.activeElement) again.focus({ preventScroll: true });
      }
    }
    updateMatrix(columns, rowList);
    drawStrip(columns, !empty);
    drawNetworks();
    drawLock();
    drawTrace();
    drawOrphans(view);
    drawDante(view);
    drawClocks(view);
    drawAlerts(view);
    drawEvents(view);
    drawTree(view);
    drawTabs();
    ui.others.hidden = view.others.length === 0;
    text(ui.others, view.others.length ? `Not Anyway devices: ${view.others.map((o) => o.name).join(", ")}` : "");
    const notes = network.notes();
    const skipped = [];
    if (notes.ignored.length) skipped.push(`Not opened, not on the local network: ${notes.ignored.join(", ")}`);
    if (notes.notOpened) skipped.push(`${notes.notOpened} more not opened (at most ${MAX_PEERS})`);
    ui.skipped.hidden = skipped.length === 0;
    text(ui.skipped, skipped.join(" · "));
    const servedBy = network.peer(network.homeKey);
    const link = servedBy ? servedBy.link : { state: "connecting" };
    ui.link.dataset.state = link.state;
    const live = link.state === "live";
    if (live && !homeWasLive) checkServed();
    homeWasLive = live;
    drawLink(view, link);
  }
  const linkSeen = new Map();
  let linkWas = { name: "", id: "" };
  let linkLive = false;
  function drawLink(v, link) {
    const names = new Map(v.receives.map((d) => [d.key, d.place ? `${d.place} / ${d.name}` : d.name]));
    const checking = network.checking && linkSum !== null;
    const sum = checking ? linkSum : linkSummary([...linkDevices(network.snapshots(), network.homeKey, names, linkSeen, Date.now(), network.attention.listened), ...network.goneDevices()]);
    const name = sum.name || location.host;
    ui.link.dataset.sign = sum.state;
    text(ui.linkWho, name);
    attr(ui.linkWho, "href", deviceHash("engine", network.homeKey));
    attr(ui.linkWho, "title", sum.text);
    text(ui.linkText, link.state === "closed" ? LINK_WORDS.closed : checking ? core.linkChecking() : sum.word || LINK_WORDS.connecting);
    attr(ui.linkSign, "title", sum.count);
    text(ui.linkSpoken, sum.spoken);
    ui.behind.hidden = !sum.behind;
    text(ui.behindText, sum.behind);
    text(ui.behindShow, sum.show);
    const title = sum.name ? `${sum.name} \u00b7 Anyway Route` : "Anyway Route";
    if (document.title !== title) document.title = title;
    const home = network.peer(network.homeKey);
    if (link.state === "live" && sum.name && home) {
      const aid = home.deviceInfo && home.deviceInfo !== home.infoBefore ? home.deviceInfo.aid : "";
      const none = home.unsupported.has("deviceInfo") || aid === NO_AID;
      if (aid || none) {
        const id = none ? "" : aid;
        const other = id && linkWas.id ? id !== linkWas.id : !linkLive && linkWas.name !== "" && linkWas.name !== sum.name;
        if (other) say(core.handedOnWords(sum.name, linkWas.name));
        linkWas = { name: sum.name, id };
        linkLive = true;
      }
    } else linkLive = false;
    linkSum = sum;
    drawUpdates(v);
    if (!ui.linkPanel.hidden) drawLinkPanel(sum);
  }
  const VERSIONS_MS = 60_000;
  const versionsOf = new Map();
  let versionsAt = -Infinity;
  let lookPressed = null;
  let updates = null;
  let settingsSig = "";
  async function readVersions() {
    versionsAt = now();
    const all = [...network.peers.values()].filter((p) => p.reachable && p.device !== null);
    await Promise.all(all.map((p) => p.versionFacts().then((t) => versionsOf.set(p.key, t), () => versionsOf.delete(p.key))));
  }
  function drawUpdates(v) {
    if (!needRest(queueDraw)) return;
    if (now() - versionsAt >= VERSIONS_MS || ![...versionsOf.keys()].includes(network.homeKey)) {
      if (now() - versionsAt >= 2000) readVersions().then(queueDraw);
    }
    const facts = [...versionsOf].map(([k, t]) => `${k}\u001f${t.replace(/[\u001e\u001f]/g, "")}\u001e`).join("");
    updates = JSON.parse(v.core.updates(network.homeKey, Math.floor(Date.now() / 86_400_000), facts));
    const u = updates;
    ui.newer.hidden = !u.out || kept("anyway-route-newer-hidden") === u.newest;
    text($("newer-text"), u.out);
    ui.look.parentElement.hidden = u.on === null;
    ui.look.checked = lookPressed ?? u.on === true;
    ui.look.disabled = mode === "locked" || lookPressed !== null;
    attr(ui.look.parentElement, "title", mode === "locked" ? LOCKED_WHY : u.title);
    const sig = JSON.stringify([u.label, u.said]);
    if (sig === settingsSig) return;
    settingsSig = sig;
    text($("look-label"), u.label);
    $("look-said").replaceChildren(...u.said.map((s) => el("p", "quiet", s)));
  }
  ui.settings.addEventListener("toggle", () => {
    versionsAt = -Infinity;
    queueDraw();
  });
  ui.look.addEventListener("change", () => {
    const on = ui.look.checked;
    const home = network.peer(network.homeKey);
    if (!home) return;
    lookPressed = on;
    const pressed = home.lookForVersions(on).then(async () => {
      await new Promise((r) => setTimeout(r, 1200));
      await readVersions();
      if (!versionsOf.get(home.key)?.startsWith(on ? "look=on" : "look=off")) throw new Error("the engine is pinned");
    });
    act(`${updates.label}: ${on ? "on" : "off"}`, pressed, () => (lookPressed = null));
  });
  for (const [tag, name] of Object.entries(TONGUES)) $("tongue").append(new Option(name, tag, false, tag === tongue));
  $("tongue").addEventListener("change", () => {
    keep("anyway-route-language", $("tongue").value);
    location.reload();
  });
  async function speak(glue) {
    const got = new Promise((done) => (needRest(done) ? done() : 0));
    const [m, file] = await Promise.all([
      import("./words.mjs"),
      fetch(`words-${tongue}.json`).then((r) => (r.ok ? r.json() : Promise.reject(new Error(`HTTP ${r.status}`)))),
      got,
    ]);
    if (needRest()) words = m.speak(glue, tongue, file, document);
  }
  $("newer-hide").addEventListener("click", () => {
    keep("anyway-route-newer-hidden", updates.newest);
    ui.newer.hidden = true;
  });
  function updateOrder(u) {
    const box = el("div", "updates");
    const list = el("ol");
    for (const [name, runs, command, note] of u.steps) {
      const li = el("li");
      li.append(el("bdi", "", name), ` \u00b7 ${runs}`, command ? el("code", "", command) : el("div", "", note));
      list.append(li);
    }
    box.append(el("p", "", u.order), list);
    return box;
  }
  let linkSum = null;
  let linkSig = "";
  let linkBuiltAt = -Infinity;
  let linkKeys = "";
  function drawLinkPanel(sum) {
    const sig = JSON.stringify([sum.count, sum.devices, updates?.steps]);
    const keys = JSON.stringify(sum.devices.map((d) => [d.name, d.gone]));
    if (sig === linkSig && ui.linkPanel.childElementCount) return;
    if (keys !== linkKeys) linkBuiltAt = performance.now();
    linkKeys = keys;
    linkSig = sig;
    const list = el("ul");
    for (const d of sum.devices) {
      const li = el("li");
      li.dataset.state = d.state;
      li.title = d.text;
      li.append(el("bdi", "", d.name), el("span", "", ` \u00b7 ${d.said}${d.connected ? " \u00b7 connected" : ""}`));
      if (d.gone) li.append(removeButton(sum.remove, `${sum.remove}: ${d.name}`, d.gone));
      list.append(li);
    }
    const head = el("p", "", sum.count);
    if (sum.removeAll) head.append(removeButton(sum.removeAll, sum.removeAll, null));
    ui.linkPanel.replaceChildren(head, list, ...(updates?.steps.length ? [updateOrder(updates)] : []));
  }
  function removeButton(words, label, id) {
    const b = el("button", "text", words);
    b.type = "button";
    b.setAttribute("aria-label", label);
    b.addEventListener("click", (ev) => {
      if (ev.detail !== 0 && performance.now() - linkBuiltAt < PRESS_SETTLE_MS) return say(MOVED_PAGE);
      network.forget(id);
      ui.linkSign.focus();
    });
    return b;
  }
  function openLinkPanel(open) {
    ui.linkPanel.hidden = !open;
    ui.linkSign.setAttribute("aria-expanded", open ? "true" : "false");
    if (open && linkSum) drawLinkPanel(linkSum);
  }
  ui.linkSign.addEventListener("click", () => openLinkPanel(ui.linkPanel.hidden));
  let shownAt = -Infinity;
  for (const b of [ui.behindShow, ui.newerShow])
    b.addEventListener("click", () => {
      shownAt = performance.now();
      openLinkPanel(true);
      ui.linkSign.focus();
    });
  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && !ui.linkPanel.hidden) {
      openLinkPanel(false);
      ui.linkSign.focus();
    }
  });
  let linkSwallow = false;
  document.addEventListener(
    "pointerdown",
    (ev) => {
      linkSwallow = false;
      if (ui.linkPanel.hidden || ui.linkPanel.contains(ev.target) || ui.linkSign.contains(ev.target) || ui.behindShow.contains(ev.target) || ui.newerShow.contains(ev.target)) return;
      if (performance.now() - shownAt >= PRESS_SETTLE_MS) openLinkPanel(false);
      linkSwallow = true;
      ev.preventDefault();
      ev.stopPropagation();
    },
    true,
  );
  document.addEventListener(
    "click",
    (ev) => {
      const swallow = linkSwallow && ev.detail !== 0;
      linkSwallow = false;
      if (!swallow) return;
      ev.preventDefault();
      ev.stopPropagation();
    },
    true,
  );
  let served = null;
  let homeWasLive = false;
  let partsAreStale = false;
  function partsStale() {
    if (partsAreStale) return;
    partsAreStale = true;
    ui.stale.hidden = false;
    text(ui.staleText, PARTS_NOTE);
  }
  function checkServed() {
    fetch("version.json", { cache: "no-store" })
      .then((r) => (r.ok ? r.json() : null))
      .then((now) => {
        if (!now || partsAreStale) return;
        const own = PAGE_ID !== "";
        if (!served && (!own || now.page === PAGE_ID)) served = now;
        const note = staleNote(own ? { engine: served ? served.engine : "", page: PAGE_ID } : served, now);
        ui.stale.hidden = note === "";
        text(ui.staleText, note);
      })
      .catch(() => {});
  }
  checkServed();
  $("stale-reload").addEventListener("click", () => location.reload());
  document.addEventListener("visibilitychange", () => {
    followLevels();
    if (!document.hidden && network) {
      network.wake();
      queueDraw();
    }
  });
  for (const q of [phoneQ, narrowQ]) if (typeof q.addEventListener === "function") q.addEventListener("change", screenChanged);
  setInterval(() => queueDraw(), 5000);
  import("./anyway_control_web.js")
    .then(async (glue) => {
      const firstPart = glueFault(PAGE_ID, glue) === "" ? await WebAssembly.compileStreaming(fetch("anyway_control_web_bg.wasm")) : null;
      if (firstPart === null || pairFault(PAGE_ID, WebAssembly.Module.exports(firstPart).map((e) => e.name)) !== "") {
        partsStale();
        ui.link.dataset.state = "closed";
        text(ui.linkText, "Closed");
        say(PARTS_NOTE);
        return;
      }
      const first = await glue.default({ module_or_path: firstPart });
      useCore(glue, async () => {
        const part = await inTime(REST_FETCH_MS, async (signal) => {
          const r = await fetch("anyway_control_web_rest.wasm", { signal });
          if (!r.ok) throw new Error(`HTTP ${r.status}`);
          return WebAssembly.compileStreaming(r);
        });
        const fault = pairFault(PAGE_ID, Object.keys(first), WebAssembly.Module.imports(part));
        if (fault !== "") {
          partsStale();
          throw stalePage(fault);
        }
        try {
          await WebAssembly.instantiate(part, { [`first-${PAGE_ID}`]: first });
        } catch (e) {
          if (e instanceof WebAssembly.LinkError) partsStale();
          throw e;
        }
      });
      setTimeout(() => preloadRest(undefined, queueDraw), REST_AFTER_MS);
      if (tongue !== "en") await Promise.race([speak(glue).then(queueDraw, () => (tongue = "en")), new Promise((r) => setTimeout(r, 5000))]);
      let edits = "";
      try {
        edits = sessionStorage.getItem("anyway-route-edits") ?? "";
      } catch {
      }
      lock = new glue.Lock(edits, clockNow());
      listOpen = /^[^\x06]+\x07/.test(edits);
      const named = extraEngines(location.search);
      network = new Network({
        homeUrl: `ws://${location.host}/`,
        extraUrls: named.urls,
        ignoredUrls: named.ignored,
        glue,
        WebSocketImpl: WebSocket,
        now,
        onChange: (soon) => (soon ? queueSoon() : queueDraw()),
        onLevels: levelsTold,
      });
      followLevels();
      queueDraw();
    })
    .catch((e) => {
      ui.link.dataset.state = "closed";
      text(ui.linkText, "Closed");
      say(`Cannot start: the control engine did not load (${String((e && e.message) || e).slice(0, 120)})`);
    });
}
if (typeof document !== "undefined" && document.documentElement && document.documentElement.dataset.page === "routing") {
  start();
}
