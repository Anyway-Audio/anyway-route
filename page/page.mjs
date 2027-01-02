// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The routing page: one module (docs/design/page-code.md, "The file").
//
// Strings from the network (names, addresses, reasons) are untrusted: they
// go into the page only as text (textContent, setAttribute), never as markup.

/** The model an Anyway Route engine's device manager reads. */
export const ROUTE_MODEL = "Anyway Route engine";

/**
 * The roles the page finds objects by (object numbers are not contract):
 * AnywayDevice, on every Anyway device; AnywayEngine, only on an engine
 * (capability bit 4); the standard transport object.
 */
export const DEVICE_ROLE = "Anyway Device";
export const ENGINE_ROLE = "Anyway Engine";
export const STREAMS_ROLE = "Streams";
/** The engine's object that changes a channel map by what differs (AnywayRoutes, docs/aes70.md). */
export const ROUTES_ROLE = "Anyway Routes";
/** The standard OcaIdentificationActuator of an engine that can show which computer it is (docs/aes70.md). */
export const IDENTIFY_ROLE = "Identify";

/** The device manager: AES70's fixed object 1 (the device's name, its operational state). */
export const DEVICE_MANAGER = 1;

/**
 * The engine's lists of levels (OcaNumericObserverList objects), by role path: what each send's
 * channels send, which the matrix shows; and what is received for each output, the card's inputs
 * and what its outputs play, which an open trace shows.
 */
export const LEVEL_LISTS = Object.freeze({
  sends: "Meters/Send Levels",
  receives: "Meters/Receive Levels",
  inputs: "Meters/Input Levels",
  outputs: "Meters/Output Levels",
});
/** The most engines whose levels one page follows. */
export const MAX_LEVEL_ENGINES = 16;
/** The lists the matrix needs, and those an open trace does too. */
export const MATRIX_LEVELS = Object.freeze(["sends", "receives"]);
export const TRACE_LEVELS = Object.freeze(["sends", "receives", "inputs", "outputs"]);

/** The time the page itself was running and reading (docs/design/page-code.md, "The page's own time"). */
export const BEAT_MS = 250;
export const BUSY_MS = 2000;
export const STOPPED_MS = 5000;
/**
 * After a stop the sign is held this long at least, and at most (Network.checking); and from when
 * on a failed attempt to reach an engine tells anything: a computer's own network needs a few
 * seconds after a sleep.
 */
export const CHECKING_MS = [5000, 20_000];
export const FAILED_TELLS_MS = 10_000;
export class Attention {
  constructor(now, post = (f) => f()) {
    this.now = now;
    this.post = post;
    this.ms = 0;
    this.listened = 0;
    this.last = now();
    /** When the page last went on after a stop; null before the first. */
    this.wokeAt = null;
  }

  /** Whether this beat ended a stop. */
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

  /** Stopped, and no beat has told of it yet. */
  get stopped() {
    return this.now() - this.last > STOPPED_MS;
  }
}

/** Runs a function behind what waits in the browser's queue now (sockets' messages too). */
function postBehind() {
  if (typeof MessageChannel !== "function") return undefined;
  const { port1, port2 } = new MessageChannel();
  const waiting = [];
  port1.onmessage = () => waiting.shift()?.();
  // In Node (the tests) it holds nothing open.
  port1.unref?.();
  return (f) => {
    waiting.push(f);
    port2.postMessage(0);
  };
}

/**
 * A device that leaves the list of those found within this time of its last word has said
 * goodbye (it was stopped as it should be). One that died is silent long before its entry in the
 * list runs out.
 */
export const GOODBYE_MS = 10_000;
/** The most devices kept that went without a goodbye, the newest. */
export const GONE_KEPT = 64;
/** How often in a row a device that could not be read whole is read again. */
export const HALF_READS = 3;
/** The AES70 keep-alive the page asks of each device (AES70-3 6.4): 10 s. */
export const KEEP_ALIVE_MS = 10000;

/**
 * How often the clock is read again (its offset and jitter are not raised),
 * and, while a subscription receives, its counts (never raised).
 */
export const CLOCK_POLL_MS = 2000;
/** How often each device is asked for its checks while "Ready check" is open. */
const CHECKS_MS = 4000;

/** Events shown, newest first, across the engines (GetEvents asks each for as many). */
export const EVENTS_SHOWN = 10;

/** Devices opened at most. */
export const MAX_PEERS = 64;

/** The most items one page of a paged list carries (AnywayEngine's GetStreamsSeen, GetDevicesFound, GetEvents). */
export const PAGE_MAX = 64;

/**
 * The first element under `root` matching `sel` whose data attributes are `data`'s. A row's key
 * holds U+0000 (between a stream's name and its address), which no CSS selector can match: a
 * selector's escapes read it as U+FFFD.
 */
export function byData(root, sel, data) {
  const want = Object.entries(data);
  for (const n of root.querySelectorAll(sel)) if (want.every(([k, v]) => n.dataset[k] === v)) return n;
  return null;
}

/** The device ID a device without one gives: zero. */
export const NO_AID = "0".repeat(32);

/**
 * The capability bits the page reads (the register's `caps`, page/numbers.json): 16, a Dante
 * device an engine found by Dante's own DNS-SD (`_netaudio-arc._udp`). Such a device found has
 * no AES70 (no WebSocket URL), its bare address, and its EUI-64 (its PTP clock's identity) in
 * the first 8 bytes of its device ID.
 */
export const CAPS = Object.freeze({ danteFound: 16, settablePorts: 17 });

/**
 * The most outputs, and the most inputs, a device with settable ports has (the register's
 * `max_settable_ports`): a virtual sound card's, set from 0 to 64 each.
 */
export const MAX_SETTABLE_PORTS = 64;

/**
 * Whether an engine's outputs and inputs are set by a person (capability bit 17: a virtual
 * sound card, AddPort and DeletePort on its transport object), not its hardware's.
 */
export const portsSettable = (peer) =>
  Boolean(peer && peer.deviceInfo) && ((Number(peer.deviceInfo.caps) >>> CAPS.settablePorts) & 1) === 1;

/** What the Dante device at `host` says of itself, as facts, by engines' answers (`danteProducts`): only what it does say. */
export function productFacts(answers, host) {
  for (const line of answers.flatMap((t) => t.split("\n"))) {
    const [maker, model, version, at = ""] = line.split("\t");
    if (at.split(" ").includes(host)) return [["Maker", maker], ["Model", model], ["Firmware", version]].filter((f) => f[1]).map(([label, value]) => ({ label, value }));
  }
  return [];
}

/** Whether a device found is a Dante device (capability bit 16). */
export const isDanteFound = (f) => Boolean(f) && ((Number(f.caps) >>> CAPS.danteFound) & 1) === 1;

/**
 * What a Dante device that sends no AES67 stream says: `DANTE_ONLY_SHORT` on the Send side (a
 * link to its view, the whole hint in its title), the whole hint `DANTE_ONLY` in its view.
 */
export const DANTE_ONLY = "To hear it here, turn on AES67 and create a multicast flow in Dante Controller";
export const DANTE_ONLY_SHORT = "no AES67 flow";

/**
 * The delay to Dante that the engine's words for a Dante output block's channel ask for (`reason`: "… too
 * late for a delay of 5 ms: choose 10 ms"), when the lines have another now (`now`, ms); else
 * null. The engine offers one only where it covers how late the source is measured to be; "too
 * late for any delay", or not measured yet, asks for none.
 */
export function lateRemedy(reason, now) {
  const m = /\bchoose (\d+) ms\b/.exec(String(reason ?? ""));
  const ms = m ? Number(m[1]) : null;
  return ms !== null && ms !== Number(now) ? ms : null;
}

/**
 * A Dante device's clock identity, as the engines write one (`00-1D-C1-FF-FE-12-34-56`), from its
 * device found's device ID (its EUI-64, then zeros); "" when it has none.
 */
export function danteClockIdentity(aid) {
  return core.danteClockIdentity(String(aid ?? ""));
}

/** A source's kind in words, for one that has no name (the register's source_kind). */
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

/** The register's via "nmos". */
const VIA_NMOS = 5;

/**
 * A source as the page says it: its name; else "NMOS" or its kind in words, and its address
 * without the port. A change over NMOS from no address was scheduled before.
 */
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

/** The Known bits of a clock state. */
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

/** The history lines a device view shows. */
export const HISTORY_SHOWN = 20;

/** The clock points read for a device view: the engine keeps 300, one a second. */
export const CLOCK_POINTS = 300;

/** A u16 as the bytes of a one-input call. */
const u16Bytes = (n) => Uint8Array.of(n >> 8, n & 0xff);

/** A paged method's inputs, (start: u32, count: u16), as bytes. */
export function pageParams(start, count = PAGE_MAX) {
  return Uint8Array.of(start >>> 24, (start >>> 16) & 0xff, (start >>> 8) & 0xff, start & 0xff, count >> 8, count & 0xff);
}

/**
 * The members this page reads, by key: AnywayDevice's (DEVICE) and
 * AnywayEngine's (ENGINE). Each: `name` and `method` (its index at level 3),
 * `propertyName` and `property` (its ID; "" for none). The layout of its answer is the module's
 * (tools/anyway-route-page/src/answers.rs), by the same key. A `paged` member is read page by
 * page (pageParams) and its property raises only the list's generation (a u32), on
 * which the whole list is read again; `pages` caps the pages read (events:
 * only the newest are shown). page/tests/numbers.test.mjs checks them
 * against page/numbers.json.
 */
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
  // Read again on each HistoryAdded (event 3.1); the newest HISTORY_SHOWN lines.
  history: { name: "GetHistory", method: 8, property: "", params: u16Bytes(HISTORY_SHOWN) },
  // Not raised: read at each connection.
  access: { name: "GetMyAccess", method: 9, property: "" },
  // Not raised: read while a device view shows the engine, as clockHistory.
  latencies: { name: "GetLatencies", method: 10, property: "", onDemand: true },
});

/** The Dante output blocks of one answer (GetDanteBlocks gives no more). */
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
  // Read only while a device view shows the engine (Peer.showDetail).
  clockHistory: {
    name: "GetClockHistory",
    method: 6,
    property: "",
    onDemand: true,
    params: u16Bytes(CLOCK_POINTS),
  },
  // Newest first: one page of EVENTS_SHOWN is all the page shows.
  events: { name: "GetEvents", method: 7, property: "", paged: true, pageSize: EVENTS_SHOWN, pages: 1 },
  // Class version 2. An engine without them answers BadMethod: this browser keeps them instead.
  acknowledgedAlerts: {
    name: "GetAcknowledgedAlerts",
    method: 9,
    propertyName: "AcknowledgedAlerts",
    property: "3.6",
  },
  eventsCleared: { name: "GetEventsCleared", method: 11, propertyName: "EventsCleared", property: "3.7" },
  // Class version 4: which sound device each output port is of.
  outputGroups: { name: "GetOutputGroups", method: 17, propertyName: "OutputGroups", property: "3.11" },
  // Class version 7: the Dante output blocks, so many an answer; their generation alone is raised.
  danteBlocks: { name: "GetDanteBlocks", method: 29, propertyName: "DanteBlocks", property: "3.13", parts: "blocks", pageSize: BLOCKS_PAGE, generation: true },
  metricsUrl: { name: "GetMetricsURL", method: 12, propertyName: "MetricsURL", property: "3.8" },
});

/** AnywayEngine's methods the page calls (class version 2): acknowledge an alert, clear the events. */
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

/** An OCP.1 string: its count of characters (code points), then its UTF-8 bytes. */
export function stringBytes(text) {
  const utf8 = ENCODER.encode(text);
  const count = Array.from(text).length;
  const out = new Uint8Array(2 + utf8.length);
  out[0] = count >> 8;
  out[1] = count & 0xff;
  out.set(utf8, 2);
  return out;
}

/** Inputs one after the other: `[letter, value]`, `a` an ID of 32 hex digits, `b` a u8 (or a boolean), `h` a u16, `Q` a u64,
 * `s` a string, `A` a list of IDs, `B` one of bytes. */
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

/** The Take (AnywayRoutes 3.2) that carries out the set `id` an engine keeps, an Undo's among them: no lines of its own. */
export const takeOfSet = (number, id) => Uint8Array.from([...inputBytes(["b", 1]), ...number, ...inputBytes(["a", id], ["s", ""], ["h", 0])]);

/** Nothing was made of a Take, and it goes by the plan's own calls instead. */
const APART = "in calls of its own";

/** Whether a Take was refused for nothing but a stream that the engine has not heard yet: the plan's own calls bring its description. */
export const takeUnheard = (bytes) => bytes[1] === 0 && takeResults(bytes).includes(4) && takeResults(bytes).every((r) => r === 0 || r === 1 || r === 4);

const takeResults = (bytes) => Array.from({ length: (bytes[18] << 8) | bytes[19] }, (_, i) => bytes[20 + 4 * i + 2]);

/** What a Take's answer says of its outputs: whether anything was changed, how many were left as somebody changed them since, and how many could not be put back. */
export function takeAnswer(bytes) {
  const results = takeResults(bytes);
  return { applied: bytes[1] !== 0, since: results.filter((r) => r === 2).length, not: results.filter((r) => r > 2).length };
}

/** AcknowledgeAlert's inputs: the alert's number (a u64) and its text. */
export function acknowledgeParams(seq, text) {
  const n = new Uint8Array(8);
  new DataView(n.buffer).setBigUint64(0, BigInt(seq));
  const t = stringBytes(text);
  const out = new Uint8Array(8 + t.length);
  out.set(n, 0);
  out.set(t, 8);
  return out;
}

/** Whether `p` (a Peer, whose `unsupported` is a Set, or its snapshot, an array) answered member `key` as missing. */
function unsupportedOf(p, key) {
  const u = p.unsupported;
  return u instanceof Set ? u.has(key) : Array.isArray(u) && u.includes(key);
}

/** Whether engine `p` (a Peer or its snapshot) keeps its alerts' acknowledgements itself (AnywayEngine version 2). */
export function engineKeepsAlerts(p) {
  return Boolean(p) && Array.isArray(p.acknowledgedAlerts) && !unsupportedOf(p, "acknowledgedAlerts");
}

/** Whether engine `p` (a Peer or its snapshot) keeps its events' cutoff itself (AnywayEngine version 2). */
export function engineKeepsEvents(p) {
  return Boolean(p) && Boolean(p.eventsCleared) && !unsupportedOf(p, "eventsCleared");
}

/**
 * An answer's bytes as the value of member `key` (a key of DEVICE or ENGINE), or with `page` as a
 * page of it, `{total, generation, items}`; throws when they are no such value. The module gives
 * JSON; with a space before it, null stands for a NaN.
 */
export function decodeAnswer(bytes, key, page = false) {
  const t = core.readAnswer(bytes ?? [], key, page);
  if (!t) throw new Error("the answer cannot be read");
  return JSON.parse(t, t[0] === " " ? (_, v) => (v === null ? NaN : v) : undefined);
}

/**
 * A PropertyChanged notification's data from AnywayDevice or AnywayEngine
 * (which the controller library cannot decode: the classes are the device
 * core's), `table` the class's (DEVICE or ENGINE): the property's ID and,
 * for one this page reads, `key` (a key of the table) and `value`, its new
 * value, or for a paged list its new generation. Null for any other
 * property.
 */
export function decodePropertyChanged(data, table) {
  if (!(data?.length > 3)) throw new Error("no property");
  const id = `${(data[0] << 8) | data[1]}.${(data[2] << 8) | data[3]}`;
  for (const [key, m] of Object.entries(table)) {
    if (m.property === id) return { id, key, value: decodeAnswer(data.slice(4), m.paged || m.generation ? "generation" : key) };
  }
  return { id, key: null, value: null };
}

/** The receive counters of an endpoint's counter set (the transport object's GetEndpointCounterSet): IDs 1 to 4. */
export const COUNTER_IDS = Object.freeze({ lost: 1, late: 2, gaps: 3, resyncs: 4 });

/**
 * A receiver's counts from its counter set, as anyway-control-web gives the
 * OcaCounterSet (`{ID, Counters: [{ID, Value, ...}]}`): `{id, lost, late,
 * gaps, resyncs}`; a counter it lacks reads 0. `id` is the endpoint's.
 */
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

// ---------------------------------------------------------------------
// Adaptation data (docs/aes70.md, "Adaptation data").

const ENCODER = new TextEncoder();

/** A subscription's adaptation data for the stream named `name`, with its description if given, as bytes. */
export function streamAdaptation(name, sdp = "") {
  return Array.from(ENCODER.encode(`anyway-route-stream 1\nname: ${name}\n${sdp && `\n${sdp}`}`));
}

/** What an endpoint's adaptation data names: `{kind, name, identity}`, or null. */
export function parseAdaptation(bytes) {
  let data;
  try {
    data = Uint8Array.from(bytes ?? []);
  } catch {
    return null;
  }
  return JSON.parse(core.parseAdaptation(data));
}

// ---------------------------------------------------------------------
// Words.

/** The languages the page can be in, each by its own name. English is built in; the others are words-<tag>.json. */
export const TONGUES = Object.freeze({ en: "English", "en-x-pirate": "Pirate" });

/** The language to show: the one chosen here, else the first the browser asks for that there is, else English. */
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
/**
 * A time as the person's language writes it. In English as the browser does, with 24 hours where
 * `day` says so; `how` is toLocaleString's.
 */
export function timeIn(ms, how, day = false, language = tongue, asked = globalThis.navigator?.languages ?? []) {
  const english = language.startsWith("en");
  // The browser's own tag knows the country too (de-CH).
  const tags = english ? [] : [...asked.filter((t) => t.split("-")[0] === language.split("-")[0]), language];
  return new Date(ms).toLocaleString(tags, english && day ? { ...how, hour12: false } : how);
}
/** As timeIn: hours and minutes, and with day and month. */
export const minuteIn = (ms) => timeIn(ms, { hour: "2-digit", minute: "2-digit" }, true);
export const dayIn = (ms) => timeIn(ms, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }, true);

/** A time in milliseconds since 1970 as the time of day, or "never". */
export function formatHeard(ms) {
  if (typeof ms !== "number" || ms <= 0) return "never";
  return timeIn(ms, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

/**
 * The engine's own line on what an NMOS controller scheduled, up to its time: what is scheduled
 * (outputs by number, names in quotes), then the time. Read from the start, each name as a whole,
 * so that nothing a name holds is taken for the time.
 */
const SCHEDULED = /^(NMOS: (?:a|the) (?:channel map for|change of) (?:[a-z0-9, -]|"(?:[^"\\]|\\.)*")*?scheduled (?:for|at) )(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ)/;

/** A history line with the engine's own time in it as the reader's; with its date when that is not today. */
export function localTimes(line, now = Date.now()) {
  return line.replace(SCHEDULED, (all, before, iso) => {
    const at = new Date(iso);
    if (Number.isNaN(at.getTime())) return all;
    const today = at.toDateString() === new Date(now).toDateString();
    return before + (today ? formatHeard(at.getTime()) : `${timeIn(at.getTime(), { year: "numeric", month: "numeric", day: "numeric" })} ${formatHeard(at.getTime())}`);
  });
}

/**
 * The clock roles an engine keeps, as the priority1 SetClockSettings takes
 * and GetClock's settings give: pinned primary 1, pinned backup 2, and
 * automatic (by quality) the engine's own 250. Anyway Route's patch.rs and
 * the design note (aes-coordination notes/clock-ranking-design.md) say why.
 */
export const CLOCK_ROLE = Object.freeze({ primary: 1, backup: 2, auto: 250 });

/** The role an engine's clock settings keep: "primary", "backup" or "auto". */
export function clockRole(clock) {
  const p = clock && clock.settings ? clock.settings.priority1 : null;
  return p === CLOCK_ROLE.primary ? "primary" : p === CLOCK_ROLE.backup ? "backup" : "auto";
}

/**
 * The clocks trusted on this page (F61, "Trust leaders"): kept by this browser, as the alert
 * book is, until the engines can keep them (they need an Anyway Control and an Anyway Stream
 * release for it). `read(text)`: the list kept, as a Set (anything else is empty); the
 * leaders seen now are the core's (the Clocks tab's `leadersNow`).
 */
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

/**
 * Whether a refusal says the device has no such member (BadMethod or
 * NotImplemented): the member is then not asked again on that connection,
 * and what it would show is hidden or said to be not reported. The page does
 * not read ClassVersion: a member's own answer says whether it is there.
 */
export function memberMissing(error) {
  return /answered (BadMethod|NotImplemented)\b/.test(String(error ?? ""));
}

/** The reachable devices that answered they do not have member `key`, by name. */
export function notReported(peers, key) {
  return peers
    .filter((p) => p.reachable && unsupportedOf(p, key))
    .map(engineName)
    .sort(nameOrder);
}

/**
 * What an empty, or partly reported, list says: `empty` when every engine
 * reported and there is nothing, else which engines do not report it.
 */
export function listNote(count, missing, empty, what) {
  if (!missing.length) return count ? "" : empty;
  const who = missing.join(", ");
  return `${what} not reported by ${who}.`;
}

/** A link's grade, by GetHealth's number: its key (for the style) and its word. */
export const GRADES = Object.freeze({
  0: { grade: "off", words: "Off" },
  1: { grade: "ok", words: "OK" },
  2: { grade: "warn", words: "WARN" },
  3: { grade: "fail", words: "FAIL" },
});

/**
 * Each enabled subscription's health on an engine (`{key, id, name, grade,
 * words, detail}`), from its states and GetHealth; none for an engine the
 * page cannot reach or has not read yet.
 */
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

/**
 * The newest `count` events of every engine together (`{key, engine, time, source, text}`),
 * newest first; those at or before their engine's cutoff (clearEvents) left out.
 */
export function eventList(peers, count = EVENTS_SHOWN, cutoffs = {}) {
  const out = [];
  for (const p of peers) {
    if (!p.reachable || !Array.isArray(p.events)) continue;
    // The engine's own cutoff when it keeps one (every browser agrees), else this browser's.
    const cut = engineKeepsEvents(p)
      ? p.eventsCleared.seq
        ? { seq: Number(p.eventsCleared.seq), time: p.eventsCleared.time }
        : null
      : cutoffs
        ? cutoffs[engineId(p)]
        : null;
    for (const e of p.events) {
      // An event whose time is not known (0) is shown: it cannot be placed before the cut.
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

// ---------------------------------------------------------------------
// The view: what is drawn, from what the engines say.

const isOutput = (port) => port && port.Direction === 2;

/** A subscription's map entry: stream channel `ch` played on output `index`. */
export const toOutput = (ch, index) => [ch, { Direction: 2, Index: index }];

/** A send's map entry: its channel `k` carries input `index`. */
export const fromInput = (k, index) => [k, { Direction: 1, Index: index }];

/** The most channels a send carries (the engine refuses a ninth). */
export const SEND_MAX_CHANNELS = 8;

/** A channel map as text that does not depend on the entries' order, to compare two maps. */
export function mapKey(map) {
  return core.mapKey(JSON.stringify(Array.isArray(map) ? map : []));
}

/**
 * An engine's ports: `{outputs, inputs}`, each `[{index, name}]` by index. A port without a
 * name is "Out n" or "In n".
 */
export function portsOf(peer) {
  return JSON.parse(core.portsOf(asCore(peer)));
}

/**
 * An engine's subscriptions: every input endpoint, with its stream's name (the device's state
 * (AnywayDevice), else its adaptation data), its map, its state and whether it is turned on.
 * Second paths (a redundant set's later endpoints) are left out: they are the same
 * subscription, and the engine plays the first path's map.
 */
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

/**
 * What may be listened to in the browser on the page's own engine: its own sends as GetStreamsSeen
 * names them, `[{name, path}]`, `path` the engine's `GET /listen/<origin>/<session>` (lane C's
 * listen.rs), by name.
 */
export function listenSends(peer) {
  return (peer?.streamsSeen ?? [])
    .filter((s) => s.own && s.origin && s.sessionId !== undefined)
    .map((s) => ({ name: s.name, path: `/listen/${s.origin}/${String(s.sessionId)}` }))
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
}

/** While another screen asks which computer this is: its name over the whole page. */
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

/**
 * The Listen block: one button a send of the page's own engine; a press plays it in `<audio>` (a
 * WAV without an end), a second stops it. Over plain http: the engine's page only.
 */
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

/**
 * An engine's sends: `[{id, name, inputs, fine}]`, `inputs` the input each channel carries
 * (channel 1 first), `fine` its AnywayDevice send state (null when not read).
 */
export function sendsOf(peer) {
  return JSON.parse(core.sendsOf(asCore(peer)));
}

/**
 * What rose between two reads of the counts (each `[{id, lost, late, gaps, resyncs}]`,
 * readCounterSet) `ms` apart, by receiver: `Map(id → {resyncs, lost, gaps, ms, dropping})`,
 * where `lost` is lost and late packets together and `dropping` the core's dropout rule
 * (anyway-route-core view::status). A receiver not in both, or whose counts fell, is left out.
 */
export function counterRises(before, after, ms) {
  const list = (x) => JSON.stringify(Array.isArray(x) ? x : []);
  return new Map(JSON.parse(core.counterRises(list(before), list(after), ms)));
}

/**
 * The link sign, from the core (view::link::link_summary): `{ state: "good" | "degraded" |
 * "lost" | "searching" | "none", name, word, text, spoken, count, devices: [{ name, state,
 * since_ms, connected, text }], behind, show }`. The page writes none of these words itself.
 */
export function linkSummary(devices, utcOffsetMin = -new Date().getTimezoneOffset()) {
  return JSON.parse(core.linkSummary(JSON.stringify(devices), utcOffsetMin));
}

/** What the link sign is asked about (page-code.md, "Functions"). */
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

/** The rises of a run of reads (oldest first, each `{at, entries}`) added up, by receiver. */
export function windowRises(reads) {
  return new Map(JSON.parse(core.windowRises(JSON.stringify(reads))));
}

/**
 * A state from the core (`{kind, words, reason, heardMs}`) as the page says it: when a stream
 * not arriving was last heard, in this computer's time, after the reason.
 */
function heardSaid({ kind, words, reason, heardMs }) {
  return { kind, words, reason: heardMs ? `${reason}; last heard ${formatHeard(heardMs)}` : reason };
}

const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;

/** The key of a stream: its name and destination. */
export function sourceKey(name, destination) {
  return `${name}\u0000${destination}`;
}

const SEP = "\u0001";

/** The key of a stream's channel, a row of the matrix (the core's view::matrix::row_key). */
export const streamRowKey = (name, destination, ch) => `s${SEP}${sourceKey(name, destination)}${SEP}${ch}`;
/** A column's key: an engine's output. */
export const outputColKey = (engine, index) => `o${SEP}${engine}${SEP}${index}`;

/** The value a person reads for one the engine does not know: a dash, never "unknown". */
export const NONE = "—";

/** A value as shown: one that starts "unknown" is a dash (its words stay for the tooltip). */
export function shown(value) {
  return typeof value === "string" && value.startsWith("unknown") ? NONE : value;
}

/**
 * Each engine's long lists (the streams and the devices it sees), kept in the core from draw to
 * draw: with hundreds of devices, reading them again at each draw was most of its work. An
 * engine's list is a new array when it is read anew (Peer.took), never changed in place.
 */
export class ListCache {
  constructor() {
    this.core = new core.Lists();
    this.held = new Map();
  }

  /** Whether the core holds `p`'s lists as they are now. */
  holds(p) {
    const was = this.held.get(p.key);
    return Boolean(was) && was[0] === p.streamsSeen && was[1] === p.devicesFound;
  }

  /** Gives the core `p`'s lists. */
  give(p) {
    this.held.set(p.key, [p.streamsSeen, p.devicesFound]);
    this.core.set(JSON.stringify({ id: p.key, streamsSeen: p.streamsSeen ?? undefined, devicesFound: p.devicesFound ?? undefined }));
  }

  /**
   * The snapshots of `peers` for the core, without the lists it holds. The lists of an engine
   * new to it are given now. Newer ones of an engine it holds are given one engine at a time
   * with `later` (the page: between the frames), else now: until then the last ones stand, whole,
   * as that engine gave them a moment ago.
   */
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

/** The view, from the peers: its shape is in docs/design/page-code.md, "The view". */
export function buildView(
  peers,
  { eventCutoffs = {}, knownLeaders = new Set(), now = 0, alarmsSeen = new Map(), settleMs = 0, byLocation = true, splitKind = true, home = null, lists = null, later = null } = {},
) {
  const list = Array.isArray(peers) ? peers : [];
  const engines = list.filter((p) => p.isAnyway === true);
  // D2: the core's order of names; the matrix puts the one the page is connected to first (`home`).
  engines.sort((a, b) => nameOrder(engineName(a), engineName(b)) || nameOrder(a.key, b.key));
  // The matrix is the core's (view::matrix), built once a draw: its sends, receives and routes
  // as the draw code reads them, with what only the page's peers hold (served, pending, error,
  // links) attached by key. `core` is the view itself, for rows, columns, summary and tap.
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
      // A Dante output block's: of the engine that shows it.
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
  // The locations, in the core's order, with the devices at each (for the headers' spans).
  const locationsOf = (list) => list.map((l) => ({ key: l.key, name: l.name, devices: l.devices.map((d) => d.key) }));
  const routes = new Map(Object.entries(m.routes).map(([row, cols]) => [row, new Map(Object.entries(cols).map(([col, st]) => [col, heardSaid(st)]))]));
  // The Clocks tab and the alerts are the core's (view::clocks, view::alerts): the leader alarms
  // settle by when each was first seen, which the page keeps across draws (`alarmsSeen`).
  const clockOptions = JSON.stringify({ known: [...knownLeaders], seen: [...alarmsSeen], now, settleMs });
  const answer = JSON.parse(routeView.clocks(clockOptions));
  // An answer of {error} (a bad input) keeps what the page kept and draws no clocks.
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
    /** The routes as the core gave them, by row: the same text, the same routes and words. */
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

/** The host of an address `host:port` or `[v6]:port` (a found device's AES70 address), or of a URL. */
export function addressHost(address) {
  return core.addressHost(String(address ?? ""));
}

/** The devices found that are no engine the page has (page-code.md, "Functions"). */
export function foundDevices(list, engines) {
  const all = (x) => JSON.stringify((Array.isArray(x) ? x : []).map(peerSnapshot));
  return JSON.parse(core.foundDevices(all(list), all(engines)));
}

// ---------------------------------------------------------------------
// What a click does, as AES70 calls on the engine's transport object.

/**
 * A new subscription to `name` with the map `map`, turned on; `setId` its redundant set (a
 * second path, ST 2022-7, can be added to a subscription that has one: freeSetId), `label` and
 * `adaptation` (bytes) when they are given.
 */
export function newSubscription(name, map, setId = 0, { label = "", adaptation = null } = {}) {
  return JSON.parse(core.newSubscription(String(name ?? ""), JSON.stringify(map), setId, label, JSON.stringify(adaptation ? Array.from(adaptation) : null)));
}

/** The lowest redundant set ID (1 to 65535) none of an engine's endpoints has; 0 when all are taken. */
export function freeSetId(peer) {
  return JSON.parse(core.freeSetId(asCore(peer)));
}

/** Why a stream name cannot be given to an engine, or "". */
export function nameProblem(name) {
  return core.nameProblem(typeof name === "string" ? name : "");
}

const NOT_READ = "this engine has not been read yet; try again in a moment";
const NOT_SENT = "no answer: nothing was sent";
/** The alert of a computer whose place another one has (docs/aes70.md). */
const PLACE_TAKEN = 53;
/** How long a computer has not answered before the alerts say so: one that only starts again is back by then. */
const AWAY_MS = 30000;
const STALE = "this engine's state is being read again; try again in a moment";

/**
 * The calls that turn one route on or off on an engine, `{ops}` or `{error}`: the output is never
 * silent longer than the engine takes (docs/design/page-code.md, "A route on, a route off").
 * `shared`: another send is known by that name, which this engine may not have heard of.
 */
export function routePlan(peer, { name, destination, shared, channel, output }, on) {
  return JSON.parse(core.routePlan(asCore(peer), String(name ?? ""), destination ?? "", Boolean(shared), u16(channel), u16(output), Boolean(on)));
}

/**
 * What a stream's description (SDP) pasted for an engine becomes: `{ops, said}` or `{error}`, which
 * names the line (view::paste). In the module's second part. No more of it is read than shows that
 * it is too long.
 */
export function pastePlan(peer, text) {
  return JSON.parse(core.pastePlan(asCore(peer), String(text ?? "").slice(0, 8192)));
}

/**
 * The calls that make send `sendId`'s channel `k` carry input `input`: `{ops}` or `{error}`.
 * `k` one past its last channel adds a channel (at most 8).
 */
export function pickPlan(peer, sendId, k, input) {
  return JSON.parse(core.pickPlan(asCore(peer), Number.isInteger(sendId) && sendId >= 0 ? sendId : 0, u16(k), u16(input)));
}

/**
 * An engine's subscriptions that play on no output at all (their channel map empty; a second
 * path's is not its own, so it is left out): made by a controller that has not given them
 * outputs yet. Shown, and removed only when the person asks (orphanPlan).
 */
export function orphanIds(peer) {
  return JSON.parse(core.orphanIds(asCore(peer)));
}

// ---------------------------------------------------------------------
// A second path (SMPTE ST 2022-7): docs/aes70.md, "A second path".

/** `a.b.c.d:port` as `{group, port}`, or null. */
export function parseAddress(text) {
  const m = /^\s*(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3}):(\d{1,5})\s*$/.exec(String(text ?? ""));
  if (!m) return null;
  const parts = m.slice(1, 5).map(Number);
  const port = Number(m[5]);
  if (parts.some((x) => x > 255) || port < 1 || port > 65535 || parts[0] === 0) return null;
  return { group: parts.join("."), port };
}

/** The adaptation data of a second path (page-code.md, "Functions"). */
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

/** The calls that give a subscription a second path (page-code.md, "Functions"). */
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
  // Made again, it would lose a route kept on an output a virtual card no longer has.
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

/** The call that removes subscription `id`'s second path (DeleteEndpoint by the path's ID): `{ops}` or `{error}`. */
export function removePathPlan(peer, id) {
  if (!Array.isArray(peer.endpoints)) return { error: NOT_READ };
  if (peer.endpointsStale) return { error: STALE };
  const s = subscriptionsOf(peer).find((x) => x.id === id);
  if (!s) return { error: "that subscription is gone" };
  if (!s.second) return { error: "it has no second path" };
  return { ops: [{ method: "DeleteEndpoint", args: [s.second.id] }] };
}

/** The calls that remove those of `ids` that still play on no output, and nothing else. */
export function orphanPlan(peer, ids) {
  if (!Array.isArray(peer.endpoints)) return { error: NOT_READ };
  if (peer.endpointsStale) return { error: STALE };
  const still = orphanIds(peer).filter((id) => ids.includes(id));
  if (still.length === 0) return { error: "none of them plays on no output any more" };
  return { ops: still.map((id) => ({ method: "DeleteEndpoint", args: [id] })) };
}

/** One entry of a channel map, as a text to compare. */
const entryKey = ([ch, p]) => `${ch} ${p.Direction} ${p.Index}`;

/**
 * A plan's calls, made from `endpoints`, for an engine with AnywayRoutes: what is to differ is sent,
 * not a map whole, so that a change somebody else makes in the same instant stands. A subscription
 * is removed only as far as it was seen: one that has something else by then stays. And the set a
 * new subscription gets is drawn, as two pages that take the first free one would make the
 * second's a second path of the first's.
 */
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
    // A second path, any but the first of its set, shows the subscription's map and has none of its own: its removal is
    // the path's.
    if (!maps && was.RedundantSetID && endpoints.find((e) => e.Direction === 1 && e.RedundantSetID === was.RedundantSetID) !== was) return op;
    const next = maps ? [...map, ...(op.kept ?? [])] : [];
    // Its last route off, and it stays (added by its description): a change that leaves nothing would remove it.
    if (maps && !next.length) return op;
    return { method: "ChangeEndpointChannelMap", args: [id, less(next, was.ChannelMap), less(was.ChannelMap, next)] };
  });
}

/**
 * Whether `endpoints` show what a plan's calls did: each removed one gone, each added one
 * there (a new ID naming its stream), each changed one changed. `before`: the IDs when the
 * plan was made.
 */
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
        // A send is named by its user label; a subscription by the stream its adaptation data names.
        if (id && id.Direction === 2) return endpoints.some((e) => !before.has(e.IDInternal) && e.Direction === 2 && e.UserLabel === id.UserLabel);
        return endpoints.some((e) => !before.has(e.IDInternal) && e.Direction === 1 && named(e) === named(id));
      case "SetEndpointAdaptationData":
        return byId.has(id) && named(byId.get(id)) === named({ AdaptationData: value });
      case "SetEndpointChannelMap":
        // With the routes the engine keeps, missing, beside what was given.
        return byId.has(id) && mapKey(byId.get(id).ChannelMap) === mapKey([...value, ...(op.kept ?? [])]);
      case "ChangeEndpointChannelMap": {
        const has = new Set((byId.get(id)?.ChannelMap ?? []).map(entryKey));
        return value.every((e) => has.has(entryKey(e))) && !op.args[2].some((e) => has.has(entryKey(e)));
      }
      case "SetEndpointUserLabel":
        return byId.has(id) && (byId.get(id).UserLabel ?? "") === value;
      case "Take":
        return op.nothing === true; // else a list that came after it shows it
      default:
        return true; // a Start changes the statuses only
    }
  });
}

// ---------------------------------------------------------------------
// A device, opened: what it is, and what of it the engine lets a person change.

/** What a Dante output block's name and a channel's label hold at most (the core's MAX_NAME_BYTES and MAX_LABEL_BYTES). */
const BLOCK_NAME_BYTES = 63;
const BLOCK_LABEL_BYTES = 40;

/**
 * Why `text` cannot be a name, or "": empty (only spaces), a control character, or longer than
 * 255 bytes of UTF-8 (the engine's limit for every name and label; `bytes` is no longer
 * needed and is ignored). `empty`: an empty text is allowed (a subscription's label).
 */
export function labelProblem(text, { empty = false, most = 255, comma = true } = {}) {
  if (typeof text !== "string") return "a name must be text";
  if (!empty && isBlank(text)) return "a name cannot be empty";
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f]/.test(text)) return "a name cannot hold a control character";
  if (ENCODER.encode(text).length > most) return `a name holds at most ${most} bytes`;
  if (!comma && text.includes(",")) return "a label cannot hold a comma";
  return "";
}

const ROUTE_KINDS = ["engine", "host", "clock", "block"];

/** The page's address for a device opened: `#device=<kind>:<id>`. */
export function deviceHash(kind, id) {
  return `#device=${encodeURIComponent(`${kind}:${id}`)}`;
}

/** A clock's view, by its Clocks tab key: an engine's device view, or `clock:{identity}`'s. */
export function clockHash(key) {
  return key.startsWith("clock:") ? deviceHash("clock", key.slice(6)) : deviceHash("engine", key);
}

/** The device a page address opens (`{kind, id}`), or null. */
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

/** The screen a window is: a phone below 700 px (or held sideways), narrow below 1200 px, else the desktop. */
export function screenOf(width, height = width) {
  return width < 700 || (width < 1000 && height < 500) ? "phone" : width < 1200 ? "narrow" : "desktop";
}

/** The key of the Send rows' "Not found": no device, but the sends that no engine sees (view::matrix, NOT_SEEN_DEVICE). */
const NOT_FOUND = "\u0002missing";
/** And of "Added by description", beside it (DESCRIBED_DEVICE). */
const DESCRIBED = "\u0002described";
/** What the page itself says around the matrix; page/index.html has the rest (words/en.json, by key). */
export const WORDS = Object.freeze({ page_receive: "Receive", page_send: "Send", page_level_sent: "Level sent", page_no_input: "No input", page_numbers_stay: "No input: silent, channel numbers stay" });

/** The device the matrix is focused on: the stored key when it is still in the matrix, else "" (All devices). */
export function readFocus(stored, devices) {
  return typeof stored === "string" && stored !== "" && Array.isArray(devices) && devices.includes(stored) ? stored : "";
}

const TABS = Object.freeze(["matrix", "tree", "clocks", "networks", "alerts"]);

/** The tab a page address names; a device route (`#device=…`) is not a tab. */
export function tabOf(hash) {
  const h = String(hash ?? "").replace(/^#/, "");
  return TABS.includes(h) && h !== "matrix" ? h : "matrix";
}

const TAB_WORDS = Object.freeze({ matrix: "Matrix", tree: "Tree", clocks: "Clocks", networks: "Networks", alerts: "Alerts" });

/**
 * A device that is not an engine, by the address its streams are announced from: what the
 * engines know of it, read-only (`{kind: "host", key, name, editable: false, facts, streams}`):
 * its name when an engine found it by DNS-SD at that address, and every stream announced from
 * it, with the engines that see it.
 */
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
  // Its clock, when it is a Dante device whose clock an engine follows: the leader.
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

/** The endpoint `id` of direction `dir` (1 a subscription, 2 a send), or a refusal. */
function endpointOf(peer, id, dir) {
  if (!Array.isArray(peer.endpoints)) return { error: NOT_READ };
  if (peer.endpointsStale) return { error: STALE };
  const e = peer.endpoints.find((x) => x.IDInternal === id && (dir === 0 || x.Direction === dir));
  return e ? { e } : { error: dir === 2 ? "that send is gone" : "that subscription is gone" };
}

/** The calls that rename send `id`: `{ops}` or `{error}`. A send's name is its label, one to a send. */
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

/** The calls that set subscription `id`'s label (empty allowed): `{ops}` or `{error}`. */
export function subLabelPlan(peer, id, label) {
  const problem = labelProblem(label, { empty: true });
  if (problem) return { error: problem };
  const { e, error } = endpointOf(peer, id, 1);
  if (error) return { error };
  if ((e.UserLabel ?? "") === label) return { ops: [] };
  return { ops: [{ method: "SetEndpointUserLabel", args: [id, label] }] };
}

/**
 * The calls that give send `id` `n` channels (1 to 8): fewer drop the last ones; each one more
 * carries the input after the one before it (after the last input, the first again).
 */
export function sendChannelsPlan(peer, id, n) {
  if (!Number.isInteger(n) || n < 1 || n > SEND_MAX_CHANNELS) return { error: `a send carries 1 to ${SEND_MAX_CHANNELS} channels` };
  const { e, error } = endpointOf(peer, id, 2);
  if (error) return { error };
  const inputs = portsOf(peer).inputs;
  if (!inputs.length) return { error: "this engine has no inputs" };
  const map = (Array.isArray(e.ChannelMap) ? e.ChannelMap : []).slice().sort((a, b) => a[0] - b[0]);
  // A channel with no input is not in the map: the count is the highest number there.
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

/**
 * A new send named `name` carrying `inputs` (its channel k the k-th input index given; 1 to 8
 * of them, each an input the engine has): AddEndpoint with direction Output, turned on. The
 * engine picks its address. `{ops}` or `{error}`.
 */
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

/** Of an engine's outputs its card's own: from 257 on they are the computer's other sound outputs. */
export const cardOutputs = (outputs) => outputs.filter((o) => o.index <= 256);

/**
 * The calls that give an engine with a virtual sound card `n` outputs (`output` true) or
 * inputs: AddPort for each one more, or DeletePort of the last for each one fewer (a route on
 * a channel taken away is kept in the patch, missing, and comes back with it). `{ops}` or
 * `{error}`; a hardware device's are fixed.
 */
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

/** The call that turns send or subscription `id` on or off: `{ops}` or `{error}`. */
export function enablePlan(peer, id, on) {
  const { error } = endpointOf(peer, id, 0);
  if (error) return { error: "that send or subscription is gone" };
  return { ops: [{ method: "ApplyEndpointCommand", args: [id, on ? "Start" : "Stop"] }] };
}

const CHANGED = { error: "This has changed meanwhile. Nothing changed; look again." };

/** The calls that give a spare's routes to the device it stands in for (view::alerts), as they are when their turn comes. */
export const backPlan = (peer) => buildView([peer]).alerts.find((a) => a.movesSpeakers?.ops)?.movesSpeakers ?? CHANGED;

/**
 * The call that settles subscription `id` as it was `read` (view::replaced::Settle): it is pointed
 * at that stream by name, with the description read if there is one; with `right` by name alone:
 * what plays is right. Nothing when the engine, asked again now, offers anything else.
 */
export function settlePlan(peer, id, read, right = false) {
  const now = buildView([peer]).alerts.find((a) => a.subscription === id && a.settle)?.settle;
  if (JSON.stringify(now) !== JSON.stringify(read)) return CHANGED;
  const sdp = right ? "" : read.description;
  // By its name alone an engine would take either of two (view::take::stream_of).
  const named = new Set((peer.streamsSeen ?? []).filter((s) => s.name === read.name).map((s) => s.destination));
  if (!sdp && named.size > 1 && subscriptionsOf(peer).find((s) => s.id === id)?.name !== read.name) return { error: `another send is called ${read.name}` };
  return { ops: [{ method: "SetEndpointAdaptationData", args: [id, streamAdaptation(read.name, sdp)] }] };
}

// ---------------------------------------------------------------------
// Alerts acknowledged and resolved, events cleared: kept by this browser (docs/design).

/** The most resolved alerts kept. */
export const RESOLVED_KEPT = 32;

/** An engine's ID for what this browser keeps of it: its device ID, else its address. */
export function engineId(p) {
  const aid = p && p.deviceInfo ? p.deviceInfo.aid : "";
  return aid && aid !== NO_AID ? aid : p.key;
}

/**
 * The book of alerts this browser keeps: `acked` (alert ID → the text acknowledged), `resolved`
 * (alerts that went while the page watched, newest first, until cleared) and `standing` (the
 * alerts last seen, by ID). Read from its saved text (saveAlertBook); anything else is empty.
 */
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

/** The book as text, to keep. */
export function saveAlertBook(book) {
  // What stands is not kept: an alert that ends while no page watches is not said to have
  // ended when the page opens again (the event log has it).
  return JSON.stringify({ acked: Object.fromEntries(book.acked), resolved: book.resolved });
}

/**
 * Takes the alerts standing now (the core's, RouteView.alerts), of the engines read now (`read`, their engineId):
 * an alert seen before that one of them no longer raises is resolved (at `now`); an
 * acknowledgement of an alert gone is dropped. An engine not read now changes nothing.
 */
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

/**
 * The alerts as the page lists them: `standing` (not acknowledged, or acknowledged with
 * another text: its condition changed), `acknowledged` (still standing) and `resolved`.
 */
export function alertSections(book, alerts) {
  const standing = [];
  const acknowledged = [];
  for (const a of alerts) {
    const acked = a.engineKeeps ? a.acked : book.acked.get(a.id) === a.text;
    (acked ? acknowledged : standing).push(a);
  }
  return { standing, acknowledged, resolved: book.resolved };
}

/**
 * Clear: every alert standing is acknowledged as it reads now, and the resolved are dropped.
 * An engine that keeps acknowledgements is asked to (AcknowledgeAlert): what to ask is
 * returned, `[{engineKey, seq, text}]`; the others are kept in the book.
 */
export function clearAlerts(book, alerts) {
  const ask = [];
  for (const a of alerts) {
    if (!a.engineKeeps) book.acked.set(a.id, a.text);
    else if (!a.acked) ask.push({ engineKey: a.engineKey, seq: a.seq, text: a.text });
  }
  book.resolved = [];
  return ask;
}

/** The most engines whose event cutoff is kept (the newest cut first). */
export const CUTOFFS_KEPT = 64;

/** Event cutoffs as kept: well-formed entries only, at most CUTOFFS_KEPT, newest cut first. */
export function readCutoffs(v) {
  if (!v || typeof v !== "object" || Array.isArray(v)) return {};
  const ok = Object.entries(v).filter(
    ([, c]) => c && Number.isFinite(c.seq) && Number.isFinite(c.time) && c.seq >= 0 && c.time >= 0,
  );
  ok.sort((a, b) => b[1].time - a[1].time);
  return Object.fromEntries(ok.slice(0, CUTOFFS_KEPT).map(([k, c]) => [k, { seq: c.seq, time: c.time }]));
}

/**
 * Clear for events: for each engine read, a cutoff at its newest event (`{engineId: {seq,
 * time}}`). An event at or before both its engine's cutoff number and time is not shown; the
 * engine keeps its log. A cutoff never moves back.
 */
export function clearEvents(peers, cutoffs) {
  const out = readCutoffs(cutoffs);
  for (const p of peers) {
    if (!p.reachable || !Array.isArray(p.events) || !p.events.length) continue;
    // An engine that keeps its own cutoff is asked to (ClearEvents): engineKeepsEvents.
    if (engineKeepsEvents(p)) continue;
    const id = engineId(p);
    const seq = Math.max(...p.events.map((e) => Number(e.seq) || 0));
    const time = Math.max(...p.events.map((e) => Number(e.time) || 0));
    const was = out[id];
    out[id] = was ? { seq: Math.max(seq, was.seq), time: Math.max(time, was.time) } : { seq, time };
  }
  return readCutoffs(out);
}

/** An IPv4 address's four numbers, or null. */
function ipv4(host) {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host);
  if (!m) return null;
  const n = m.slice(1).map(Number);
  return n.every((x) => x <= 255) ? n : null;
}

function localIpv4([a, b]) {
  return (
    a === 127 || // loopback
    a === 10 || // RFC 1918
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 169 && b === 254) // link-local
  );
}

/**
 * Whether a host (a URL's `hostname`) is on the local network as the engine
 * itself has it (its OriginPolicy::LocalNetwork): loopback, private (RFC
 * 1918, IPv6 unique local fc00::/7), link-local (169.254/16, fe80::/10), or a
 * `.local` name (multicast DNS).
 */
export function isLocalHost(hostname) {
  const raw = String(hostname ?? "").toLowerCase();
  // The name localhost itself, as the engine's own Host rule has it: not names under it, nor
  // "localhost.", which some browsers and resolvers send to DNS.
  if (raw === "localhost") return true;
  const host = raw.replace(/\.$/, "");
  if (host === "localhost" || host.endsWith(".localhost")) return false;
  if (host.endsWith(".local") && host.length > ".local".length) return true;
  const v4 = ipv4(host);
  if (v4) return localIpv4(v4);
  if (!host.startsWith("[") || !host.endsWith("]")) return false;
  const v6 = host.slice(1, -1);
  if (v6 === "::1") return true;
  // IPv4-mapped (::ffff:a.b.c.d, which URL writes in hex).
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

/**
 * A WebSocket URL the page may open, in one spelling, or "": `ws:`, no
 * user name or password, and a local host (isLocalHost). The page opens
 * nothing else, whether named in its address or announced on the network.
 */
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

/**
 * The engines named in the page's address besides those found by DNS-SD
 * (`?engine=ws://host:port/`, repeatable): for a network where multicast DNS
 * does not reach. `urls`: those on the local network (localEngineUrl), each
 * once, at most MAX_PEERS; `ignored`: the `ws:` URLs left out because they
 * are not, to be said on the page.
 */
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
      // not a URL: left out
    }
  }
  return { urls, ignored };
}

/** A WebSocket URL in one spelling, to tell two names of one engine apart from two engines. */
export function normalUrl(url) {
  return core.normalUrl(String(url ?? ""));
}

/** A refused call's error as a short sentence. */
export function refusalText(error) {
  return core.refusalText(String(error ?? ""));
}

// ---------------------------------------------------------------------
// The routing core (anyway-route-core, in the page's WebAssembly module: tools/anyway-route-page).

/**
 * Whether a location's name, in capitals of some 9 px, stands on end: it does not fit over so few
 * columns of 24 px, and has more room (120 px) upwards.
 */
export function nameOnEnd(name, columns) {
  const room = columns * 24 - 20;
  return room < 120 && [...name].length * 9 > room;
}

/** The WebAssembly module's exports, once loaded (useCore). */
let core = null;

/**
 * The module's exports that are not in the first load (scripts/page.sh, REST_EXPORTS: the device
 * page, the trace, the Location field's editing): their code is in
 * anyway_control_web_rest.wasm, fetched when one of those screens is first opened or
 * `REST_AFTER_MS` after the first load, whichever is first, and calling one before that traps.
 * So each use of one asks `needRest` first.
 */
export const REST_EXPORTS = Object.freeze(["lock_list", "lock_ready", "lock_sets", "lock_setsBytes", "lock_call", "lock_answer", "routeview_devicePage", "routeview_danteOut", "routeview_danteSource", "routeview_blockView", "routeview_blockOrder", "routeview_traceView", "routeview_tree", "routeview_updates", "locationParse", "locationQuestion", "locationSuggest", "pastePlan", "pickPlan", "freeSetId", "missingInputs", "wordsTake", "wordsSay"]);

/**
 * The rest is fetched this long after the first load at the latest, asked for or not: the page
 * goes on routing the other engines when the engine that served it goes away, and must then
 * have every screen with it.
 */
export const REST_AFTER_MS = 3000;

/** A load of the rest that failed is tried again no sooner than this (each draw asks). */
export const REST_RETRY_MS = 5000;

/** The longest the page waits between its own tries (preloadRest: twice as long each time). */
export const REST_RETRY_MAX_MS = 60000;

/** A fetch of the rest that has not ended by then has failed. */
export const REST_FETCH_MS = 20000;

/** The ID of the build this file is of, written by scripts/page.sh; empty in the source (page-code.md, "The file"). */
export const PAGE_ID = "";

/** What the page says when its files are not of one build. Nothing is tried again. */
export const PARTS_NOTE = "This page's files are from two versions of the engine. Reload the page.";

/**
 * Why the module's parts are not this page's, or "" when they are: `firstExports`, the names
 * the first part exports; `restImports`, what the second part imports
 * (`WebAssembly.Module.imports`; none while it is not fetched yet). The parts share one memory,
 * so the second is never instantiated against a first of another build.
 */
export function pairFault(pageId, firstExports, restImports = []) {
  if (pageId === "") return "";
  const prefix = `__rest_${pageId}_`;
  if (!firstExports.some((n) => n.startsWith(prefix))) return "the module's first part is of another build than the page";
  if (restImports.some((i) => i.module !== `first-${pageId}` || (i.name.startsWith("__rest_") && !i.name.startsWith(prefix)))) return "the module's second part is of another build than the first";
  return "";
}

/**
 * Why the module's glue (anyway_control_web.js, which scripts/page.sh ends with the build's ID)
 * is not this page's, or "" when it is. Asked before the module is fetched: glue and module of
 * two builds would pass each other values laid out otherwise.
 */
export function glueFault(pageId, glue) {
  return pageId !== "" && glue.PAGE_ID !== pageId ? "the module's glue is of another build than the page" : "";
}

/**
 * `run(signal)`'s answer, or an error when it has not ended within `ms`: its signal is aborted
 * then (a fetch given it ends, and the reading of its body). An AbortController and a timer,
 * not AbortSignal.timeout, which Safari 15 does not have.
 */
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

/** The error a loader of the rest throws when the parts are of two builds (pairFault). */
export function stalePage(why = "") {
  const e = new Error(why || PARTS_NOTE);
  e.name = "StalePage";
  return e;
}

const rest = { state: "ready", error: "", load: null, now: () => Date.now(), retryAt: 0, waiting: [] };

/**
 * Takes the loaded module (its glue) as the routing core the page's functions call. `loadRest`
 * (async) instantiates the module's second part against the first's exports; without one the
 * module is whole (node's tests instantiate both at once). `now` is the clock, for the tests.
 */
export function useCore(glue, loadRest = null, now = () => Date.now()) {
  core = glue;
  rest.state = loadRest ? "idle" : "ready";
  rest.error = "";
  rest.load = loadRest;
  rest.now = now;
  rest.retryAt = 0;
  rest.waiting = [];
}

/**
 * The second part's state (`idle`, `loading`, `ready`, `failed`, or `stale`: of another build
 * than the first, which no retry mends) and, failed or stale, why.
 */
export function restState() {
  return { state: rest.state, error: rest.error };
}

/**
 * Whether the module's second part is loaded. When it is not, its load is started (once; again
 * after one that failed, `REST_RETRY_MS` later) and `then` is called when that load ends, loaded
 * or not: the caller draws again and asks again. A second part of another build (`stale`) is
 * never asked for again: the page is to be reloaded.
 */
export function needRest(then = null) {
  if (rest.state === "ready") return true;
  if (rest.state === "stale") return false;
  if (rest.state === "failed" && rest.now() < rest.retryAt) return false;
  if (then) rest.waiting.push(then);
  if (rest.state === "loading") return false;
  rest.state = "loading";
  const load = rest.load;
  const ended = (error, stale = false) => {
    // A core set anew (useCore) while this one loaded is not this load's to end.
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
      // Parts that do not link are of two builds as well (their names carry the build's ID).
      (e) => ended(String((e && e.message) || e).slice(0, 120), Boolean(e) && (e.name === "StalePage" || e instanceof WebAssembly.LinkError)),
    );
  return false;
}

/**
 * Loads the rest unasked, and after a load that failed tries again by itself: `wait` later,
 * then twice as long each time, up to `REST_RETRY_MAX_MS`. `later(f, ms)` is the timer
 * (setTimeout); `then` is called at the end of each try. Nothing more once it is loaded, or
 * of another build.
 */
export function preloadRest(later = (f, ms) => setTimeout(f, ms), then = null, wait = REST_RETRY_MS) {
  const ended = () => {
    if (then) then();
    if (rest.state === "failed") later(() => preloadRest(later, then, Math.min(wait * 2, REST_RETRY_MAX_MS)), wait);
  };
  if (needRest(ended)) return;
  // A load that failed a moment ago is not tried again yet (needRest): asked when it may be.
  if (rest.state === "failed" && !rest.waiting.includes(ended)) later(() => preloadRest(later, then, wait), Math.max(1, rest.retryAt - rest.now()));
}

/**
 * What a screen of the rest shows in its place while it is not loaded ("" when it is): `what`
 * is "trace" or "view".
 */
export function restWords(what) {
  if (rest.state === "ready") return "";
  if (rest.state === "stale") return PARTS_NOTE;
  if (rest.state === "failed") return `${what === "trace" ? "The trace" : "This view"} could not be loaded (${rest.error}). Trying again.`;
  return "Loading";
}

/** The trace's view while the rest is not loaded: `words` (restWords) and nothing else. */
export function waitingTrace(words) {
  return { what: words, sub: "", sections: [], tools: [], note: "", rows: [], cols: [], nodes: null };
}

/**
 * What the page says when the engine that served it now serves another page (it was updated
 * and started again under an open tab): "" when it serves the same one, or when either answer
 * is missing (`was`, the page open: its own ID (PAGE_ID) and the engine's version when it
 * loaded, "" if not known; `now`, what /version.json says). Each is `{engine, page}`.
 */
export function staleNote(was, now) {
  const ok = (v) => v && typeof v.page === "string" && v.page !== "" && typeof v.engine === "string";
  if (!ok(was) || !ok(now) || was.page === now.page) return "";
  if (was.engine !== "" && was.engine !== now.engine) return `The engine serving this page is now ${now.engine} (this page is from ${was.engine}). Reload the page.`;
  return "The engine serves a newer copy of this page. Reload the page.";
}

/** The order `uids` with `uid` at place `to` (from 0); null when nothing moves. */
export function movedTo(uids, uid, to) {
  const from = uids.indexOf(uid);
  if (from < 0 || to < 0 || to >= uids.length || to === from) return null;
  const out = uids.filter((x) => x !== uid);
  out.splice(to, 0, uid);
  return out;
}

/**
 * The Dante output blocks dropped in the order `uids`: sent once (`send(uids, takeOver)`), after a
 * question where one goes silent for another (`reorder`, the core's blockOrder).
 */
export function dropBlocks(reorder, uids, ask, send) {
  if (reorder.question) ask(reorder.question, () => send(uids, true), "Move");
  else send(uids, reorder.takeOver);
}

/**
 * What the core is given of one peer (a `Peer`, or a test's object of the same members): its
 * key, reachability, the members read (null: not read yet), and its counter reads. A member
 * missing or undefined is left out. A device that is no engine is named by its model when it
 * has no name, as foundDevices names it.
 */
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
    // The device page's and the alert list's (view::device_page, view::alerts).
    identity: id ? { model: id.model ?? "", version: id.version ?? "" } : undefined,
    access: p.access,
    webUrl: p.webUrl,
    metricsUrl: p.metricsUrl,
    operational: p.operational,
    // Only from an engine that keeps them (engineKeepsAlerts); null: this browser's book.
    acknowledgedAlerts: engineKeepsAlerts(p) ? p.acknowledgedAlerts : null,
    // The clocks' and the device page's history (view::clocks, view::device_page).
    hasEngine: p.hasEngine,
    history: p.history,
    clockHistory: p.clockHistory,
    latencies: p.latencies,
    // A Peer keeps them as a Set, its snapshot as an array (unsupportedOf).
    unsupported: p.unsupported instanceof Set ? [...p.unsupported] : p.unsupported,
  };
  for (const k of Object.keys(out)) if (out[k] === undefined) delete out[k];
  return out;
}

/** A peer's snapshot as the JSON the core's exports take. */
const asCore = (p) => JSON.stringify(peerSnapshot(p));

/** A whole number for a u16 argument; anything else 0, which the core refuses. */
const u16 = (n) => (Number.isInteger(n) && n >= 0 && n <= 0xffff ? n : 0);

/** The core's order of names (view::name_order): -1, 0 or 1. */
export const nameOrder = (a, b) => core.nameOrder(String(a ?? ""), String(b ?? ""));

/** A name as drawn: "(no name)" for a blank one (view::display_name). */
export const displayName = (name) => core.displayName(String(name ?? ""));

/** Whether a name is blank, U+FEFF counted as white space (view::is_blank). */
export const isBlank = (name) => core.isBlank(String(name ?? ""));

// ---------------------------------------------------------------------
// One engine: an anyway-control-web engine over a WebSocket.

// setTimeout fires at once for a delay past 2^31 - 1 ms.
const MAX_DELAY = 2147483647;
// The device closes a WebSocket that sends a message over 64 KiB.
const MAX_MESSAGE = 64 * 1024;

/** Each member the page reads, by key, with the object it is on ("device" or "engine"). */
/** OcaNumericObserverList's Observation event. */
const LEVEL_EVENT = "3.1";

/** An Observation's readings: a peak then an RMS a channel, NaN where not measured. */
export function readLevels(value) {
  const list = value && Array.isArray(value.Reading) ? value.Reading : [];
  return Float64Array.from(list, Number);
}

/**
 * Whose the channels of an engine's lists of levels are, by the matrix's row and column keys.
 * A list is by position: the sends in the order of the engine's output endpoints, each with its
 * channels, and the outputs in port order.
 */
export function levelKeys(peer, kind) {
  if (kind !== "sends") {
    if (!Array.isArray(peer.ports)) return [];
    const { inputs, outputs } = portsOf(peer);
    // As the core names them (view::trace_view::input_key, output_key).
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

/** How long levels stand with no word from the engine, and how long a clip is shown. */
export const LEVELS_STALE_MS = 1000;
export const CLIP_HOLD_MS = 2000;
/** How often the channels' accessible names take the level. */
const LEVEL_NAMES_MS = 10000;
/** A meter's codes (the core's levels::Presence::code). */
const NOT_MEASURED = 0;
const CLIP = 255;

/** The levels last heard, by row and column key, for the page's meters. */
export class LevelBook {
  constructor() {
    this.held = new Map(); // key → {peak, rms, code, at, clipUntil}
    this.lists = new Map(); // engine and kind → the keys last told
  }

  /**
   * Takes one list from `engine`, whose channels are `keys`'; returns the keys whose meter
   * changed. A list that does not fit its keys (the page and the engine a change apart) says
   * nothing of any channel.
   */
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

  /** Forgets levels no longer told; returns the keys whose meter changed. */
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

/**
 * What may wait for the next draw, SLOW_DRAW_MS after the last at the latest: what is read on a
 * timer and moves all the time on a healthy device, and the lists of what is found, of which a
 * crew loading in changes dozens a second. Anything else (a route, a device lost, an alert) is
 * drawn at once, and with it what waited.
 */
const SLOW = new Set(["clock", "health", "events", "clockHistory", "deviceInfo", "devicesFound", "streamsSeen"]);
export const SLOW_DRAW_MS = 1000;
/** What a change asks for: no draw, one soon (SLOW), one now. */
const [NO_DRAW, SOON, NOW] = [0, 1, 2];

const MEMBERS = Object.freeze({
  ...Object.fromEntries(Object.entries(DEVICE).map(([k, m]) => [k, { ...m, on: "device" }])),
  ...Object.fromEntries(Object.entries(ENGINE).map(([k, m]) => [k, { ...m, on: "engine" }])),
});

/**
 * One device the page talks to. `glue` is the anyway-control-web module
 * (its `Engine`); `WebSocketImpl` the WebSocket class; `onChange()` is
 * called after anything this peer knows changes.
 */
export class Peer {
  constructor({ url, glue, WebSocketImpl, now, onChange, onLevels = null, served = false, foundName = "", roleMs = ROLE_MS, attention = new Attention(now) }) {
    this.attention = attention;
    this.key = normalUrl(url);
    this.url = url;
    this.served = served;
    this.foundName = foundName;
    this.now = now;
    this.onChange = onChange;
    // Told of levels, ten times a second: apart from onChange, which draws the page.
    this.onLevels = onLevels;
    this.levelsWanted = []; // the kinds of LEVEL_LISTS
    this.levelLists = new Map(); // the subscribed list's object number → its kind
    this.WebSocketImpl = WebSocketImpl;
    this.engine = new glue.Engine(now(), { keepAliveMs: KEEP_ALIVE_MS });
    this.sock = null;
    this.timer = null;
    this.clockTimer = null;
    this.answers = new Map();
    this.link = { state: "connecting" };
    /** When anything was last heard from it, in the page's own running time (Attention); null before. */
    this.heardAt = null;
    /** The same by the clock on the wall, a stopped page's time and all (Network.leave). */
    this.lastWord = null;
    this.reachable = false;
    this.identity = null;
    this.isAnyway = null;
    /** Connections in a row on which the device could not be read whole (halfRead). */
    this.halfReads = 0;
    // Its DeviceRole (the device manager's, property 3.6): where it is; null until read (and
    // when it has none to give), "" when it says none. `roleRead`: it has answered (or refused).
    this.role = null;
    this.roleRead = false;
    // How long the role may take to come; past it, it is not read (no location).
    this.roleMs = roleMs;
    this.roleTimer = null;
    this.roleAsk = null;
    // The objects found by role: the transport object, AnywayDevice, AnywayEngine (null: none).
    this.streams = null;
    this.device = null;
    this.engineObject = null;
    this.routes = null;
    this.identify = null;
    /** It is asked to show which computer it is, now. */
    this.identifying = false;
    this.ports = null;
    this.outputGroups = null;
    this.endpoints = null;
    this.statuses = null;
    this.deviceInfo = null;
    this.infoBefore = null;
    /** Each member's bytes as last read: the same again are no change (readMember). */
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
    // Whether a device view shows this engine: its clock's last points and its operational state
    // are read only then (showDetail).
    this.wantDetail = false;
    this.webUrl = "";
    // AnywayEngine class version 2: its metrics' address, the alerts acknowledged on it, its
    // events' cutoff (null until read, or when it does not have them: `unsupported`).
    this.metricsUrl = "";
    this.acknowledgedAlerts = null;
    this.eventsCleared = null;
    // A paged list's generation as last read whole, by key; and the read under way, by key.
    this.generations = new Map();
    this.paging = new Map();
    // Counter-set reads, oldest first, `{at, entries}`: the window and one read before it.
    this.counterReads = [];
    this.countersAsked = false;
    this.rises = null;
    this.pending = "";
    this.error = "";
    this.closedForGood = false;
    // The objects whose PropertyChanged this session subscribed to (it makes them again on
    // every new connection).
    this.subscribed = new Set();
    // Whether the changes are being applied, and whether a call was made meanwhile (kick).
    this.driving = false;
    this.asked = false;
    // One plan at a time: each waits for the one before it (Network.run).
    this.queue = Promise.resolve();
    this.endpointWaiters = [];
    // Whether the endpoints held are stale (being read again after a reconnect).
    this.endpointsStale = false;
    // What is still that of the connection before, perhaps another device's: no plan is made from
    // it (snapshot's endpointsStale). Asked again until it is read (tick).
    this.unread = new Set();
    // Times a plan's wait for the engine ran out: a plan queued before one is not made.
    this.settleMissed = 0;
    // Members this device answered it does not have (memberMissing): not asked again.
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
      // already closed
    }
    if (this.sock) {
      this.sock.socket.close();
      this.sock = null;
    }
    for (const a of this.answers.values()) if (a.reject) a.reject(new Error("the page closed this engine"));
    this.answers.clear();
    this.settleEndpoints();
  }

  // The host's loop (anyway-control-web's README, "The host's loop").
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
    // A read asked while the changes are applied (the next page of a list) is sent after
    // them, so that no change is applied out of its batch's order (see kick).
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

  /** After a call is made: drive now, or, while the changes are applied, send it after them. */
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
      // Heard again after a silence: drawn at once, for the sign, though it says nothing new.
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

  /** One change from the engine; true when what this peer shows changed. */
  change(c) {
    // Set by a read of a member in SLOW (readMember).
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
          // A value that is neither current nor stale (it went, or failed to read) is unknown.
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
          this.readMember("history"); // HistoryAdded: the newest lines are read again
          return false;
        }
        if (c.ono === DEVICE_MANAGER && c.event === "1.1") return this.managerChanged(c);
        if (c.event === LEVEL_EVENT && this.levelLists.has(c.ono)) {
          // Never a draw: the page paints its marks itself.
          if (this.onLevels) this.onLevels(this, this.levelLists.get(c.ono), readLevels(c.value));
          return false;
        }
        if (c.event === "1.1" && this.identify !== null && c.ono === this.identify) {
          // A standard class: the module has read the change (4.1, Active).
          if (c.id !== "4.1") return false;
          this.identifying = c.value === true;
          return true;
        }
        if (c.event !== "1.1" || !Array.isArray(c.data)) return false;
        if (this.routes !== null && c.ono === this.routes) {
          // AnywayRoutes' Sets went up: its list of sets is read again when it is needed.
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
            // Only the generation is raised: the list is read again when it moved.
            if (this.generations.get(d.key) !== d.value) this.readMember(d.key);
            return false;
          }
          this[d.key] = d.value;
          this.readBytes.delete(d.key);
          if (d.key === "deviceStates" && this.wantDetail) this.readOperational();
          return true;
        } catch {
          return false; // a value this page cannot read: left as it was
        }
      }
      case "answer": {
        const a = this.answers.get(c.request);
        if (!a) return false;
        this.answers.delete(c.request);
        // A value read is applied here, in the batch's order: an answer then a change after
        // it leave the change, whatever the promises' timing.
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

  /** The object with role `role`, or null. */
  findRole(role) {
    try {
      return this.engine.find(role);
    } catch {
      return null;
    }
  }

  /**
   * Live, and not whole: a list of the device's objects was asked for twice and not answered in
   * time (`truncated`: a page or a network too busy), and an object this page needs is not among
   * those read. Such a device is not judged by what is missing (called no Anyway device, say, and
   * closed for good): it is read again, HALF_READS times at most.
   */
  halfRead() {
    if (this.halfReads >= HALF_READS) return false;
    const found = [DEVICE_ROLE, STREAMS_ROLE, ENGINE_ROLE].filter((r) => this.findRole(r) !== null);
    if (found.length === 3) return false;
    return Boolean(this.engine.state().truncated) || (this.isAnyway === true && !found.includes(DEVICE_ROLE));
  }

  /** Attempts to connect that failed since the connection last held. */
  failedAttempts() {
    return this.engine.state().failedAttempts ?? 0;
  }

  /** Drops the connection; the engine makes another after its wait. */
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
    // A new connection may be to a newer device: each member is asked again.
    this.unsupported.clear();
    this.setsStale = true;
    this.generations.clear();
    this.paging.clear();
    this.readBytes.clear();
    // Until it is read again, the device ID held is that of the connection before.
    this.infoBefore = this.deviceInfo;
    this.unread = new Set(["deviceInfo", "states", "sendStates"]);
    this.identity = e.identity();
    this.device = this.findRole(DEVICE_ROLE);
    this.engineObject = this.device === null ? null : this.findRole(ENGINE_ROLE);
    this.routes = this.device === null ? null : this.findRole(ROUTES_ROLE);
    this.identify = this.device === null ? null : this.findRole(IDENTIFY_ROLE);
    this.identifying = false;
    // An Anyway device has AnywayDevice; any other AES70 device is listed by name and closed.
    this.isAnyway = this.device !== null;
    // Every AES70 device is asked where it is: one not ours is placed by the location it
    // reports, then closed (Network.changed).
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
      // Only the page's own engine shows itself on the page.
      [this.served ? this.identify : null, "1.1"],
      [this.device, "3.1"],
      [DEVICE_MANAGER, "1.1"],
    ]) {
      if (ono === null || this.subscribed.has(`${ono}/${event}`)) continue;
      try {
        e.subscribe(ono, event, t);
      } catch {
        continue; // tried again at the next connection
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

  /**
   * The kinds of levels the page shows (LEVEL_LISTS; none while it is hidden): the engine tells
   * only the lists a page is subscribed to, and measures nothing when there is none.
   */
  wantLevels(kinds) {
    if (this.levelsWanted.join() === kinds.join() || this.closedForGood) return;
    this.levelsWanted = [...kinds];
    if (this.reachable && this.isAnyway) {
      this.followLevels();
      this.drive();
    }
  }

  /** Subscribes to the engine's lists of levels, or leaves them. An older engine has none. */
  followLevels() {
    const wanted = new Map();
    for (const kind of this.levelsWanted) {
      const ono = this.findRole(LEVEL_LISTS[kind]);
      if (ono !== null) wanted.set(ono, kind);
    }
    const t = this.now();
    // A subscription is made again on every connection: one whose object is not the list any
    // more is taken back.
    for (const ono of this.levelLists.keys()) {
      if (wanted.has(ono)) continue;
      this.levelLists.delete(ono);
      try {
        this.engine.unsubscribe(ono, LEVEL_EVENT, t);
      } catch {
        // gone with its connection
      }
    }
    for (const [ono, kind] of wanted) {
      if (this.levelLists.has(ono)) continue;
      try {
        this.engine.subscribe(ono, LEVEL_EVENT, t);
        this.levelLists.set(ono, kind);
      } catch {
        // tried again at the next connection
      }
    }
  }

  /** The transport object's watched values, as the mirror holds them. */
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
        // not watched yet: its values come as changes
      }
    }
  }

  readAll() {
    for (const [key, m] of Object.entries(MEMBERS)) if (!m.onDemand || this.wantDetail) this.readMember(key);
  }

  /** The device manager's PropertyChanged: its name (3.4), its role (3.6) or its operational state (3.17). */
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

  /** The name once more: one given between the connection's own read and the subscription is not raised. */
  readName() {
    let r;
    try {
      r = this.engine.call(DEVICE_MANAGER, "GetDeviceName", [], this.now());
    } catch {
      return; // the connection went
    }
    const apply = (c) => {
      const name = c.outputs?.[0];
      if (typeof name !== "string" || name === this.identity?.name) return false;
      this.identity = { ...(this.identity ?? {}), name };
      return true;
    };
    this.answers.set(r, { apply });
  }

  /** A device view shows this engine (`on`) or no longer: what only it shows is read from now on. */
  showDetail(on) {
    if (this.wantDetail === on) return;
    this.wantDetail = on;
    if (!on) return;
    this.readMember("clockHistory");
    this.readMember("latencies");
    this.readOperational();
  }

  /** The device manager's DeviceRole (GetDeviceRole), into `role`. */
  readRole() {
    // Asked again on each connection (a reconnect may be to another device).
    clearTimeout(this.roleTimer);
    this.roleTimer = null;
    this.roleRead = false;
    if (!this.reachable || this.unsupported.has("role")) {
      this.roleRead = true;
      return;
    }
    // This asking: an answer to an earlier one (before a reconnect) is not this one's.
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
    // A device that takes the socket but never answers: past the deadline, no location (and a
    // device that is no Anyway device is closed, Network.changed).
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
        // Refused or not answered: no location.
        done();
      },
    );
  }

  /** The device manager's operational state (GetOperationalState), into `operational`. */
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

  /**
   * Every CLOCK_POLL_MS: the clock, the health and the newest events (none
   * of them raised as they move), and the counts while a subscription
   * receives.
   */
  tick() {
    for (const key of this.unread) if (key !== "ports") this.readMember(key);
    this.readMember("clock");
    this.readMember("health");
    this.readMember("events");
    // The seconds until a block can be added are never raised.
    if (this.danteBlocks?.wait) this.readMember("danteBlocks");
    if (this.wantDetail) {
      this.readMember("clockHistory");
      this.readMember("latencies");
      // Its uptime is never raised: read while a view shows it.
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

  /**
   * Reads the counter set of each receiver in `ids` (the transport object's
   * GetEndpointCounterSet, one call each) and takes them as one read. One
   * read at a time: a tick while one is under way asks nothing.
   */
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

  /** A read of the counts, taken at `at`: what rose in the last read, and in the window. */
  takeCounters(entries, at = this.now()) {
    // The newest read at or before the window's start, and those after it (view::status::take_read).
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

  /**
   * Reads member `key` (of DEVICE or ENGINE) into `this[key]`; a paged one
   * page by page from the first. The answer is applied as it comes, in
   * order with the changes around it (see change).
   */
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

  /**
   * One page of a paged list from `items.length`. The list is kept when its
   * total is read, all from one generation; a page of another generation
   * starts it again; a newer read of the same list (`token`) drops this one.
   */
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

  /** A value whose list `m.parts` comes a page an answer, the rest with each: as readPage does. */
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

  /** Member `key` read as `value`, from `bytes` (each answer's): whether that changed anything. */
  took(key, value, bytes) {
    const waited = this.unread.delete(key);
    const was = this.readBytes.get(key);
    const same = was && was.length === bytes.length && was.every((b, i) => b.length === bytes[i].length && b.every((x, n) => x === bytes[i][n]));
    if (same) return false;
    // The first value is waited for; the next ones may come with the next draw.
    this.changedSoon = SLOW.has(key) && this[key] != null && !waited;
    this.readBytes.set(key, bytes);
    this[key] = value;
    return true;
  }

  /** Asks method `m` of object `ono` with raw inputs; `take(value)` gets the answer read. */
  ask(ono, m, count, bytes, key, take) {
    let r;
    try {
      r = this.engine.callRaw(ono, 3, m.method, count, bytes, this.now());
    } catch {
      return; // the connection went: left as it was
    }
    this.answers.set(r, {
      apply: (c) => {
        let v;
        try {
          v = decodeAnswer(c.bytes, key, m.page);
        } catch {
          return false; // a value this page cannot read: left as it was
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

  /**
   * A promise of whether the endpoints came to meet `shown(endpoints)` within `ms`: checked
   * now (the change may have come before the answer) and at each change after.
   */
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

  /** A method of the transport object, by name, with its inputs; resolves to its answer. */
  call(method, args) {
    if (this.streams === null) return Promise.reject(new Error("this engine has no transport object"));
    return this.callOn(this.streams, method, args);
  }

  /** A method of object `ono`, by name, with its inputs; resolves to its answer. */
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

  /**
   * AnywayDevice SetClockSettings (method 3.7): domain, priority1, priority2, never lead.
   * Resolves when the engine has kept it; the clock is read again then.
   */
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

  /**
   * AnywayDevice RepickSendGroup (method 3.5): send `id` gets a new address, which the engine
   * picks. Resolves to the new address, `a.b.c.d:port`; the send states are read again.
   */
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
            // the address is read with the send states
          }
          this.readMember("sendStates");
          resolve(address);
        },
        reject,
      });
      this.kick();
    });
  }

  /** Method `level`.`method` of object `ono` with `count` inputs in `bytes`: the answer's bytes. */
  raw(ono, level, method, count, bytes) {
    return new Promise((resolve, reject) => {
      if (ono === null || !this.reachable) return reject(new Error("the page cannot reach that engine now"));
      const r = this.engine.callRaw(ono, level, method, count, bytes, this.now());
      this.answers.set(r, { resolve: (c) => resolve(Uint8Array.from(c.bytes ?? [])), reject });
      this.kick();
    });
  }

  /** AnywayDevice SetLinkOffset (3.11): the delay of subscription `id` in microseconds, 0 automatic. */
  async setDelay(id, us) {
    await this.raw(this.device, 3, 11, 2, inputBytes(["h", id >>> 16], ["h", id & 0xffff], ["h", us >>> 16], ["h", us & 0xffff]));
    this.readMember("latencies");
    this.readMember("states");
  }

  /** Send `id` to address `{group, port}`: its session and name stay (the text names it as it is). */
  async setSendAddress(id, { group, port }) {
    const { e, error } = endpointOf(this.snapshot(), id, 2);
    if (error) throw new Error(error);
    await this.call("SetEndpointAdaptationData", [id, Array.from(ENCODER.encode(`anyway-route-send 1\nname: ${e.UserLabel}\ngroup: ${group}\nport: ${port}\n`))]);
    this.readMember("sendStates");
  }

  /** What shows which computer it is: "Screen", "Lamp", "Tone" or "Nothing to show" (OcaWorker GetLabel, 2.8). */
  identifyBy() {
    return this.raw(this.identify, 2, 8, 0, new Uint8Array(0)).then((b) => decodeAnswer(b, "text"));
  }

  /** It shows itself for 10 s (OcaIdentificationActuator SetActive, 4.2). */
  identifyNow() {
    return this.raw(this.identify, 4, 2, 1, Uint8Array.of(1));
  }

  /** What is known of a newer version, a line for each fact; "": it does not say (OcaStringSensor GetReading, 5.1). */
  versionFacts() {
    const ono = this.findRole("Newest Version");
    return ono === null ? Promise.resolve("") : this.raw(ono, 5, 1, 0, new Uint8Array(0)).then((b) => decodeAnswer(b, "text"));
  }

  /** What the Dante devices it found say of their maker, model and version (network::product_lines); "": nothing, or it does not say. */
  danteProducts() {
    const ono = this.findRole("Dante Devices");
    return ono === null ? Promise.resolve("") : this.raw(ono, 5, 1, 0, new Uint8Array(0)).then((b) => decodeAnswer(b, "text"));
  }

  /** The system's switch "Look for new versions" (OcaBooleanActuator SetSetting, 5.2). */
  lookForVersions(on) {
    return this.raw(this.findRole("Version Check"), 5, 2, 1, Uint8Array.of(on ? 1 : 0));
  }

  /**
   * A method of AnywayEngine (ENGINE_CALLS) with raw inputs; resolves when the engine has done
   * it, after `then` (what to read again).
   */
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
          // An engine that reads the member but has no call for it: the browser keeps it.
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

  /** AnywayEngine AcknowledgeAlert (class version 2): alert `seq` as its text reads, for every controller. */
  acknowledgeAlert(seq, text) {
    return this.callEngine(ENGINE_CALLS.acknowledgeAlert, 2, acknowledgeParams(seq, text), () => this.readMember("acknowledgedAlerts"), "acknowledgedAlerts");
  }

  /** AnywayEngine ClearEvents (class version 2): the newest event becomes the cutoff every controller reads. */
  clearEvents() {
    return this.callEngine(ENGINE_CALLS.clearEvents, 0, new Uint8Array(0), () => this.readMember("eventsCleared"), "eventsCleared");
  }

  /** AnywayEngine MoveSpeakers (class version 4): the Speakers, silent now, play on output `id`, which the computer uses. */
  moveSpeakers(id) {
    return this.callEngine(ENGINE_CALLS.moveSpeakers, 1, stringBytes(id), () => {}, "outputGroups");
  }

  /** A change of the Dante output blocks (class version 7); they are read again after it. */
  changeBlocks(m, ...inputs) {
    return this.callEngine(ENGINE_CALLS[m], ENGINE_CALLS[m].inputs ?? inputs.length, inputBytes(...inputs), () => this.readMember("danteBlocks"), "danteBlocks");
  }

  /** AnywayRoutes ChangeEndpointChannelMap (method 3.1): the entries to put in endpoint `id`'s map, and those to take out. */
  changeMap(id, set, clear) {
    const entries = (l) => [["h", l.length], ...l.flatMap(([ch, p]) => [["h", ch], ["b", p.Direction], ["h", p.Index]])];
    return this.onRoutes(1, 3, inputBytes(["h", id >>> 16], ["h", id & 0xffff], ...entries(set), ...entries(clear)));
  }

  /** AnywayRoutes' method `method` with `count` inputs in `bytes`, which changes no route: the answer's bytes. */
  askRoutes(method, count = 0, bytes = new Uint8Array(0)) {
    return new Promise((resolve, reject) => {
      const r = this.engine.callRaw(this.routes, 3, method, count, bytes, this.now());
      this.answers.set(r, { resolve: (c) => resolve(Uint8Array.from(c.bytes ?? [])), reject });
      this.kick();
    });
  }

  /** AnywayDevice GetChecks: the answer's bytes. */
  askChecks() {
    return new Promise((resolve, reject) => {
      const r = this.engine.callRaw(this.device, 3, 17, 0, new Uint8Array(0), this.now());
      this.answers.set(r, { resolve: (c) => resolve(Uint8Array.from(c.bytes ?? [])), reject });
      this.kick();
    });
  }

  /** AnywayRoutes' method `method`, which changes routes, with `count` inputs in `bytes`. */
  onRoutes(method, count, bytes) {
    return new Promise((resolve, reject) => {
      const r = this.engine.callRaw(this.routes, 3, method, count, bytes, this.now());
      this.answers.set(r, {
        resolve: (c) => {
          // Every list of the endpoints that comes from here on was made after this change.
          this.endpointsThen = this.endpoints;
          resolve(c);
        },
        reject,
      });
      this.kick();
    });
  }

  /** One call of a plan: the transport object's, but for a Dante output block's channel. */
  callOp({ method, args }) {
    if (method === "ChangeEndpointChannelMap") return this.changeMap(...args);
    if (method === "Take") return this.onRoutes(2, 1, args[0]).then((c) => Uint8Array.from(c.bytes));
    if (method !== "SetDanteRoute") return this.call(method, args);
    const [uid, channel, s] = args;
    return this.changeBlocks("setDanteRoute", ["a", uid], ["h", channel], ["s", s.stream], ["s", s.origin], ["Q", s.session], ["h", s.channel]);
  }

  /**
   * The transport object's SetPortName: output (`output` true) or input `index` named `name`,
   * kept in the engine's patch. The ports are raised to every controller.
   */
  setPortName(output, index, name) {
    return this.call("SetPortName", [{ Direction: output ? 2 : 1, Index: index }, name]).then((c) => {
      // Shown at once; the raised ports follow.
      if (Array.isArray(this.ports)) {
        this.ports = this.ports.map((p) =>
          p && p.ID && p.ID.Direction === (output ? 2 : 1) && p.ID.Index === index ? { ...p, Role: name } : p,
        );
      }
      this.onChange(this);
      return c;
    });
  }

  /** The device's name (the device manager's SetDeviceName): the engine's name, kept in its patch. */
  rename(name) {
    return this.callOn(DEVICE_MANAGER, "SetDeviceName", [name]).then((c) => {
      this.identity = { ...(this.identity ?? {}), name };
      this.onChange(this);
      return c;
    });
  }

  /** The device's location (the device manager's SetDeviceRole): "" for none, kept by the device. */
  setRole(text) {
    return this.callOn(DEVICE_MANAGER, "SetDeviceRole", [text]).then((c) => {
      this.role = text;
      this.onChange(this);
      return c;
    });
  }

  /** After a hidden tab is shown again: what is due, and a retry at once if waiting. */
  wake() {
    if (this.closedForGood) return;
    this.engine.handleTimeout(this.now());
    if (this.engine.state().state === "waiting") this.engine.retryNow(this.now());
    this.drive();
  }

  /** What `buildView` reads. */
  snapshot() {
    return {
      key: this.key,
      url: this.url,
      served: this.served,
      foundName: this.foundName,
      reachable: this.reachable,
      link: this.link,
      // How long nothing was heard from it while the page listened (its clock is read every
      // CLOCK_POLL_MS).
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

/** How long nothing is heard of a device that was asked before a plan is given up (Network.heard; and 0.1 s). */
const ANSWER_MS = 1400;
/** What a call says that was given up, or whose connection went. */
const LOST = /^(no answer|the connection is closed|the page closed)/;
/** How long a plan waits, after its calls, for the endpoints they changed to be raised. */
const SETTLE_MS = 1500;
// How long a device has to say its role (GetDeviceRole) before it is taken to have none.
const ROLE_MS = 5000;
const STILL_WAITING = "still waiting for the engine to say what it did; tap again";

/**
 * Every engine the page talks to: the one that served it (`homeUrl`), each
 * engine that one finds by DNS-SD, and those named in the address
 * (`extraUrls`; `ignoredUrls` are those named that are not on the local
 * network, to be said). One Peer each, at most MAX_PEERS open; only local
 * hosts (localEngineUrl) are opened, besides the engine that served the page.
 */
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
    /** Engines that were live and went without a goodbye, by their ID (engineId): `{ name, since }`. */
    this.gone = new Map();
    /** The check after a stop: since when, and the engines that were live then, each with its failed attempts. */
    this.check = null;
    const beating = setInterval(() => this.beat(), BEAT_MS);
    // In Node (the tests) it holds nothing open.
    beating.unref?.();
    this.homeKey = normalUrl(homeUrl);
    this.extras = extraUrls.map(normalUrl);
    this.ignoredExtras = [...ignoredUrls];
    this.ignoredFound = [];
    this.notOpened = new Set();
    this.add(homeUrl, true, "");
    for (const u of extraUrls) this.add(u, false, "");
  }

  /**
   * Follows the levels of the first MAX_LEVEL_ENGINES engines, the one that serves the page
   * first, then in list order: each costs the page work ten times a second.
   */
  shareLevels() {
    const engines = [...this.peers.values()].filter((p) => p.isAnyway && p.reachable);
    this.levelEngines = { followed: Math.min(engines.length, MAX_LEVEL_ENGINES), of: engines.length };
    engines.forEach((p, i) => p.wantLevels(i < MAX_LEVEL_ENGINES ? this.levelsWanted : []));
  }

  beat() {
    if (this.attention.beat()) {
      // Each stop begins the check anew, with those still looked for: nothing was tried while the
      // page stood. `first` is the page's own time at the first of stops in a row.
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

  /** Whether the links are not judged yet, after a stop (page-code.md, "Functions"). */
  stillChecking() {
    const since = this.attention.now() - this.check.at;
    // What fails before FAILED_TELLS_MS says nothing, neither then nor later.
    if (since < FAILED_TELLS_MS) {
      for (const key of this.check.live.keys()) this.check.live.set(key, this.peers.get(key)?.failedAttempts() ?? 0);
    }
    if (since < CHECKING_MS[0]) return true;
    // Stops in a row cannot hold it for good: the page's own time from the first counts too.
    if (Math.max(since, this.attention.ms - this.check.first) >= CHECKING_MS[1]) return false;
    return [...this.check.live].some(([key, failed]) => {
      const p = this.peers.get(key);
      if (!p || p.closedForGood) return false;
      // Not what was sent before the stop and read after it: its clock is asked every
      // CLOCK_POLL_MS, so a living one has said something new by then.
      if (p.reachable && p.heardAt >= this.check.ms + CLOCK_POLL_MS) return false;
      return since < FAILED_TELLS_MS || p.failedAttempts() <= failed;
    });
  }

  /** The page was stopped a moment ago and reads its links again: the sign says so. */
  get checking() {
    return this.check !== null || this.attention.stopped;
  }

  /** The kinds of levels the page shows (Peer.wantLevels), now and for engines to come. */
  wantLevels(kinds) {
    this.levelsWanted = kinds;
    this.shareLevels();
  }

  /** Peers open, or opening: a device closed because it is not an engine does not count. */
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
    // A device that is no Anyway device is closed once it has said where it is (its role).
    if (peer.isAnyway === false && peer.roleRead && !peer.closedForGood) peer.close();
    this.shareLevels();
    this.onChange(soon);
  }

  /**
   * Opens a peer for each local device found (each at its core listener), and closes those no
   * longer listed. A device is opened once by its device ID: the served device's own entry
   * (`ownAid`, its GetDeviceInfo ID: it may find itself) and a second entry of one ID are left
   * out. An entry with no ID (NO_AID) is opened by its URL alone.
   */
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

  /** What the page says about devices it did not open: `{ignored: [url], notOpened: n}`. */
  notes() {
    return { ignored: [...new Set([...this.ignoredExtras, ...this.ignoredFound])], notOpened: this.notOpened.size };
  }

  /**
   * A peer whose device is not in the list of those found any more. An engine that was
   * live, went silent and left with no goodbye is kept, for the link sign to say, until it is
   * back or a person takes it away.
   */
  leave(p) {
    const id = engineId(p);
    if (p.isAnyway !== true || p.lastWord === null) return;
    const silent = this.now() - p.lastWord;
    // Just after a stop of the page itself its last word may have waited to be read since before:
    // whether it said goodbye is not known then, and it is kept.
    const slept = this.attention.wokeAt !== null && this.now() - this.attention.wokeAt < CHECKING_MS[1];
    // One found at another address is kept as well, until it is live there.
    if (silent <= GOODBYE_MS && !slept) return;
    this.gone.delete(id);
    this.gone.set(id, { name: (p.identity && p.identity.name) || p.foundName || p.key, since: Math.round(Date.now() - silent) });
    while (this.gone.size > GONE_KEPT) this.gone.delete(this.gone.keys().next().value);
  }

  /** Those gone, for the link sign (linkDevices), without any that is back: by its ID, whatever its name or address. */
  goneDevices() {
    for (const p of this.peers.values()) if (p.reachable) this.gone.delete(engineId(p));
    return [...this.gone].map(([id, g]) => ({ name: g.name, state: "lost", since_ms: g.since, waited_ms: 0, connected: false, gone: id }));
  }

  /** Takes one gone device away, or all (`id` null). */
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

  /**
   * Runs a plan on the player's engine, after any plan already running
   * there: `makePlan()` is called when its turn comes, from what the engine
   * says then, so two quick taps never plan from the same endpoints.
   */
  run(peer, makePlan, pending) {
    const missed = peer.settleMissed;
    const job = peer.queue.then(() => {
      // A wait ran out since this tap: the endpoints may not show the last change yet, so no
      // plan is made from them. The person taps again.
      if (peer.settleMissed !== missed) throw new Error(STILL_WAITING);
      return this.runNow(peer, makePlan, pending);
    });
    peer.queue = job.catch(() => {});
    return job;
  }

  /**
   * Whether the device answers now, asked what changes nothing (a refusal is an answer too). What is
   * sent on a link that is down is carried out when it is back, long after it was given up; and
   * what another controller did before the answer is known when it comes.
   */
  async heard(peer) {
    let timer;
    const from = this.now();
    // On a slow way it waits its turn behind other calls: as long as anything is heard, it is there.
    const quiet = () => this.now() - Math.max(from, peer.lastWord ?? 0) >= this.answerMs;
    const late = new Promise((r) => {
      // A busy page hears what has come before it looks a second time.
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
        // Connected again, it is read again: what it was last heard to play is no word of now.
        peer.connectAgain();
        throw new Error(NOT_SENT);
      }
      if (!peer.reachable) throw new Error(away);
      let ops, before;
      // What a Dante channel was given is not given again: the same source twice is a person's yes.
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
          // Somebody removed the subscription in the same instant: planned again without it, as the
          // engine shows it now.
          const id = now.args[0];
          // An engine from before the one call: planned again as the calls it has.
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
      // The next plan is made from endpoints that show all this one did, whenever their change
      // comes (before the last answer or after it). If they do not in time, none is made.
      if (ops.length) {
        // A list that came after the last change of a map was answered has them all, whatever
        // somebody changed since.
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
      // Given up, or its connection went: what was on its way may have been carried out, or still
      // be. The device says so when it is read again; nothing more is sent on that connection.
      if (LOST.test(err?.message)) {
        if (/^no/.test(err.message)) peer.connectAgain();
        why = new Error("No answer: maybe made. Look before you press again.");
      }
      peer.error = refusalText(why && why.message);
      throw why;
    } finally {
      peer.pending = "";
      // The states may not have been raised yet: read them now.
      if (sent) peer.readMember("states");
      this.onChange();
    }
  }

  /** The peer of engine `key`, or a refusal when the page cannot reach it. */
  reach(key) {
    const peer = this.peer(key);
    if (!peer || !peer.reachable) throw new Error("the page cannot reach that engine now");
    return peer;
  }

  /**
   * Turns one route on engine `key` on or off: `route` is `{name, channel, output}`, stream
   * `name`'s channel played on output `output` (routePlan).
   */
  route(key, route, on) {
    let peer;
    try {
      peer = this.reach(key);
    } catch (e) {
      return Promise.reject(e);
    }
    return this.run(peer, (snap) => routePlan(snap, route, on), `${route.name} ${route.channel} → ${route.output}`);
  }

  /** Makes send `sendId`'s channel `k` on engine `key` carry input `input` (pickPlan). */
  pick(key, sendId, k, input) {
    let peer;
    try {
      peer = this.reach(key);
    } catch (e) {
      return Promise.reject(e);
    }
    return this.run(peer, (snap) => pickPlan(snap, sendId, k, input), `input ${input} → send channel ${k}`);
  }

  /** Removes those of engine `key`'s subscriptions `ids` that still play on no output. */
  removeOrphans(key, ids) {
    const peer = this.peer(key);
    if (!peer || !peer.reachable) return Promise.reject(new Error("the page cannot reach that engine now"));
    return this.run(peer, (snap) => orphanPlan(snap, ids), "removing subscriptions that play on no output");
  }

  /** Sets an engine's clock role (page-code.md, "Functions"). */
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

  /**
   * Runs an edit of engine `key` made by `makePlan(snapshot)` (sendNamePlan, subLabelPlan,
   * sendChannelsPlan, enablePlan), after any plan already running there.
   */
  edit(key, makePlan, pending) {
    let peer;
    try {
      peer = this.reach(key);
    } catch (e) {
      return Promise.reject(e);
    }
    return this.run(peer, makePlan, pending);
  }

  /** Renames engine `key` (the device manager's SetDeviceName, kept in its patch). */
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

  /** Sets the location of device `key` (SetDeviceRole); "" clears it. At most 255 bytes, as a name. */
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

  /** Names output (`output` true) or input `index` of engine `key` (SetPortName, kept in its patch). */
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

  /** Acknowledges, on engine `key`, alert `seq` as its text reads (AcknowledgeAlert). */
  async acknowledgeAlert(key, seq, text) {
    const peer = this.reach(key);
    try {
      await peer.acknowledgeAlert(seq, text);
    } finally {
      this.onChange();
    }
  }

  /** Has engine `key`'s Speakers play on what its computer uses now (MoveSpeakers). */
  async moveSpeakers(key, id) {
    await this.reach(key).moveSpeakers(id).catch((err) => {
      throw / answered /.test(err?.message) ? new Error("this has changed since; look again") : err;
    });
  }

  /**
   * A change of the Dante output blocks on engine `key`, which passes it on to the others, and says why
   * it refuses one in its history: that is what a person is told.
   */
  async changeBlocks(key, m, ...inputs) {
    const peer = this.reach(key);
    const before = peer.history?.[0]?.seq ?? 0;
    try {
      await peer.changeBlocks(m, ...inputs);
    } catch (err) {
      // Given up, or its connection went: it may have been carried out.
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

  /** Clears engine `key`'s events for every controller (ClearEvents): its log is kept. */
  async clearEngineEvents(key) {
    const peer = this.reach(key);
    try {
      await peer.clearEvents();
    } finally {
      this.onChange();
    }
  }

  /** Peer method `what` of engine `key`, drawn when it is done. */
  async on(key, what, ...args) {
    const peer = this.reach(key);
    try {
      return await peer[what](...args);
    } finally {
      this.onChange();
    }
  }

  /** Gives send `id` of engine `key` a new address, which the engine picks; resolves to it. */
  async repickSend(key, id) {
    const peer = this.reach(key);
    try {
      return await peer.repickSend(id);
    } finally {
      this.onChange();
    }
  }

  /**
   * Only engine `key` is shown in a device view (none: ""): what only a view shows is read for
   * it, and for its peer when it is opened later (a link to an engine found afterwards).
   */
  showDetail(key) {
    this.detailKey = key;
    for (const p of this.peers.values()) p.showDetail(p.key === key);
  }

  wake() {
    for (const p of this.peers.values()) p.wake();
  }
}

// ---------------------------------------------------------------------
// The browser part.

/** Whether a row can be routed to a column: a stream's channel to an output. */
export function routable(row, col) {
  return Boolean(row && col) && row.kind === "stream" && col.kind === "output";
}

/** The crosspoint under a finger (page-code.md, "Functions"). */
export function nearestCell(table, x, y) {
  const inside = (r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  const body = table.querySelector("tbody");
  if (!body || !inside(body.getBoundingClientRect())) return null;
  // The headers and the names are sticky: where they are drawn, not where their rows are, bounds
  // the grid once it has scrolled (the last header row's first cell, the first name cell).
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

/** Where the matrix's header ends, as drawn: its last row, or the phone's short one over it. */
export function headFoot(table) {
  const strip = table.previousElementSibling;
  const n = strip?.matches(".strip.on") ? strip.firstElementChild : table.querySelector("thead tr:last-child th");
  return n ? n.getBoundingClientRect().bottom : -Infinity;
}

/** How long a control must have been where it is before a press on it acts, in ms (page-code.md, "The press guard"). */
export const PRESS_SETTLE_MS = 800;

/**
 * Where the matrix's rows and columns are drawn (client coordinates, whole px): each channel
 * row's top by its key, each channel column's left by its key. `null` when the table is not
 * drawn at all (another tab is shown), which is no place to have moved from.
 */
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

/** The rows and columns of `after` that are not where `before` had them (page-code.md, "Functions"). */
export function gridMoved(before, after, by = null) {
  const out = { rows: new Set(), cols: new Set() };
  if (!before || !after) return out;
  const same = (was, now, d) => was !== undefined && (by ? Math.abs(was - d - now) <= 1 : was === now);
  for (const [k, top] of after.rows) if (!same(before.rows.get(k), top, by ? by.dy : 0)) out.rows.add(k);
  for (const [k, left] of after.cols) if (!same(before.cols.get(k), left, by ? by.dx : 0)) out.cols.add(k);
  return out;
}

/** How often the page looks where its matrix and controls stand, in ms (and at every press). */
export const PLACE_SAMPLE_MS = 100;
/**
 * How long after a wheel, a finger's drag, a key or a mouse button a scroll is the user's own,
 * in ms; each scroll that is theirs extends it (a scroll that glides on).
 */
export const USER_SCROLL_MS = 250;
/** Whether a scroll seen at a look is the user's own, and whether one taken for theirs is taken back (page-code.md). */
export function scrollJudge(was, { now, resized, scrolled, input, strict }) {
  const viewAt = resized ? now : was.viewAt;
  const users = !strict && now - viewAt >= USER_SCROLL_MS && scrolled && input;
  const takenBack = resized && now - was.theirsAt < USER_SCROLL_MS;
  return { users, takenBack, viewAt, theirsAt: takenBack ? -Infinity : users ? now : was.theirsAt };
}

/** How long after a pointer was last heard the page goes on looking every PLACE_SAMPLE_MS, in ms. */
export const ATTENDED_MS = 5000;

/** `moves` (each `{ at, ... }`, oldest first) without those older than PRESS_SETTLE_MS at `now`. */
export function recentMoves(moves, now) {
  return moves.filter((m) => now - m.at < PRESS_SETTLE_MS);
}

/**
 * Whether the crosspoint of `row` and `col` was somewhere else, or not there, less than
 * PRESS_SETTLE_MS before `now`: `moves` is what gridMoved found at each draw, with `at`, its time
 * (`all`: the whole matrix moved).
 */
export function cellUnsettled(moves, row, col, now) {
  return recentMoves(moves, now).some((m) => m.all || m.rows.has(row) || m.cols.has(col));
}

/** What a control is, whatever element draws it now: the same after its list is drawn anew. */
export function controlKey(n) {
  const a = (name) => n.getAttribute(name) ?? "";
  const data = Object.entries({ ...n.dataset }).sort(([x], [y]) => (x < y ? -1 : x > y ? 1 : 0));
  return JSON.stringify([n.tagName, n.id ?? "", data, a("href"), a("name"), a("aria-label"), (n.textContent ?? "").trim().slice(0, 80)]);
}

/** The controls a press acts on, outside the matrix's crosspoints (theirs is cellUnsettled). */
export const CONTROLS = "button, a, select, input, textarea, summary";
/** Not measured at each draw: the matrix's own header controls, which only open something (page-code.md). */
export const UNMEASURED = "table.matrix";
// A walk that never enters the matrix (thousands of crosspoints on a large page), where the
// document can make one; else a query, with what stands in the matrix left out one by one.
const PLACED = CONTROLS.replace("button", "button:not(.x)");
function placed(root) {
  const doc = root.ownerDocument;
  if (!doc || !doc.createTreeWalker) return [...root.querySelectorAll(PLACED)].filter((n) => !n.classList.contains("x") && !n.closest(UNMEASURED));
  const out = [];
  // 1: elements. 1, 2, 3: accept, reject (with all below it), skip.
  const walk = doc.createTreeWalker(root, 1, (n) => (n.matches(UNMEASURED) ? 2 : n.matches(PLACED) ? 1 : 3));
  while (walk.nextNode()) out.push(walk.currentNode);
  return out;
}

/** The controls drawn under `root` and where (client coordinates): `[{ key, left, top, right, bottom }]`. */
export function controlPlaces(root) {
  const out = [];
  for (const n of placed(root)) {
    const r = n.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) continue;
    out.push({ key: controlKey(n), left: Math.round(r.left), top: Math.round(r.top), right: Math.round(r.right), bottom: Math.round(r.bottom) });
  }
  return out;
}

/** Whether two controlPlaces are the same controls in the same places. */
export function samePlaces(a, b) {
  return a.length === b.length && a.every((p, i) => p.key === b[i].key && p.left === b[i].left && p.top === b[i].top && p.right === b[i].right && p.bottom === b[i].bottom);
}

/**
 * Whether another control than `key` was at the point less than PRESS_SETTLE_MS before `now`:
 * `moves` is `[{ at, was }]`, the controlPlaces before each draw that moved any. A control
 * that appears where none was is pressed at once.
 */
export function otherWasThere(moves, key, x, y, now) {
  return recentMoves(moves, now).some((m) => m.was.some((p) => p.key !== key && x >= p.left && x <= p.right && y >= p.top && y <= p.bottom));
}

/** The link's state in one word. */
const LINK_WORDS = { live: "Live", waiting: "Lost", closed: "Closed", connecting: "Connecting" };

/** Below this width the matrix is the phone's: a grid that scrolls both ways, a long press says first. */
const PHONE = "(max-width: 699px), (max-width: 999px) and (max-height: 499px)";
/** Below this width the trace is the sheet, not a panel. */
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
  // The pairing code is shown once /pair.svg loads. The engine serves it beside the page (its own
  // or a --page folder's) unless its AES70 listener is on loopback or the link is too long for a
  // code; then the image fails and the section stays hidden.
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
  // The width rule is screenOf's; the queries only say when to ask it again.
  const screenNow = () => screenOf(window.innerWidth, window.innerHeight);
  let screen = screenNow();
  let standing = 0;
  let tabsShape = "";
  let alertsSig = "";
  let clocksSig = "";
  let network = null;
  let view = null;
  let drawQueued = false;
  // What is folded, by group key: rows (a device or a stream) and columns (an engine).
  const folded = new Set(load());
  let shape = "";
  // Each cell's button with its row and column keys (never joined: a key holds a stream's name,
  // which may hold any character); each row and column by key.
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
  // What this browser keeps (docs/design/routing-page-v2.md, "Clear"): in private browsing, for
  // this visit only.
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
      // not kept
    }
  }
  // The lock (view::take, in the core): its mode, the edits that wait for TAKE, and its words.
  // Null until the core is loaded.
  let lock = null;
  let mode = null;
  /** As last drawn: the button's word, the fault and the quiet words of the line, and what is there. */
  let lockIs = { word: "", bad: "", quiet: "", hint: "", planned: false, off: false, failed: false };
  /** Each marked crossing, by crossKey: the mark's kind and words. */
  let marks = new Map();
  /** The list is asked for, or a take that failed in part opened it. */
  let listOpen = false;
  const live = () => network.peer(network.homeKey)?.link.state === "live" && !network.checking;
  const lockDo = (what, words = "", more = "", down = now()) => (lock ? lock.act(what, words, more, down, now(), live()) : "");
  const clockNow = () => minuteIn(Date.now());
  /** The Location being typed for an engine, kept across draws: `{key, typed, question}` (the core's Question, or null). */
  let locEdit = null;
  /**
   * An input picked for a send in Edit, that waits for a word: `{key, who, id, k, input, name, was}`
   * (`was`: what the channel carried when it was asked), or null.
   */
  let pickAsked = null;
  const SINCE = "it changed since";
  /** Whether `p` (a peer's snapshot) is still what `q` was asked about: the device, the send, its input. */
  const pickStands = (q, p) => {
    const s = p && !p.endpointsStale && engineId(p) === q.who && sendsOf(p).find((x) => x.id === q.id);
    return Boolean(s) && s.name === q.name && s.inputs[q.k - 1] === q.was;
  };
  const applyScreen = () => document.body.classList.toggle("phone", screen === "phone");
  applyScreen();

  /** The lock as the core has it now, against the view last built: the button, the line, the marks. */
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
      // Locked while a field is being edited: the engine's value back, any question closed unanswered.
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
    // Where no list stands open beside the grid, the line scrolls away: the button does not.
    text(ui.beside, bad);
    ui.beside.title = bad;
    // Grey for a moment only, mostly: it must not look so longer than it is.
    clearTimeout(greyTimer);
    if (off) greyTimer = setTimeout(beat, 250);
    const was = marks;
    marks = new Map(list.map(([row, col, kind, words]) => [crossKey(row, col), [kind, words, row, col]]));
    for (const [k, [kind, , row, col]] of was) if (!marks.has(k)) paintMark(row, col, null, kind);
    for (const [k, [kind, words, row, col]] of marks) {
      paintMark(row, col, kind, words);
      // Changed since: what stood under a finger is another thing now.
      if (kind === "refused" && was.get(k)?.[0] !== kind) {
        flipped.set(k, now());
        settling();
      }
    }
    const kept = lockDo("saved");
    if (kept !== keptEdits) keepEdits(kept);
    drawLine();
  }
  /** A crossing's planned mark over its route's own, or that one alone. */
  function paintMark(row, col, kind, words) {
    const b = table.rows.get(row)?.crossings.find((x) => x[1] === col)?.[0];
    if (!b) return;
    attr(b, "data-kind", kind ?? routeAt(row, col)?.kind);
    attr(b, "aria-label", kind ? `${b.title}, ${words}` : b.title);
  }
  // The edits outlive a reload, not the tab.
  let keptEdits = "";
  let greyTimer = 0;
  function keepEdits(v) {
    keptEdits = v;
    try {
      sessionStorage.setItem("anyway-route-edits", v);
    } catch {
      // not kept
    }
  }

  // The button: a press (its release on it) goes on to the next word, held for 0.6 s it is
  // Direct. The core judges the press by the word that stood there as it went down.
  const HOLD_DIRECT_MS = 600;
  let holding = null;
  /** When a press was made, by the page's clock: a busy page hears of it later. The events' clock may
      be another (after a sleep), so only how long ago is taken from it, and nothing past 2 s. */
  const madeAtTime = (ev) => {
    const ago = new Event("x").timeStamp - ev.timeStamp;
    return now() - (ago > 0 && ago < 2000 ? ago : 0);
  };
  /** The result that is open as the button goes down has been read: what is said next is not hidden
      by it. Not one that came while edits wait: the next take says it again. */
  const listSeen = () => listOpen && !lockIs.planned && lockDo("opened");
  function lockDown(ev) {
    if (holding || !lock) return;
    listSeen();
    const h = { id: ev.pointerId, at: madeAtTime(ev), stamp: ev.timeStamp, word: lockIs.word, fired: false, timers: [] };
    holding = h;
    const after = (f, at) => h.timers.push(setTimeout(f, at - now()));
    let due = now() + HOLD_DIRECT_MS;
    const held = () => {
      // Late: the page was busy, and the release may be waiting to be heard.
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
  /** Let go, on the button (`on`: the event) or not. */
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
    // Every engine at once; each says for itself what became of its part. The plan is made as its
    // turn comes, from what it and those that send to it say then.
    const asTheyAre = (key) => {
      const all = [key, ...lockDo("devices", key).split("\n")].map((k) => network.peer(k)?.snapshot()).filter(Boolean);
      return JSON.parse(lock.plan(JSON.stringify(all.map(peerSnapshot)), key));
    };
    const number = crypto.getRandomValues(new Uint8Array(8));
    const apart = new Set();
    /** Its part in one call, all of it or nothing, where the engine has that. */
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
  // Slid off, still down: nothing. (Of the pointer that holds it; a key's hold has none.)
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
  // A click with no press before it is a script's, or a screen reader's.
  ui.lock.addEventListener("click", (ev) => {
    if (ev.detail !== 0) return;
    listSeen();
    pressLock(lockIs.word, madeAtTime(ev));
  });
  // Every action takes a press of its own: a key held down repeats none.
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
      // Ctrl may come down before the key is let go.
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
  // After a sleep, or five minutes, what is unlocked with nothing planned is locked: told by a beat,
  // and before any press is heard.
  // Unlocked, it is drawn each second as well: how long a device is waited for, and when it locks,
  // move with nothing else to draw.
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
  // A field being typed in is a press too.
  ui.device.addEventListener("input", () => lockDo("pressed"));
  /** What was pressed is gone from the page: the focus goes on from the button. */
  const toLock = () => ui.lock.focus({ preventScroll: true });
  const cancelEdits = () => {
    say(lockDo("cancel"));
    drawLock();
    drawTrace();
    toLock();
  };
  ui.cancel.addEventListener("click", cancelEdits);
  /** What the last take changed is put back, on each engine that made its part: only where nobody changed it since. */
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
    // Opened by this press: what stood there before is no press's concern.
    look();
    pageMoves = [];
  });
  // A button of its own: List under somebody's finger or focus never becomes it.
  ui.direct.addEventListener("click", () => {
    say(lockDo("hold"));
    drawLock();
    toLock();
  });
  $("trace-close").addEventListener("click", () => (traced === null && setsAt === null && lockIs.planned ? cancelEdits() : closeTrace()));
  // The lock is pressed without leaving a field first (leaving it would write what was typed).
  ui.lock.addEventListener("mousedown", (ev) => ev.preventDefault());
  const screenChanged = () => {
    const to = screenNow();
    if (to === screen) return;
    screen = to;
    applyScreen();
    queueDraw();
  };
  const book = loadAlertBook(kept("anyway-route-alerts"));
  // The clocks trusted on this page (Trust leaders), and when each leader alarm was first seen.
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

  // The status line has one height whatever it says (page.css): it is above the matrix, and
  // must never move it under a pointer. What does not fit is cut, and whole in its title.
  let told = ["", ""];
  let toldAt = -Infinity;
  /** The screens of their own modules that were fetched. */
  const own = {};
  /** The computers that join two networks, by key, with what each says (the object "Networks"). */
  const joins = new Map();
  /** `t`, after `strong` (a column's name). A fault of the plan stands before it. */
  const say = (t, strong = "") => {
    told = [strong, t];
    toldAt = now();
    drawLine();
  };
  /** Where a press on LOCKED shows what can be edited: a device's page says so on each field. */
  const onMatrix = () => !deviceRoute(location.hash) && tabOf(location.hash) === "matrix";
  function drawLine() {
    // That it locks soon goes before what was done last.
    const soon = lockIs.quiet.startsWith("Locks in");
    // A join that is broken stands there until something is done, and again a while after.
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
    // On a phone there is no side to hold it.
    ui.setsLine.hidden = ui.setsGo.hidden || screen !== "phone" || list || !onMatrix();
    // What is said goes first: a long one has the whole line.
    if (!ui.setsLine.hidden && ui.status.scrollWidth > ui.status.clientWidth) ui.setsLine.hidden = true;
  }
  // What is drawn in another language than English (words.mjs), once it is here.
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

  /** A draw for what may wait (SLOW): with the next one, or SLOW_DRAW_MS after the last. */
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

  // --- the matrix

  /** The view's devices, groups and channels by key: the core's drawn rows and columns name them. */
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

  /**
   * The columns as drawn (view::fold::drawn_columns): a folded location is one column standing for
   * all of its own, as is a folded engine. Each carries the location it is in and the rule that
   * begins at its left edge (a fold of other sound outputs, `more`, among a device's): `bl-loc` where a location begins, `bl-dev` a device, `bl-grp` a second
   * block (a computer's Apps, its Speakers) of one device.
   */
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
    // After them all, where a block is added.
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

  /** The rows as drawn (view::fold::drawn_rows): headers for each location, device and stream, a row per channel of what is open. */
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
    // Two networks joined: what came over stands in a group of the other one.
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

  /**
   * A device's name: its place within its location, quiet, before it ("Rack B / "), and the whole
   * path, location first, as its title.
   */
  function nameParts(name, place) {
    return place ? [el("span", "pre", `${place} / `), name] : [name];
  }

  /** A device's header: a fold button (the chevron) and its name, which opens it. */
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

  /**
   * A device's note: plain text, or, with a hint (`title`), a link to its view (`href`) carrying
   * the hint as its title, in the note's own quiet style.
   */
  function noteOf(note, title, href, cls) {
    if (!title || !href) return el("span", cls, note);
    const a = el("a", `${cls} hint`.trim(), note);
    a.href = href;
    a.title = title;
    return a;
  }

  /** A device's name alone, which opens it: for a device with nothing to fold. */
  function deviceName(label, href, place = "", located = "") {
    const name = el(href ? "a" : "span", href ? "dev fold-name alone" : "fold-name alone");
    name.append(...nameParts(label, place));
    if (located) name.title = `${located} / ${label}`;
    if (href) name.href = href;
    return name;
  }

  /** Where a row's device opens: an engine, or an address streams come from; none for "Not found". */
  function rowDeviceHref(v, key) {
    if (v.receives.some((d) => d.key === key)) return deviceHash("engine", key);
    const host = `\u0002host${SEP}`;
    if (key.startsWith(host) && key.length > host.length) return deviceHash("host", key.slice(host.length));
    return null;
  }

  /**
   * A column device's header: its name on end over its first column, its fold under it, so that
   * it never widens its columns and every crosspoint stays square (a name past 160 px is cut
   * short; the header's title says it whole).
   */
  function headName(...parts) {
    const h = el("span", "dh");
    h.append(...parts);
    return h;
  }

  /** Watches the matrix's header rows' heights, for the rows that stick under them. */
  let headSizes = null;

  // --- levels: one mark in each send channel's header. A level sets an
  // attribute on its mark and nothing else: the matrix is not drawn for it, and nothing moves.

  const levels = new LevelBook();
  /** The marks as last built, by row and column key; and the short header's, by column key. */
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

  /** The open trace's levels, in words, each in its step. */
  function paintTraceLevels() {
    for (const n of document.querySelectorAll("[data-level-of]")) text(n, `level ${levels.words(n.dataset.levelOf)}`);
  }

  /** The levels the page shows now: none while hidden, all of them while a trace is open. */
  function followLevels() {
    if (network) network.wantLevels(document.hidden ? [] : traced !== null ? TRACE_LEVELS : MATRIX_LEVELS);
  }

  /**
   * A channel's name in its header says its level too, for who does not see the mark: as the
   * focus comes to it, and every LEVEL_NAMES_MS for a screen reader that reads past it. Never
   * faster, and never of the one in focus: a name that changes there is read out again.
   */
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

  /** An engine told a list of its levels. */
  function levelsTold(peer, kind, readings) {
    levelsChanged(levels.take(peer.key, kind, levelKeysOf(peer, kind), readings, performance.now()));
    if (traced !== null) paintTraceLevels();
  }

  // The keys are made again only when what they are made of was: not ten times a second.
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

  // A send channel's title says its level in words, as it is when the pointer comes to it.
  ui.matrix.addEventListener("pointerover", (ev) => {
    const th = ev.target.closest("th.rh[data-row]");
    const b = th?.querySelector("button[data-level-name]");
    if (!b) return;
    th.dataset.said ??= th.title;
    th.title = `${th.dataset.said}\nSends: ${levels.words(b.dataset.levelName)}`;
  });

  /**
   * What the table is built of: its head and columns (`head`, their text), and each row by its
   * key, with its text, its element and its crosspoints. A row whose text and columns are the
   * same is kept, element and all; only the others are built. On a large network a device
   * coming or going is a few rows of thousands.
   */
  let table = { head: "", rows: new Map() };
  /** The elements whose places the press guard reads (gridPlaces): each channel's row and each column's foot, by key. */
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
    // Two rows of one key (never seen): nothing is told apart by key then, and all is built.
    const keyed = new Set(rowList.map((r) => r.key)).size === rowList.length;
    const same = keyed && head === table.head && ui.matrix.tBodies.length === 1;
    if (!same) {
      meters = new Map();
      buildHead(v, columns);
    }
    // The columns' own objects are this draw's.
    cols = new Map(columns.map((c) => [c.key, c]));
    const was = same ? table.rows : new Map();
    const now = new Map();
    for (const r of rowList) {
      const text = rowText(v, r);
      const old = was.get(r.key);
      // `on`: each crossing, on or off, as last drawn, also through a row built anew.
      now.set(r.key, old && old.text === text ? old : { text, shows: null, on: table.rows.get(r.key)?.on ?? new Map(), ...buildRow(v, r, columns) });
    }
    const tbody = same ? ui.matrix.tBodies[0] : ui.matrix.appendChild(el("tbody"));
    for (const [key, old] of was) {
      const kept = now.get(key);
      if (kept === old) continue;
      old.tr.remove();
      // Built anew, its meter is the new one's.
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

  /** All that a row's element is built from, as text. */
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

  /** Which way the grid reads: the columns receive, the rows send. */
  const axes = () => [el("span", "axis", `${WORDS.page_receive} →`), el("span", "axis", `${WORDS.page_send} ↓`)];

  function buildHead(v, columns) {
    const table = ui.matrix;
    const thead = el("thead");
    const h0 = el("tr", "h-loc");
    const h1 = el("tr", "h-device");
    const h2 = el("tr", "h-block");
    const h3 = el("tr", "h-channel");
    // The corner, one cell a row (a cell spanning rows would not stay put when the headers stick).
    const corner = (cls, ...words) => {
      const th = el("th", `corner ${cls}`);
      th.append(...words);
      return th;
    };
    h0.append(corner("c0"));
    h1.append(corner("c1"));
    h2.append(corner("c2"));
    h3.append(corner("c3", ...axes(), el("span", "sent", WORDS.page_level_sent)));
    // The columns in runs: of one location, then of one device, then of one block.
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
        // A folded location: its chevron, its name on end in the device row, one summary column.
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
          // No outputs, no sends: its name, which opens it, over one column that routes nothing.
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
            // The computer's other sound outputs: one narrow column that opens them to its right.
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
            // What the output receives, over its number.
            nm.dataset.called = c.ch.label;
            nm.dataset.levelName = c.key;
            th3.append(meter(c.key, meters, true), nm);
            h3.append(th3);
          }
        }
      }
    }
    thead.append(h0, h1, h2, h3);
    // The rows under the device row stick below it, however tall its names make it (measured
    // whenever the rows change size: laid out, a font loaded).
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

  /** A row's element and its crosspoints, `[button, column key]`. */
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
        // Nothing to send (an engine with no inputs, a device with no stream): its name, and why.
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

  /**
   * The short header, over the last STRIP px of the tall one once no more than that is left of it:
   * each device's name on end over its outputs' levels and numbers, as wide as the real columns. A
   * press on it touches a column (its whole name is said in the line); it never changes a route.
   */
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
      // Two lines of the name where there is room for them.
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
    // Under the page's header, and on a phone the line, where the page's own scroll has taken the
    // grid's top.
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
  /** The column touched last, white in the short header; `tell`: said whole in the line. */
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
    // What a row's cells show is all in this: the columns, what stands under the folded ones and
    // which engines take a press (`across`), what the row stands for, and its routes with their
    // words. The same as at the last draw: nothing of them is touched, and no crossing of that
    // row went on or off. (Its names are in the row's own text: buildMatrix.)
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
    // The route just made, on its row and its column.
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

  /**
   * The state and words of every crossing of `changed` rows (`[row as drawn, its place in the
   * table]`), and their folded cells' dots (updateMatrix). All is asked of the core at once:
   * asked cell by cell, a large matrix took seconds.
   */
  function drawCells(columns, changed, engines, usable, at) {
    const colAt = new Map(columns.map((x, i) => [x.key, i]));
    const channelKeys = (list) => JSON.stringify(list.map((x) => (x.ch ? x.key : "")));
    const labels = JSON.parse(view.core.labels(channelKeys(changed.map(([r]) => r)), channelKeys(columns)));
    changed.forEach(([{ key: rk }, row], i) => {
      const on = new Map();
      for (const [b, ck] of row.crossings) {
        const route = routeAt(rk, ck);
        // A route that went on or off since the last draw, by another's doing: a press aimed at
        // it as it was would undo what it now is.
        const was = row.on.get(ck);
        on.set(ck, route !== null);
        if (was !== undefined && was !== (route !== null)) {
          const key = crossKey(rk, ck);
          // This page's own press, come true: seen once, and when.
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
        // The words are the core's (view::lock::labels): v2's aria-label, and the cell's title.
        const x = labels[i]?.[colAt.get(ck)];
        if (x) {
          attr(b, "aria-label", x[0]);
          attr(b, "title", x[0]);
          // A device's own send on its own receive: dimmed, still a button (the core's rule).
          b.parentElement?.classList.toggle("own", x[1]);
        }
      }
      row.on = on;
    });
    // Folded blocks: a dot where any route inside is on.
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

  /** A column's engine as the view now has it (the columns are kept while their shape is). */
  function deviceOf(c) {
    return view.receives.find((x) => x.key === c.device.key) ?? { ...c.device, reachable: false, ready: false };
  }

  const tapOf = (target) => JSON.parse(view.core.tap(mode ?? "locked", JSON.stringify(target)));

  /**
   * What a tap's result opens: the trace of a send or receive (on the Matrix tab, when opened
   * from the Clocks or Alerts tab), a device, a clock's view, or the alert itself (the Alerts
   * tab, where it is listed).
   */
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
    // What the core says the tap does (view::lock::tap): in Edit it is planned (view::take); in
    // Direct, a plan on one engine, made
    // again when that engine's queue reaches it, from its endpoints as they are then, so that
    // two quick taps never plan from the same endpoints; Locked, the crossing's trace.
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
    // What the press does, said when it is done: "off", "on", or "on, takes over from" and what
    // the output plays until this is there (an output plays one channel).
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
    // This page's own change: these crosspoints taking these states are no surprise, until
    // the engine has said it is done and the page has drawn it.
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

  /** How long a made route's row and column stay marked, so that a wrong one is noticed. */
  const MADE_MS = 2500;
  let madeAt = null;
  /** Whether the last draw marked any (updateMatrix). */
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

  // --- presses: nothing acts on a control that has just slid under the pointer

  const MOVED = "The matrix moved as you pressed. Nothing changed; press again.";
  const FLIPPED = "This route changed as you pressed. Nothing changed; press again.";
  /** When a crosspoint went on or off other than by this page's own press. */
  const flipped = new Map();
  /**
   * What this page's own press asked for, each until when: the crosspoint it switches, and the
   * one it replaces, with the state each is to take. Only those are no surprise; anything
   * else in the column is another's doing.
   */
  const mine = new Map();
  /** When each crosspoint last took the state this page's own press asked for. */
  const ownSeen = new Map();
  const crossKey = (row, col) => `${row}\u0001${col}`;
  /** The last look (page-code.md, "The press guard"): where all stood, and when. */
  let stood = null;
  /** When the user last did what scrolls: a wheel, a finger's drag, a key, a mouse button. */
  let userAt = -Infinity;
  let held = false;
  /** When the window's size last changed, and when a scroll was last taken for the user's. */
  let scrolls = { viewAt: -Infinity, theirsAt: -Infinity };
  /** How far the matrix is scrolled, by the window and by every box around it. */
  const scrolledBy = () => {
    let x = window.scrollX;
    let y = window.scrollY;
    for (let n = ui.matrix.parentElement; n && n !== document.documentElement; n = n.parentElement) {
      x += n.scrollLeft;
      y += n.scrollTop;
    }
    return { x, y };
  };
  /** A pointer was heard: somebody is there (set below, with the timer it keeps). */
  let attend = () => {};
  /** `strict`: around a draw, where no scroll is the user's. */
  function look(strict = false) {
    const now = performance.now();
    const was = stood;
    const root = document.documentElement;
    // The window's size, without what a phone's address bar takes or gives while one scrolls.
    stood = { grid: gridPlaces(ui.matrix, gridOf()), controls: guarded().flatMap(controlPlaces), at: scrolledBy(), view: `${root.clientWidth}x${root.clientHeight}` };
    gridMoves = recentMoves(gridMoves, now);
    pageMoves = recentMoves(pageMoves, now);
    if (!was) return;
    const dx = stood.at.x - was.at.x;
    const dy = stood.at.y - was.at.y;
    // Whose scroll it is: scrollJudge.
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
  /** Whether a press on this crosspoint must wait: it moved, or went on or off, a moment ago. Says so. */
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
  /** The press under way on a control outside the crosspoints: what was pressed, and whether it acts. */
  let down = null;
  let settleTimer = 0;
  /** Where the pointer last was (a mouse or a pen; a finger while it is down). */
  let pointerAt = null;

  /** While anything moved less than PRESS_SETTLE_MS ago, the document says so (`data-settling`). */
  function settling() {
    document.documentElement.dataset.settling = "1";
    clearTimeout(settleTimer);
    settleTimer = setTimeout(() => {
      delete document.documentElement.dataset.settling;
    }, PRESS_SETTLE_MS);
  }

  /** What the guard covers: the page and the line above it, and the sheet with the list in it. The
      lock has a rule of its own (view::take::Take::press). */
  const guarded = () => [mainEl, ui.line, ...(listIn === "sheet" ? [sheetEl] : [])];
  /** The control a press at `n` is on: none in the matrix's crosspoints, none the guard does not cover. */
  const controlOf = (n) => {
    const c = n && n.closest ? n.closest(CONTROLS) : null;
    return c && !c.classList.contains("x") && guarded().some((g) => g.contains(c)) ? c : null;
  };

  /** A click made by a pointer that must not act: nothing else hears it. */
  const drop = (ev) => {
    ev.stopImmediatePropagation();
    ev.preventDefault();
  };

  document.addEventListener(
    "pointerdown",
    (ev) => {
      attend(ev);
      if (!ev.isPrimary) return;
      // Where everything stands now, before this press counts as the user's doing.
      look();
      if (ev.pointerType === "mouse") held = true;
      pointerAt = { x: ev.clientX, y: ev.clientY };
      const c = controlOf(ev.target);
      down = { key: c ? controlKey(c) : null, at: ev.target, refused: false, moved: false, held: Boolean(c) };
      // Beside the matrix, in its view, where a row that has just gone may have been.
      const t = ev.target;
      if (!c && t.closest && ui.views.matrix.contains(t) && !t.closest("tbody") && !t.closest(CONTROLS) && recentMoves(gridMoves, performance.now()).length) say(MOVED);
      if (c && otherWasThere(pageMoves, down.key, ev.clientX, ev.clientY, performance.now())) {
        down.refused = true;
        // Nothing takes the press: no focus, no list opened.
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
      // A button let go where the page did not hear it.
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
      // The device's page waits with its draw for the click, which may come after this.
      const d = down;
      if (d?.held) setTimeout(() => ((d.held = false), queueDraw()), 100);
      // Drawn anew under the press: the control pressed is gone, or another is there now.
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
      // A key's click, or a script's (detail 0), is on the control itself, whatever moved.
      if (ev.detail === 0 || !down) return;
      const d = down;
      down = null;
      if (d.refused) return drop(ev);
      // Pressed beside a control, and one slid under the pointer before the release.
      if (d.moved && d.key === null && controlOf(ev.target)) {
        drop(ev);
        say(MOVED_PAGE);
      }
    },
    true,
  );
  window.addEventListener("hashchange", () => {
    // Another view, by the user's own doing: what was drawn before is no press's concern.
    pageMoves = [];
  });

  // What scrolls by the user's own hand. A wheel and a finger's drag scroll in the browser
  // before the page hears of them (Chrome: the scroll is already there when the wheel event
  // comes), so the scroll found at that moment is theirs; a key is heard first, and what moved
  // before it is not taken for theirs.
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
      // A scroll that follows the user's own goes on being theirs while it glides.
      const now = performance.now();
      const theirs = held || now - userAt < USER_SCROLL_MS;
      look();
      if (theirs) userAt = now;
    },
    true,
  );
  window.addEventListener("resize", () => look());
  document.addEventListener("visibilitychange", () => look());
  // Only while somebody is there (page-code.md, "The press guard").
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
  // The mouse left the window.
  document.documentElement.addEventListener("pointerleave", (ev) => attend(ev));

  /**
   * Before the matrix is drawn anew: the crosspoint to keep where it is (the one under the
   * pointer, else the first one in view), as its row's top and its column's left.
   */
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
    // The rows from the anchor's on, in the order drawn: the first of them still there is kept.
    const from = (map, key, least) => {
      const keys = [...map.keys()];
      const i = key !== null && map.has(key) ? keys.indexOf(key) : keys.findIndex((k) => map.get(k) >= Math.floor(least));
      return i < 0 ? [] : keys.slice(i).map((k) => [k, map.get(k)]);
    };
    return { rows: from(places.rows, rowAt, top), cols: from(places.cols, colAt, left) };
  }

  /** After the matrix is drawn anew: scrolled so that the anchor is where it was, as far as it scrolls. */
  function keepAnchor(anchor) {
    if (!anchor || ui.matrix.getClientRects().length === 0) return;
    const now = gridOf();
    // The first of them still there: its place now, against the one it had.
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
    // What the matrix's own scroll could not take, the page's takes (it stops at its ends).
    if (dx || dy) window.scrollBy(dx, dy);
  }

  // The trace open now (a TraceFrom), and what opened it, which takes the focus back on Close.
  // It is drawn again from the core on every draw (the panel on the desktop, the sheet below
  // 1200 px); it stays open when its route goes, the core's note says so.
  let traced = null;
  let press = null;
  let tracer = null;
  let tracedCell = null;
  let tracedIn = null;
  /** Where the list of what waits for TAKE is: "panel", "sheet" or null. */
  let listIn = null;
  let tracedSig = "";
  let tracerSel = null;
  /** What finds an opener again after the matrix is drawn anew: `[selector, data]` for byData. */
  function selectorOf(n) {
    const d = n && n.dataset;
    if (!d) return null;
    if (d.row && d.col) return ["button.x", { row: d.row, col: d.col }];
    if (d.send) return ["button.name", { send: d.send }];
    if (d.receive) return ["button.name", { receive: d.receive }];
    if (d.tree) return ["button.open", { tree: d.tree }];
    return null;
  }
  /** Where focus goes back to: the opener, found again if it was redrawn, else the matrix's first control. */
  function focusBack(back, sel) {
    let n = back && back.isConnected ? back : sel ? byData(document, ...sel) : null;
    if (!n) n = ui.matrix.querySelector("button, a[href]") ?? (traceEl.hidden ? null : $("trace-close"));
    if (n) n.focus();
  }
  /** What takes the focus in the panel's body. */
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
    // The list closed is the list seen.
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

  /** A tap on a value (a Said's `opens`): what the core says it does. */
  function tapSaid(target, opener) {
    const t = tapOf(target);
    if (t.type !== "open") {
      if (t.why) say(t.why);
      return;
    }
    // The sheet is modal: what it opens (a device, an alert) is seen with the sheet closed.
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
    // Not `level`: an alert, drawn here too, has a level of its own (how grave it is).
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
          // A problem line: its square and first words (the state) red, what follows muted.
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
  /** Whether anything in the matrix is lit (applyLit): with nothing to light or to take away, a table of thousands of cells is not searched. */
  let litShown = false;
  /** The path in the matrix: its cells lit, its headers marked, the cell that opened it. */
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
  /** The cell a long press holds stays outlined through a redraw, its row and column lit. */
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
  /** The list of what waits for TAKE, or of how the last one went, in the shape of a trace. */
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
    // Beside the grid it stands when the line has scrolled away: why TAKE is grey is said here too.
    const why = screen === "desktop" && lockIs.off && !steps.some((x) => x[4] === lockIs.bad) ? lockIs.bad : sub;
    return { ...waitingTrace(""), title, sub: why, sections, tools: again ? [{ words: again, again: true }] : [] };
  }
  // The saved sets: what of them the panel shows, or null. `at`: "list", "one" (with its `id`), "save" or
  // "file", or "ready": the answer to "Ready for the show?"; `scope` and `name` as chosen; `ask`: what is to be confirmed.
  let setsAt = null;
  let setsReading = false;
  let setsRetryAt = 0;
  // The set last opened names the devices of the show.
  let showSet = "";
  // Each device's own checks as it answered: `{ at, bytes }` by key, no bytes where it has no such member.
  const checksOf = new Map();
  let checksAt = -Infinity;
  const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  const setsCall = (what, arg = {}) => {
    const home = network.peer(network.homeKey);
    const how = { seed: hex(crypto.getRandomValues(new Uint8Array(16))), at: Date.now(), by: `Page of ${home?.identity?.name || "an engine"}` };
    return JSON.parse(lock.sets(what, view.core, JSON.stringify({ ...how, ...arg })));
  };
  /** The engines that can keep sets, as far as they answer. */
  const setsPeers = () => [...network.peers.values()].filter((p) => p.reachable && p.routes != null && !p.unsupported.has("sets"));

  /** Reads each engine's list of sets that changed, then the sets nobody's copy of which is read; and, unlocked, has every engine keep them all. */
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
  /** Writes what the core has made ready to `engines`, in its order. Why not, where one refused; "" when all have it. */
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
  /** A change of the sets: `what` with `arg`, written to every engine; then what was done is said and `to` shown. */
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
  /** Asks every device for its checks; one that gives none is not checked. */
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
  /** "Ready for the show?": the core's answer (Lock::ready), as its lines. */
  function readyView() {
    if (now() - checksAt >= CHECKS_MS) readChecks();
    const bytes = [];
    for (const { at, bytes: b } of checksOf.values()) bytes.push(Math.min(255, Math.ceil((now() - at) / 1000)), b.length >> 8, b.length & 255, ...b);
    // Those that went without a goodbye are no peers any more.
    const lost = network.goneDevices().map((g) => g.name.replace(/\n/g, " "));
    const d = lock.ready(view.core, [showSet, ...checksOf.keys(), ...lost].join("\n"), Uint8Array.from(bytes)).split("\n");
    return { ...waitingTrace(""), title: "Ready check", d, sections: [], tools: [], nodes: () => setsNodes("ready", d, "", false) };
  }
  // Screens of their own modules, each fetched when it is first opened: "replace" (Replace a computer), "networks" (Join two networks) and "report".
  const OWN = {
    replace: ["Replace a computer", () => import("./replace.mjs").then((m) => m.replaceScreen({ el, network, inputBytes, refusalText, queueDraw, used: (p) => subscriptionsOf(p.snapshot()).length }))],
    networks: ["Join two networks", () => import("./networks.mjs").then((m) => m.networksScreen({ el, network, inputBytes, refusalText, queueDraw, joins, view: () => view }))],
    report: ["Report", () => import("./report.mjs").then((m) => m.reportScreen({ el, network, refusalText, queueDraw }))],
  };
  let ownWords = "";
  const loadOwn = (at) => (own[at] ? Promise.resolve() : OWN[at][1]().then((s) => (own[at] ??= s)));
  const joinAt = new Map();
  /** Looks for them: each is asked now and then, and one that joins two more often. */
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
  /** The tab Networks holds the screen of the join, and lets go of it when another is opened. */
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
  /** `arg`: for "replace" the device ID of the computer that is chosen as the broken one. */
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
  /** What the panel shows of the sets, and how it is drawn (`nodes`). */
  function setsView() {
    if (setsAt.at === "ready") return readyView();
    if (OWN[setsAt.at]) return ownView(setsAt.at);
    if (!setsReading && now() >= setsRetryAt && setsPeers().some((p) => p.setsStale !== false)) readSets();
    // One that went away keeps none for now; back again, its list is read anew.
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
        // Files and protecting are for a desk: every engine has a copy anyway.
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
  /** A set is planned in Edit, for TAKE; the list of what waits takes the panel. */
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
      // Sixty-four sets of the largest size there is.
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
    // The panel sits beside the matrix: on any other view the trace is the sheet, and the list is
    // there when it is asked for.
    const beside = screen === "desktop" && onMatrix();
    const sets = traced === null && setsAt !== null && lock !== null && Boolean(view && view.core);
    const list = !sets && traced === null && lock !== null && (lockIs.planned ? listOpen || beside : listOpen && lockIs.failed);
    if (list) tv = needRest(queueDraw) ? listView() : { ...waitingTrace(restWords("list")), title: "List" };
    if (sets) tv = needRest(queueDraw) ? setsView() : { ...waitingTrace(restWords("sets")), title: "Sets" };
    // The trace is in the module's second part: loaded when a trace is first opened, drawn then.
    if (traced !== null && view && view.core && !needRest(queueDraw)) {
      // Said where the trace will be: "Loading", or why it is not.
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
      // Focus inside the body goes to the same control (by index) in the new one.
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

  /** A device's page opens (read-only while Locked, as the core says). */
  let deviceEditable = false;
  function openDevice(key, editable) {
    deviceEditable = Boolean(editable);
    const kind = view && view.receives.some((x) => x.key === key) ? "engine" : "host";
    location.hash = deviceHash(kind, key);
  }

  function act(what, promise, after) {
    // A change made is a press: unlocked, five minutes with none lock the page (Take::beat), and
    // a person at work in Dante out or a device's view made none of the matrix's.
    lockDo("pressed");
    say(`${what} …`);
    promise
      .then((r) => say(`${what} · ${typeof r === "string" && r ? r : "done"}`))
      .catch((err) => {
        const why = refusalText(err && err.message);
        // Cut on a phone: what became of it, or what to do, comes before what it was.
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
    // A pointer's press on a crosspoint acts at its release (below); a key's click acts here.
    const b = ev.target.closest("button.x");
    if (b) return ev.detail === 0 ? clickCell(b) : undefined;
    // A channel's name opens its trace, in either mode: a send's down to what plays it, a
    // receive's up to what feeds it.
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
    // A device's name opens its page: the core says whether it can be changed.
    const dev = ev.target.closest("a.dev");
    if (dev && view && mode !== null && !ev.metaKey && !ev.ctrlKey && !ev.shiftKey && ev.button === 0) {
      const route = deviceRoute(dev.getAttribute("href"));
      // A Dante output block's is its own, and followed as any link.
      if (!route || route.kind === "block") return;
      ev.preventDefault();
      const t = tapOf({ type: "deviceName", device: route.id });
      if (t.type === "open") opens(t.open, dev);
      else say(t.why || "nothing to do");
    }
  });

  // The row and column under the pointer, marked in their headers.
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

  // --- the phone: the matrix in a grid that scrolls both ways; a tap acts, a long press says first

  const HOLD_MS = 500;
  /** The least a finger's cell is: 44 px each way, whatever the cell's own size. */
  const FINGER = 44;
  const clearPress = () => {
    if (!press) return;
    clearTimeout(press.timer);
    if (press.callout) press.callout.remove();
    const was = press.b;
    const lit = press.fired;
    press = null;
    // The cell outlined only for the press, not the one a trace is of.
    if (was.parentElement && !(tracedCell && was.dataset.row === tracedCell.row && was.dataset.col === tracedCell.col)) was.parentElement.classList.remove("tapped");
    if (!lit) return;
    for (const n of ui.matrix.querySelectorAll("[data-press]")) {
      n.classList.remove(n.dataset.press);
      delete n.dataset.press;
    }
    applyLit();
  };

  /** The long press's callout, over its cell: the crossing's names, from the core. */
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

  /** `box` put in the grid over cell `b`, kept inside the grid's width; below it where there is no room above. */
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

  /** What a crosspoint shows: its route, on or off, and what is planned there. */
  const shownAtCell = ({ dataset: { row, col } }) => `${routeAt(row, col) !== null}${marks.get(crossKey(row, col))?.[0] ?? ""}`;
  /** The pressed cell as the grid has it now (it is drawn anew when its shape changes). */
  const pressedCell = () => {
    const b = press.b;
    return b.isConnected ? b : byData(ui.matrix, "button.x", { row: b.dataset.row, col: b.dataset.col });
  };
  // A press on a crosspoint, by a mouse, a finger or a pen: the crossing is fixed when the
  // pointer goes down (its row and column, not the element, which a draw replaces) and acted
  // on when it comes up, only if the pointer is still on it. One that moved less than
  // PRESS_SETTLE_MS before the press takes none.
  ui.matrix.addEventListener("pointerdown", (ev) => {
    // A second finger cancels. A mouse's press whose release was never heard (let go outside
    // the window) is forgotten for the new one.
    if (press && ev.pointerType === "touch") return clearPress();
    if (press) clearPress();
    if (!ev.isPrimary || (ev.pointerType === "mouse" && ev.button !== 0)) return;
    const phone = ev.pointerType === "touch" && phoneQ.matches;
    // A header, a name or a fold is a control of its own, whatever cell lies under it.
    if (phone && ev.target.closest("th")) return;
    const b = phone ? nearestCell(ui.matrix, ev.clientX, ev.clientY) : ev.target.closest("button.x");
    if (!b) {
      // Where no crossing is now, in a matrix that has just moved: one may have been there.
      const bare = ev.target.closest("tbody") && !ev.target.closest(CONTROLS);
      if (bare && recentMoves(gridMoves, performance.now()).length) say(MOVED);
      return;
    }
    if (unsettled(b)) return;
    // Whether the route is on now: the press is to change that, and acts only if it still is so at the release.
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
  // The release is heard wherever it lands: the pressed element may be gone, drawn anew.
  document.addEventListener("pointerup", (ev) => {
    if (!press || ev.pointerId !== press.id) return;
    const { phone, redrawn, on: wasOn, at: downAt } = press;
    const again = pressedCell();
    clearPress();
    // Another made or took away this very route while the pointer was down: the press would
    // undo it. Not so this page's own press before, drawn only now: a second press on it
    // (a quick double tap) acts on what the first one made.
    if (again && shownAtCell(again) !== wasOn) {
      const own = ownSeen.get(crossKey(again.dataset.row, again.dataset.col));
      if (own === undefined || own < downAt) return say(FLIPPED);
    }
    let on = false;
    if (again && phone) {
      // A finger: within its 44 px of the crossing, as when it went down.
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


  // --- clocks: one row each; its name opens its view, which has every detail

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
      // A leader alarm is said in the row under its clock, not only in a title.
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
    // A select being used is not replaced under the person; nor is anything when no row
    // changed, and a focused name link keeps the focus when one did.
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

  // Trust leaders (F61): the leaders seen now join the clocks this browser trusts; a leader it
  // trusts is no "unknown leader". Detection only: the engines still follow the best clock.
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
        // The select shows what was picked: drawn again from what the engine says now.
        clocksSig = "";
        draw();
      });
  });

  // --- alerts and events

  /** An alert as listed: its text opens what the core says it opens (its trace, its clock, or itself). */
  /** The press that settles what the engine asks about a subscription, and what it accepts (the core's words: view::replaced). */
  function settleNodes(key, id, about, settle) {
    const button = (words, says, right) => {
      const b = el("button", "text", words);
      b.type = "button";
      b.dataset.accept = `${key} ${id} ${settle.name} ${right} ${settle.asked}`; // another offer is another button
      b.setAttribute("aria-label", [`${words}: ${about}`, says].filter(Boolean).join(". "));
      b.addEventListener("click", () => act(`${about}: ${words}`, network.edit(key, (p) => settlePlan(p, id, settle, right), words), () => queueDraw()));
      return says ? [" ", b, " ", el("span", "detail", says)] : [" ", b];
    };
    return [...button(settle.words, settle.says, false), ...(settle.right ? button(settle.right, "", true) : [])];
  }

  /** A button that leads to "Replace a computer", beside the matrix. */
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

  /** The computers this page has read and that have not answered for `AWAY_MS`: `[{id, name, since}]`. */
  const awaySince = new Map();
  let awaySig = "";
  function away() {
    const gone = [...network.peers.values()].filter((p) => !p.reachable && p.deviceInfo && p.identity?.name && p.routes != null);
    const here = new Set([...network.peers.values()].filter((p) => p.reachable).map(engineId));
    for (const k of awaySince.keys()) if (!gone.some((p) => p.key === k)) awaySince.delete(k);
    for (const p of gone) if (!awaySince.has(p.key)) awaySince.set(p.key, Date.now());
    // One whose place another computer has now is replaced already.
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
    // It changes the engine: not in Locked.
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

  /** The engines whose alerts were read now (their engineId): only theirs can be resolved. */
  function alertsRead() {
    const out = new Set();
    for (const p of network.snapshots()) if (p.isAnyway && p.reachable && Array.isArray(p.alerts)) out.add(engineId(p));
    // The page's own (the leader alarms) are read at every draw.
    out.add("clocks");
    return out;
  }

  function drawAlerts(v) {
    observeAlerts(book, v.alerts, alertsRead(), Date.now());
    keep("anyway-route-alerts", saveAlertBook(book));
    const s = alertSections(book, v.alerts);
    // Redrawn only when what is listed changed, and a focused link keeps the focus (by its
    // alert's id and list) when it is.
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
        // The same alert where it is listed now; one gone, the link in its place in its list.
        const links = [...lists[at.list].querySelectorAll("a[data-alert]")];
        const back = byData(ui.views.alerts, "a[data-alert]", at) ?? byData(ui.views.alerts, "a[data-alert]", { alert: at.alert }) ?? links[Math.min(place, links.length - 1)];
        if (back) back.focus();
      }
    }
    const any = drawAway() + s.standing.length + s.resolved.length + s.acknowledged.length > 0;
    // A note (an engine that does not report alerts) is said whatever is listed.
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

  /** The tabs (the phone's Alerts and Clocks at the end) and the one view shown. */
  function drawTabs() {
    const onDevice = Boolean(deviceRoute(location.hash));
    document.body.classList.toggle("on-device", onDevice);
    const tab = onDevice ? "" : tabOf(location.hash);
    for (const t of TABS) ui.views[t].hidden = t !== (tab || "matrix");
    // Networks: while two are joined, and as long as it is open.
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
    // Acknowledged on the engines that keep them, for every controller. One whose text changed
    // meanwhile is refused (out of range): it stays standing, as it should.
    const asked = Promise.allSettled(ask.map((a) => network.acknowledgeAlert(a.engineKey, a.seq, a.text))).then((all) => {
      // An engine without the call (BadMethod): this browser keeps those, as for any such engine.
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
    // Cleared on the engines that keep a cutoff, for every controller; the log is kept.
    const kept = engines.filter((p) => p.reachable && engineKeepsEvents(p));
    if (!kept.length) {
      say("Events cleared");
      return;
    }
    const asked = Promise.allSettled(kept.map((p) => network.clearEngineEvents(p.key))).then((all) => {
      // An engine without the call (BadMethod): this browser keeps its cutoff.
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
    // The Remove button a person is on keeps the focus across the redraw.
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

  // --- the Dante output blocks: the list under the matrix, the form at the "+", and one opened

  const DANTE_OUT = "Dante out";
  /** What the steps leave out: another tab, no sound, a computer that is gone. */
  const DANTE_HELP = "https://github.com/Anyway-Audio/anyway-route/wiki/Dante-lines";
  let danteShown = "";
  /** The row that is dragged, `{uid, to}`: the list is not drawn anew under it. */
  let dragged = null;

  /** Whether there is something of it to see: nothing for a person without Dante. */
  function danteAble(v) {
    const all = network.snapshots();
    return v.receives.length > 0 && all.some((p) => p.danteBlocks) && all.some((p) => p.danteBlocks?.blocks.length > 0 || p.devicesFound?.some(isDanteFound));
  }
  const danteOut = () => JSON.parse(view.core.danteOut(network.homeKey));
  const changeBlocks = (what, key, m, ...inputs) => act(what, network.changeBlocks(key, m, ...inputs));

  /** A button of these screens; `focus` tells it from the others when all is drawn again. */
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
    // Beside the matrix too: under it, the list was not looked for.
    ui.danteGo.hidden = !able;
    const plus = ui.matrix.querySelector("button.add");
    if (plus) {
      plus.disabled = mode === "locked";
      plus.title = plus.disabled ? LOCKED_WHY : "Add Dante output block";
    }
    // Under the list it is open without the "+" of the matrix too.
    if (mode === "locked" || !able || (!plus && adding && !ui.dante.contains(adding))) closeAdd();
    adding?.refresh();
    if (!able || !ui.dante.open || dragged) return;
    if (!needRest(queueDraw)) {
      text(ui.danteBody, restWords("view"));
      danteShown = "";
      return;
    }
    const p = danteOut();
    // Nothing of it is drawn again while it says the same: a list a person has open stays open.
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
    // Drawn again, what had the keyboard has it still.
    const had = ui.danteBody.contains(document.activeElement) ? document.activeElement.dataset.focus : "";
    ui.danteBody.replaceChildren(...parts);
    if (had) danteFocus(had);
  }

  function danteFocus(had) {
    const [kind, id] = had.split(" ");
    // At the end of the list its button is off: the other one of the row has it, else the name.
    const next = { up: `down ${id}`, down: `up ${id}` }[kind];
    const all = [...ui.danteBody.querySelectorAll("[data-focus]")].filter((x) => !x.disabled);
    const its = [had, next, `name ${id}`].map((f) => all.find((x) => x.dataset.focus === f)).find(Boolean);
    (its ?? ui.dante.querySelector("summary")).focus({ preventScroll: true });
  }

  /** The blocks in a new order: sent, or first asked. */
  function dropped(p, uids) {
    if (!uids) return;
    // The whole order is sent: one that another person made meanwhile is not written over unseen.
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
      // Measured each time: the page may scroll, or the matrix above grow, under the pointer.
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

  /** The engines that send, first to last, each with what can be done with it. */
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
        // One primary, one secondary: the one that had it has none.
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

  /** The form that adds a block: open at the matrix's "+", or under the list of blocks. */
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
    // What can be added changes while it is open: an engine that has just started looks at the network first.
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

  /** A block opened (the core's BlockView): what it is, and what to do in Dante Controller, once. */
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
    // Another device in a source's place: the source given again as it is.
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

  /** A field of an opened block, changed. */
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

  // --- a Dante output block's red crosspoint: why, and the delay that mends it, at the crosspoint. On a pointer that stays on it, on the keyboard's
  // focus, and Locked on a click as well.

  const TIP_MS = 300;
  /** The tip shown, `{box, b}` (its cell), or null; and the timers that open and close it. */
  let tip = null;
  let tipOpen = 0;
  let tipClose = 0;

  /** What a red crossing of a Dante output block says: the route, the block's UID, and the engine that shows it. */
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
    // The cell's own title would stand over it.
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
  // Locked, a click on it opens the trace, and says why here too.
  ui.matrix.addEventListener("click", (ev) => {
    const b = ev.target.closest("button.x");
    if (b && mode === "locked" && redLine(b)) showTip(b);
  });

  /** A question before something that interrupts audio; `yes` names the button that goes on. */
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
        // Drawn again meanwhile: the button that asked is another one now, or gone.
        if (from && !from.isConnected) danteFocus(from.dataset.focus);
        if (dialog.returnValue === "remove") go();
        else no();
      };
      dialog.showModal();
    } else if (window.confirm(question)) go();
    else no();
  }

  // --- a device opened (#device=...): the same grid and type as the page

  let shownDetail = "";

  /** A titled block of the page's grid, its body the nodes given. */
  function block(title, ...body) {
    const sec = el("section", "block");
    sec.append(el("h2", "", title));
    const b = el("div", "body");
    b.append(...body);
    sec.append(b);
    return sec;
  }

  /** A list of facts, `[{label, value, href?, node?, problem?}]`. */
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

  /** A table: `head` the column titles ("#" before one makes it a number), `rows` arrays of cells. */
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

  /** A text field that applies on Enter or when left; Escape puts back what the engine has. */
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

  /** Locked: every control that writes is held back, and says so. */
  const LOCKED_WHY = "Locked: unlock to edit";

  /** Every device known, as the core reads them (for the location's suggestions and question). */
  const peersJson = () => JSON.stringify(network.snapshots().map(peerSnapshot));

  /**
   * The Location field: the engine's location, or what is being typed; under it the locations
   * in use while it is typed (the core's locationSuggest), and the core's question when what was
   * typed is very nearly one of them.
   */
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

  /** The locations in use for what is typed in the Location field `t`; none drawn when none. */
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

  /** Up or Down (`by`) through the suggestions: the one at is marked, and Enter takes it. */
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
    // What an engine has from 0.1.0-beta.10 on.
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
      // Its pick: the input each of its channels carries, one select a channel.
      const pick = el("span", "picks-inline");
      x.inputs.forEach((input, i) => {
        const k = i + 1;
        const sel = el("select");
        sel.dataset.edit = "send-pick";
        sel.dataset.id = String(x.id);
        sel.dataset.k = String(k);
        sel.setAttribute("aria-label", `${x.name} channel ${k}`);
        if (input.missing) sel.append(new Option(`In ${input.index} (missing)`, String(input.index)));
        // Not for the only channel that has one: a send carries something.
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
        // Only while the send is open.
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
    // A new send, of channels picked from the inputs: its name, how many, and the first input
    // (the rest follow it; each is picked again above).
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

    // The second path (ST 2022-7): its address and Remove, or a field to give one.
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
    // The delay: the one chosen, or none and what it plays at now in grey.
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
    // A receive that plays another unit than it is known by: the engine's sentence and, where
    // it can be changed, the button that accepts it.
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

    // How many: a virtual sound card's set by an admin (0 to 64; a route on one taken away is
    // kept, missing); a hardware device's fixed. A channel's name: an admin's (SetPortName),
    // kept in the engine's patch.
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
      // One column a kind of channel (Jack, Apps), as the core groups them.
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
    // The mockups' order: the device, its inputs and outputs, then its sends and receives.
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

  /** The send whose description is open, "engine id", and the one pasted for an engine, kept across draws. */
  let sdpOf = "";
  let pasted = { key: "", text: "", why: "" };

  /** A description as text in a field of its own, never as part of the page; a button, and why it is refused. */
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

  /** The press of one of the buttons beside a description. */
  function sdpPress(b) {
    const key = openEngine();
    const field = b.parentElement.querySelector("textarea");
    if (b.dataset.focus === "sdp") {
      const its = `${key} ${b.dataset.id}`;
      sdpOf = sdpOf === its ? "" : its;
    } else if (b.dataset.focus === "sdp-copy") {
      // (navigator.clipboard is not there on a page of plain http.)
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

  /** What to do in Dante Controller, and a way to read more. */
  function danteGuide() {
    const guide = el("a", "help", "Help");
    return Object.assign(guide, { href: DANTE_HELP, target: "_blank", rel: "noopener" });
  }

  /** A Dante device to be received, in steps (view::dante_source): what is done, an engine reports. */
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

  /** The engines' answers about Dante devices, read while the page of one is open. */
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

  /** The device the address opens, drawn in place of the page; false when none is open. */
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
    // Nor is a button under a press: its click would be lost.
    if (!moved && down?.held && down.at.closest("#device :is(button, a, label, [type=checkbox])")) return;
    // A field being edited is not replaced under the person.
    const active = document.activeElement;
    if (moved && active && ui.device.contains(active)) active.blur();
    else if (active && ui.device.contains(active) && ((active.tagName === "INPUT" && active.type === "text") || active.tagName === "TEXTAREA")) return;
    let name = route.id;
    let parts;
    if (route.kind === "engine" && !needRest(queueDraw)) {
      // The device page is in the module's second part: loaded when one is first opened.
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
    // Each edit acts on the engine drawn, whatever the address says by the time it is made.
    ui.device.dataset.engine = key;
    if (focusKey) {
      const again = [...ui.device.querySelectorAll("[data-edit], [data-focus]")].find((x) => focusOf(x) === focusKey);
      if (again) again.focus();
    }
  }

  /** The device view's new send, as far as it is filled in (kept across draws). */
  let newSend = { name: "", channels: 2, from: 1 };

  /** The engine the device view was drawn for, or "". */
  const openEngine = () => ui.device.dataset.engine ?? "";

  function deviceEdit(t) {
    if (t.dataset.uid) return blockEdit(t);
    const key = openEngine();
    if (!key) return;
    const id = Number(t.dataset.id);
    // An engine's view is drawn only with the module's second part loaded (drawDevice).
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
        // Once a text: the change its leaving raises after a suggestion was taken is the same one.
        if (t.dataset.done) return;
        t.dataset.done = "1";
        closeSuggest(t);
        const typed = t.value;
        const text = JSON.parse(core.locationParse(typed)).text;
        if (text === d.location) {
          locEdit = null;
          return;
        }
        // Very nearly a location in use: asked first, and nothing is written until answered.
        const q = JSON.parse(core.locationQuestion(peersJson(), key, typed));
        if (q && q.ask) {
          locEdit = { key, typed, question: q };
          t.blur();
          draw();
          ui.device.querySelector("button[data-edit='loc-take']")?.focus();
          return;
        }
        locEdit = null;
        // Refused: leaving the field again tries again.
        const write = network.setLocation(key, text).catch((err) => {
          delete t.dataset.done;
          throw err;
        });
        act(`${d.name} location`, write, done);
        return;
      }
      case "send-name": {
        if (t.value === t.dataset.was) return;
        // A send's name is its stream's name, by which subscriptions find it.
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
        // Any new count changes the stream's format: receivers join it again.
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
        // The last channel without an input has no number to keep: the send gets shorter.
        if (!input && k === s?.inputs.length) {
          const go = () => act(`${s.name} channel ${k}`, network.pick(key, id, k, 0), done);
          const keepIt = () => {
            t.value = t.dataset.was;
            t.blur();
          };
          ask(`Drop channel ${k} of ${s.name}? What receives it goes silent.`, go, "Drop", keepIt);
          return;
        }
        // In Edit nothing changes the sound without a word, but what for sure nobody hears.
        const sure = s?.silent && network.notes().notOpened === 0;
        if (mode === "edit" && s && !sure) {
          const was = s.inputs[k - 1]?.index;
          pickAsked = input === was ? null : { key, who: engineId(network.peer(key)?.snapshot()), id, k, input, name: s.name, was };
          t.blur();
          draw();
          // After this key: an Enter that picked is no answer.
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
        // A second path joins the stream again (a fade); one in no set is made again.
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
    // Typed again: the question asked of the last text goes.
    if (locEdit && locEdit.question) {
      locEdit = null;
      t.parentElement.querySelector(".dup")?.remove();
      t.removeAttribute("aria-describedby");
    }
    suggestLocations(t);
  });
  /** The device page drawn anew, the focus on its Location field (drawing first: a focused field is not drawn over). */
  function focusLocation() {
    draw();
    ui.device.querySelector("input[data-edit='location']")?.focus();
  }

  ui.device.addEventListener("keydown", (ev) => {
    const t = ev.target;
    // Escape on the question: closed unanswered (Keep: nothing written), the page stays open.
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
        // Taken here, not left to the change its leaving raises (which a value set by a script may not).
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
    // Enter writes it (by the change its leaving raises), and that key is spent: a question it
    // opens (a send's new name) has its first button under the focus, which the same Enter would
    // press, and the name was put back unasked.
    if (ev.key === "Enter") {
      ev.preventDefault();
      t.blur();
    } else if (ev.key === "Escape") {
      t.value = t.dataset.was;
      t.blur();
    }
  });
  // A suggestion is taken without leaving the field first (which would write what was typed).
  ui.device.addEventListener("mousedown", (ev) => {
    if (ev.target.closest("ul.suggest")) ev.preventDefault();
  });
  /** The question about a send's input answered; the focus goes back to its select. */
  function answerPick(yes) {
    const q = pickAsked;
    pickAsked = null;
    const back = () => {
      draw();
      ui.device.querySelector(`select[data-edit="send-pick"][data-id="${q.id}"][data-k="${q.k}"]`)?.focus();
    };
    if (!yes) return back();
    // Planned in its turn: not on another device, nor over another's change meanwhile.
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
      // Answered: the focus goes back to the field asked about, once it is drawn anew.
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

  // --- drawing

  // The matrix of the device in focus (RouteView.focus), freed with the draw after.
  let lastFocused = null;
  let focus = kept("anyway-route-focus") ?? "";
  let focusSig = "";

  /** The select Show: All devices, then every device of the matrix in its order; the matrix drawn is the focused one. */
  function drawFocus(v) {
    // The devices and their order are the core's (view::fold::devices).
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

  // --- the signal tree (RouteView.tree): drawn as the core returns it

  /** What the tree keeps, in this browser: Problems only, and the device "From here" ("" when off). */
  let treeOptions = (() => {
    try {
      const v = JSON.parse(kept("anyway-route-tree") || "{}");
      return { problemsOnly: v.problemsOnly === true, fromHere: typeof v.fromHere === "string" ? v.fromHere : "" };
    } catch {
      return { problemsOnly: false, fromHere: "" };
    }
  })();
  // The device the select shows while "From here" is off.
  let treeDevice = treeOptions.fromHere;
  let treeSig = "";
  const keepTree = () => keep("anyway-route-tree", JSON.stringify(treeOptions));

  /** A step's state: the core's square and words ("after a problem" has no square). */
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
  /** A root: its device, then its send. One that is not found has no device, and its state says so. */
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

  /** The desktop tree's rows. */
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
          // Only a receive counts lost and late (as on the phone); a send's cells are blank, as on its root.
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

  /** The phone's list. */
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
      // Red only on the state of the first bad step; its counts and clock stay muted.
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
        // As the mockup: an open root sits flush; a folded one (or one nothing receives) has "▸".
        // A root says its state alone; its clock is on each receive's line. A root that folds is
        // its own fold button, the whole line: a tap folds it, and a tap on it folded opens it.
        const row = el("span", "row");
        const parts = line([...(r.place ? [pre(`${r.place} / `)] : []), ...rootName(r)], ` · ${r.count} ch`, r.step, r.square, false);
        if (r.branches.length || r.folded) {
          const b = el("button", "fold root-line");
          b.type = "button";
          b.dataset.fold = `t:${r.key}`;
          b.setAttribute("aria-expanded", r.folded ? "false" : "true");
          // Named by its device and its send, as two roots of one device differ.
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
      // Opened before the module's second part has come: what the trace says then, in its place.
      const td = el("td", "quiet", restWords("view"));
      const tr = el("tr");
      tr.append(td);
      ui.tree.replaceChildren(tr);
      [ui.tree.hidden, ui.ptree.hidden, treeSig] = [false, true, ""];
      return;
    }
    const devices = JSON.parse(v.core.devices());
    const keys = devices.map((d) => d.key);
    // A device that is gone: "From here" is off until it returns.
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
    // Where everything stands before this draw, and after it: what it moved is the draw's.
    look();
    drawIdentify(network.peer(network.homeKey));
    drawAll();
    look(true);
    drawnAt = performance.now();
  }

  /** The page's own device has been read once. */
  let homeSeen = false;
  /** Kept from draw to draw (ListCache). */
  let listCache = null;
  /** The engines whose newer lists the core is given, one between two frames; then a draw. */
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
    // The last draw's core view is freed: nothing holds it past its draw.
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
    // Nothing to press until the page's own device is read: it stands first, and its columns
    // would come in before the others. Not waited for when its link fails.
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
      // Where it stood when this draw began (draw's first look).
      const anchor = anchorNow(stood ? stood.grid : gridPlaces(ui.matrix, gridOf()));
      buildMatrix(view, columns, rowList);
      keepAnchor(anchor);
      shape = sig;
      if (at && (at.row || at.fold || at.add)) {
        const again = at.add ? ui.matrix.querySelector("button.add") : at.fold ? byData(document, "button.fold", { fold: at.fold }) : byData(document, "button.x", { row: at.row, col: at.col });
        // Not scrolled to: the matrix stays where it was, and what has the focus may be far off.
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
    // The engine came back (started again, updated perhaps): does it still serve this page?
    const live = link.state === "live";
    if (live && !homeWasLive) checkServed();
    homeWasLive = live;
    drawLink(view, link);
  }

  // --- the link sign: the connected device's name, a dot or a cross, and the details

  /** What only the page knows of each device's link (linkDevices). */
  const linkSeen = new Map();
  /** The connected device's name and device ID, as last read while its link was live. */
  let linkWas = { name: "", id: "" };
  /** Whether they were read on this connection. */
  let linkLive = false;

  function drawLink(v, link) {
    const names = new Map(v.receives.map((d) => [d.key, d.place ? `${d.place} / ${d.name}` : d.name]));
    // Just stopped or asleep: the sign keeps what it last said, and says that it checks.
    const checking = network.checking && linkSum !== null;
    const sum = checking ? linkSum : linkSummary([...linkDevices(network.snapshots(), network.homeKey, names, linkSeen, Date.now(), network.attention.listened), ...network.goneDevices()]);
    // A name is text, as the device chose it: never markup.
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
    // Another engine answers at the page's address (a name handed on), whatever it is called:
    // said once, when this connection's device ID is read. An engine that has none is told by
    // its name.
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

  // --- is there a newer version, and the order of updating (docs/service.md; the words are the core's)

  const VERSIONS_MS = 60_000;
  /** What each engine says, by key, and when all were last asked. */
  const versionsOf = new Map();
  let versionsAt = -Infinity;
  /** The switch as a person just pressed it, until the engine has said what became of it. */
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
    // What another computer says cannot hold the two characters that part it from the next one's.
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
      // The engine looks at its switch twice a second.
      await new Promise((r) => setTimeout(r, 1200));
      await readVersions();
      if (!versionsOf.get(home.key)?.startsWith(on ? "look=on" : "look=off")) throw new Error("the engine is pinned");
    });
    act(`${updates.label}: ${on ? "on" : "off"}`, pressed, () => (lookPressed = null));
  });
  // The language: this browser's own, whatever the lock says. What waits for TAKE is kept over the reload.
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
  /** Which computer first, and what to type there. */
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
  /** The details as last built, and when: built again only when something in them changed. */
  let linkSig = "";
  let linkBuiltAt = -Infinity;
  let linkKeys = "";
  function drawLinkPanel(sum) {
    const sig = JSON.stringify([sum.count, sum.devices, updates?.steps]);
    const keys = JSON.stringify(sum.devices.map((d) => [d.name, d.gone]));
    if (sig === linkSig && ui.linkPanel.childElementCount) return;
    // Another line, not only another word in one: what stood under the pointer may be another now.
    if (keys !== linkKeys) linkBuiltAt = performance.now();
    linkKeys = keys;
    linkSig = sig;
    const list = el("ul");
    for (const d of sum.devices) {
      const li = el("li");
      li.dataset.state = d.state;
      li.title = d.text;
      // The name gives way, never its state.
      li.append(el("bdi", "", d.name), el("span", "", ` \u00b7 ${d.said}${d.connected ? " \u00b7 connected" : ""}`));
      if (d.gone) li.append(removeButton(sum.remove, `${sum.remove}: ${d.name}`, d.gone));
      list.append(li);
    }
    const head = el("p", "", sum.count);
    if (sum.removeAll) head.append(removeButton(sum.removeAll, sum.removeAll, null));
    ui.linkPanel.replaceChildren(head, list, ...(updates?.steps.length ? [updateOrder(updates)] : []));
  }
  /** Takes a device that is gone off the list, or all of them; the words are the core's. */
  function removeButton(words, label, id) {
    const b = el("button", "text", words);
    b.type = "button";
    b.setAttribute("aria-label", label);
    b.addEventListener("click", (ev) => {
      // A line that came or went a moment ago has moved the others under the pointer.
      if (ev.detail !== 0 && performance.now() - linkBuiltAt < PRESS_SETTLE_MS) return say(MOVED_PAGE);
      network.forget(id);
      // The button goes with its line.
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
  // A press outside closes it and does nothing else: what lies under takes no press.
  let linkSwallow = false;
  document.addEventListener(
    "pointerdown",
    (ev) => {
      linkSwallow = false;
      if (ui.linkPanel.hidden || ui.linkPanel.contains(ev.target) || ui.linkSign.contains(ev.target) || ui.behindShow.contains(ev.target) || ui.newerShow.contains(ev.target)) return;
      // The second press of a double one on Show, which has scrolled away, closes nothing.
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
      // A press that became a drag has no click: a key's click after it is no part of it.
      const swallow = linkSwallow && ev.detail !== 0;
      linkSwallow = false;
      if (!swallow) return;
      ev.preventDefault();
      ev.stopPropagation();
    },
    true,
  );

  // What the engine says it serves (/version.json: its version and the ID of its page): read
  // when the page loads, and again each time the engine that served it comes back. A page
  // whose own ID (PAGE_ID) is another is said, with a button (staleNote), at the first answer
  // already: a page loaded while the engine was being updated may be the old one. A page with
  // no ID (not built by scripts/page.sh) goes by the first answer instead. An engine or a host
  // that serves no such file is not checked.
  let served = null;
  let homeWasLive = false;
  let partsAreStale = false;
  /** The page's files are of two builds (PARTS_NOTE): said until the page is reloaded. */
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
  // "last heard" and the retry countdown age even when nothing is raised.
  setInterval(() => queueDraw(), 5000);

  import("./anyway_control_web.js")
    .then(async (glue) => {
      // This file, the glue and the module's first part are of one build, or nothing is
      // started: the glue is checked before the module is fetched, and the module is compiled
      // and its exports read before it is instantiated, so nothing of another build ever runs.
      const firstPart = glueFault(PAGE_ID, glue) === "" ? await WebAssembly.compileStreaming(fetch("anyway_control_web_bg.wasm")) : null;
      if (firstPart === null || pairFault(PAGE_ID, WebAssembly.Module.exports(firstPart).map((e) => e.name)) !== "") {
        partsStale();
        ui.link.dataset.state = "closed";
        text(ui.linkText, "Closed");
        say(PARTS_NOTE);
        return;
      }
      const first = await glue.default({ module_or_path: firstPart });
      // The module's second part, instantiated against the first's exports when a screen that
      // needs it is first opened (needRest), and only when it is of the same build: checked
      // before it is linked, and its imports are named by the build besides.
      useCore(glue, async () => {
        const part = await inTime(REST_FETCH_MS, async (signal) => {
          const r = await fetch("anyway_control_web_rest.wasm", { signal });
          if (!r.ok) throw new Error(`HTTP ${r.status}`);
          return WebAssembly.compileStreaming(r);
        });
        const fault = pairFault(PAGE_ID, Object.keys(first), WebAssembly.Module.imports(part));
        // Said above the tabs at once, whatever view is open; the view asked for says it too.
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
      // The language first, so that nothing is seen in English before; if it takes long, English until then.
      if (tongue !== "en") await Promise.race([speak(glue).then(queueDraw, () => (tongue = "en")), new Promise((r) => setTimeout(r, 5000))]);
      let edits = "";
      try {
        edits = sessionStorage.getItem("anyway-route-edits") ?? "";
      } catch {
        // none kept
      }
      lock = new glue.Lock(edits, clockNow());
      // A take that failed, not seen before the reload, is first in it: the list opens again.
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
