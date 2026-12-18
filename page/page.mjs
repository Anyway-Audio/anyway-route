// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The routing page: one module. Sources (streams on the network, and the
// engines' own sends) on the left, players (Anyway Route engines) on the
// right, a wire from a source to each player it feeds.
//
// Three parts:
// - pure functions, exported, with no DOM and no engine: reading the
//   extension's answers (docs/aes70.md, "Anyway Route: the extension"), the
//   view built from what the engines say, and the calls a connection makes.
//   page/tests/view.test.mjs tests them under Node;
// - `Peer` and `Network`: one anyway-control-web engine (a live mirror) per
//   Anyway Route engine, each over its own WebSocket; no DOM, so a script can
//   drive them too;
// - `start()`, the browser part: it draws and takes taps, clicks, drags and
//   keys. It runs only when there is a `document`.
//
// Strings from the network (names, addresses, reasons) are untrusted: they
// go into the page only as text (textContent, setAttribute), never as markup.

/** The model an Anyway Route engine's device manager reads. */
export const ROUTE_MODEL = "Anyway Route engine";

/** The extension's role in the root block, and the transport object's. */
export const EXTENSION_ROLE = "Anyway Route";
export const STREAMS_ROLE = "Streams";

/** How often the clock is read again: its offset and jitter are not raised. */
export const CLOCK_POLL_MS = 2000;

/** Engines opened at most (GetEngines lists at most 256 devices). */
export const MAX_PEERS = 64;

// ---------------------------------------------------------------------
// Reading OCP.1 values (big-endian; a string is a 16-bit count of
// characters, then their UTF-8 bytes; a list a 16-bit count, then items).

/** A reader over the bytes of an answer or an event. */
export class Reader {
  constructor(bytes, at = 0) {
    const u8 = bytes instanceof Uint8Array ? bytes : Uint8Array.from(bytes ?? []);
    this.bytes = u8;
    this.view = new DataView(u8.buffer, u8.byteOffset, u8.byteLength);
    this.at = at;
  }
  need(n) {
    if (this.at + n > this.bytes.length) throw new Error("the answer ends early");
  }
  u8() {
    this.need(1);
    return this.view.getUint8(this.at++);
  }
  bool() {
    return this.u8() !== 0;
  }
  u16() {
    this.need(2);
    const v = this.view.getUint16(this.at);
    this.at += 2;
    return v;
  }
  u32() {
    this.need(4);
    const v = this.view.getUint32(this.at);
    this.at += 4;
    return v;
  }
  /** A u64 as a number when it is exact (up to 2^53 - 1), else as decimal text. */
  u64() {
    this.need(8);
    const v = this.view.getBigUint64(this.at);
    this.at += 8;
    return v <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(v) : v.toString();
  }
  /** A u64 always as decimal text (an identifier, never added up). */
  u64Text() {
    this.need(8);
    const v = this.view.getBigUint64(this.at);
    this.at += 8;
    return v.toString();
  }
  i64() {
    this.need(8);
    const v = this.view.getBigInt64(this.at);
    this.at += 8;
    const max = BigInt(Number.MAX_SAFE_INTEGER);
    return v > max ? Number.MAX_SAFE_INTEGER : v < -max ? -Number.MAX_SAFE_INTEGER : Number(v);
  }
  f32() {
    this.need(4);
    const v = this.view.getFloat32(this.at);
    this.at += 4;
    return v;
  }
  /** A string: `count` characters (code points), read one UTF-8 sequence at a time. */
  string() {
    const count = this.u16();
    const start = this.at;
    for (let i = 0; i < count; i++) {
      this.need(1);
      const b = this.bytes[this.at];
      const len = b < 0x80 ? 1 : b < 0xc0 ? 0 : b < 0xe0 ? 2 : b < 0xf0 ? 3 : b < 0xf8 ? 4 : 0;
      if (len === 0) throw new Error("the answer holds a string that is not UTF-8");
      this.need(len);
      this.at += len;
    }
    return new TextDecoder("utf-8", { fatal: true }).decode(this.bytes.subarray(start, this.at));
  }
  list(item) {
    const n = this.u16();
    const out = [];
    for (let i = 0; i < n; i++) out.push(item(this));
    return out;
  }
}

/** One subscription's state (GetStates, property 3.1). */
export function readState(r) {
  return {
    id: r.u32(),
    fine: r.u8(),
    flags: r.u16(),
    name: r.string(),
    identity: r.string(),
    lastHeard: r.u64(),
    delay: r.f32(),
  };
}

/** One send's state (GetSendStates, property 3.2). */
export function readSendState(r) {
  return {
    id: r.u32(),
    fine: r.u8(),
    flags: r.u16(),
    name: r.string(),
    uid: r.string(),
    destination: r.string(),
    sent: r.u64(),
  };
}

/** One stream seen (GetStreamsSeen, property 3.5). */
export function readStreamSeen(r) {
  return {
    name: r.string(),
    origin: r.string(),
    sessionId: r.u64Text(),
    host: r.string(),
    destination: r.string(),
    channels: r.u16(),
    encoding: r.string(),
    sampleRate: r.u32(),
    packetTime: r.u32(),
    own: r.bool(),
  };
}

/** One engine found (GetEngines, property 3.6). */
export function readEngineFound(r) {
  return { name: r.string(), wsUrl: r.string(), address: r.string() };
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

/** A clock state (GetClock, property 3.8). */
export function readClock(r) {
  return {
    domain: r.u8(),
    role: r.u8(),
    locked: r.bool(),
    known: r.u16(),
    leader: { identity: r.string(), priority1: r.u8(), clockClass: r.u8(), accuracy: r.u8(), variance: r.u16() },
    own: {
      identity: r.string(),
      priority1: r.u8(),
      priority2: r.u8(),
      clockClass: r.u8(),
      accuracy: r.u8(),
      variance: r.u16(),
    },
    offsetNs: r.i64(),
    jitterNs: r.i64(),
    steadiness: r.u16(),
    timestamping: r.u8(),
  };
}

/** The extension's members this page reads: method index, property ID, reader. */
export const EXTENSION = Object.freeze({
  states: { method: 1, property: "3.1", read: (r) => r.list(readState) },
  sendStates: { method: 3, property: "3.2", read: (r) => r.list(readSendState) },
  streamsSeen: { method: 7, property: "3.5", read: (r) => r.list(readStreamSeen) },
  engines: { method: 8, property: "3.6", read: (r) => r.list(readEngineFound) },
  webUrl: { method: 9, property: "3.7", read: (r) => r.string() },
  clock: { method: 10, property: "3.8", read: readClock },
});

/** An answer's bytes (one output) read by `read`. */
export function decodeAnswer(bytes, read) {
  const r = new Reader(bytes);
  return read(r);
}

/**
 * A PropertyChanged notification's data from the extension (which the
 * controller library cannot decode: the class is Anyway Route's): the
 * property's ID and, for one this page reads, its new value as `key`
 * (a key of EXTENSION) and `value`. Null for any other property.
 */
export function decodePropertyChanged(data) {
  const r = new Reader(data);
  const id = `${r.u16()}.${r.u16()}`;
  for (const [key, m] of Object.entries(EXTENSION)) {
    if (m.property === id) return { id, key, value: m.read(r) };
  }
  return { id, key: null, value: null };
}

// ---------------------------------------------------------------------
// Adaptation data (docs/aes70.md, "Adaptation data").

const ENCODER = new TextEncoder();

/** A subscription's adaptation data for the stream named `name`, as bytes. */
export function streamAdaptation(name) {
  return Array.from(ENCODER.encode(`anyway-route-stream 1\nname: ${name}\n`));
}

/** What an endpoint's adaptation data names: `{kind, name, identity}`, or null. */
export function parseAdaptation(bytes) {
  let text;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(bytes ?? []));
  } catch {
    return null;
  }
  const lines = text.split(/\r?\n/);
  const head = lines[0];
  const kind =
    head === "anyway-route-stream 1" || head === "cielo-stream 1"
      ? "stream"
      : head === "anyway-route-send 1" || head === "cielo-send 1"
        ? "send"
        : null;
  if (!kind) return null;
  const out = { kind, name: "", identity: "", destination: "" };
  let at = 1;
  for (; at < lines.length; at++) {
    const line = lines[at];
    if (line === "") break;
    if (line.startsWith("name: ")) out.name = line.slice(6);
    else if (line.startsWith("identity: ")) out.identity = line.slice(10);
  }
  out.destination = sdpDestination(lines.slice(at + 1));
  return out;
}

/**
 * Where a description's first audio stream goes, `a.b.c.d:port`, from its
 * c= line (the media's own, else the session's) and its m= port; "" when
 * it does not say.
 */
function sdpDestination(lines) {
  let session = "";
  let media = "";
  let port = "";
  for (const line of lines) {
    const c = /^c=IN IP4 ([0-9.]+)/.exec(line);
    if (c) {
      if (port) media = media || c[1];
      else session = c[1];
      continue;
    }
    const m = /^m=audio ([0-9]+)/.exec(line);
    if (m) {
      if (port) break;
      port = m[1];
    }
  }
  const group = media || session;
  return group && port ? `${group}:${port}` : "";
}

// ---------------------------------------------------------------------
// Words.

/** A subscription's fine state as the page says it: [is it playing, the words]. */
export const FINE_WORDS = Object.freeze({
  0: "turned off",
  1: "the stream is not seen on the network",
  2: "the stream is found, not playing yet",
  3: "playing",
  4: "two sources on the network carry its name",
  5: "its format cannot be played here",
  6: "this computer has no sound device",
  7: "no outputs are given to it",
});

/** A send's fine state, in words. */
export const SEND_WORDS = Object.freeze({
  0: "turned off",
  1: "sending",
  2: "opening",
  3: "needs a wired network",
  4: "no network",
  5: "no PTP clock",
  6: "no input device",
  7: "an input picked is beyond the device's",
  8: "failed, trying again",
  9: "a format it cannot send",
  10: "another device announces its address",
  11: "another device announces its name",
});

/** An endpoint's standard state, for an engine whose extension did not answer. */
const ENDPOINT_WORDS = Object.freeze({
  1: "turned off",
  2: "looking for the stream, or no sound device",
  3: "the stream is found, not playing yet",
});

/** Nanoseconds as text: ns, µs or ms; a sign when `signed`. */
export function formatNs(ns, signed = false) {
  if (typeof ns !== "number" || !Number.isFinite(ns)) return "unknown";
  const sign = signed ? (ns > 0 ? "+" : ns < 0 ? "−" : "") : ns < 0 ? "−" : "";
  const a = Math.abs(ns);
  if (a < 1000) return `${sign}${a} ns`;
  if (a < 1e6) return `${sign}${(a / 1e3).toFixed(1)} µs`;
  if (a < 1e9) return `${sign}${(a / 1e6).toFixed(1)} ms`;
  return `${sign}${(a / 1e9).toFixed(2)} s`;
}

const hex = (n, width) => `0x${n.toString(16).toUpperCase().padStart(width, "0")}`;

/** A time in milliseconds since 1970 as the time of day, or "never". */
export function formatHeard(ms) {
  if (typeof ms !== "number" || ms <= 0) return "never";
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

/**
 * A computer's clock, as rows of words: `[{label, value}]`. A field the
 * engine does not know (its Known bit clear) says "unknown"; so does every
 * field of an engine the page cannot reach (`clock` null).
 */
export function clockRows(clock, reachable = true) {
  const U = "unknown";
  if (!clock || !reachable) {
    const why = reachable ? "unknown (not read yet)" : "unknown (not reachable)";
    return [
      { label: "Clock", value: why },
      { label: "Follows", value: U },
      { label: "Offset", value: U },
      { label: "Jitter", value: U },
      { label: "Steadiness", value: U },
      { label: "Timestamping", value: U },
    ];
  }
  const has = (bit) => (clock.known & bit) !== 0;
  const role =
    clock.role === 1
      ? "leading (the grandmaster)"
      : clock.role === 2
        ? clock.locked
          ? "following, locked"
          : "following, not locked yet"
        : clock.role === 3
          ? "alone: free-running, no other clock heard"
          : "no PTP clock";
  let follows;
  if (clock.role === 1) follows = "nobody: it leads";
  else if (clock.role === 2) {
    follows = has(KNOWN.leaderIdentity) ? clock.leader.identity : U;
    if (has(KNOWN.leaderQuality)) {
      const l = clock.leader;
      follows += ` (priority1 ${l.priority1}, class ${l.clockClass}, accuracy ${hex(l.accuracy, 2)})`;
    }
  } else if (clock.role === 3) follows = "nobody";
  else follows = U;
  return [
    { label: "Clock", value: `${role}, domain ${clock.domain}` },
    { label: "Follows", value: follows },
    { label: "Offset", value: has(KNOWN.offset) ? formatNs(clock.offsetNs, true) : U },
    { label: "Jitter", value: has(KNOWN.jitter) ? formatNs(clock.jitterNs) : U },
    { label: "Steadiness", value: has(KNOWN.steadiness) ? `${hex(clock.steadiness, 4)} (offsetScaledLogVariance)` : U },
    {
      label: "Timestamping",
      value: has(KNOWN.timestamping)
        ? clock.timestamping === 2
          ? "hardware"
          : clock.timestamping === 1
            ? "software"
            : U
        : U,
    },
  ];
}

// ---------------------------------------------------------------------
// The view: what is drawn, from what the engines say.

/** The two outputs a player plays on: output ports 1 and 2. */
export const STEREO = Object.freeze([1, 2]);

const isOutput = (port) => port && port.Direction === 2;

/** The channel map a connection gives: stream channel 1 to output 1, 2 to 2. */
export function stereoMap() {
  return STEREO.map((ch) => [ch, { Direction: 2, Index: ch }]);
}

/** Whether a map is exactly the stereo map. */
function isStereoMap(map) {
  if (!Array.isArray(map) || map.length !== 2) return false;
  const want = new Set(["1:1", "2:2"]);
  for (const [ch, port] of map) {
    if (!isOutput(port) || !want.delete(`${ch}:${port.Index}`)) return false;
  }
  return want.size === 0;
}

/**
 * A player's subscriptions on its stereo outputs: every input endpoint whose
 * map gives a stream channel to output 1 or 2, with its stream's name (the
 * extension's state, else its adaptation data), its state and whether it
 * is turned on. Second paths (a redundant set's later endpoints) are left
 * out: they are the same subscription.
 */
export function stereoSubscriptions(peer) {
  const eps = Array.isArray(peer.endpoints) ? peer.endpoints : [];
  const states = new Map((peer.states ?? []).map((s) => [s.id, s]));
  const statuses = new Map(Array.isArray(peer.statuses) ? peer.statuses : []);
  const firstOfSet = new Map();
  for (const e of eps) {
    if (e.Direction !== 1 || !e.RedundantSetID) continue;
    const at = firstOfSet.get(e.RedundantSetID);
    if (at === undefined || e.IDInternal < at) firstOfSet.set(e.RedundantSetID, e.IDInternal);
  }
  const out = [];
  for (const e of eps) {
    if (e.Direction !== 1) continue;
    if (e.RedundantSetID && firstOfSet.get(e.RedundantSetID) !== e.IDInternal) continue;
    const map = Array.isArray(e.ChannelMap) ? e.ChannelMap : [];
    if (!map.some(([, port]) => isOutput(port) && STEREO.includes(port.Index))) continue;
    const state = states.get(e.IDInternal) ?? null;
    const status = statuses.get(e.IDInternal) ?? null;
    const ad = parseAdaptation(e.AdaptationData);
    const name = state && state.name ? state.name : ad ? ad.name : "";
    const destination = ad ? ad.destination : "";
    const on = state ? state.fine !== 0 : status ? status.State !== 1 : true;
    out.push({
      id: e.IDInternal,
      name,
      destination,
      map,
      stereo: isStereoMap(map),
      redundant: Boolean(e.RedundantSetID),
      state,
      status,
      on,
    });
  }
  out.sort((a, b) => a.id - b.id);
  return out;
}

/** A player's output ports 1 and 2, by name, or null when it lacks one. */
export function stereoOutputs(peer) {
  const ports = Array.isArray(peer.ports) ? peer.ports : [];
  const names = STEREO.map((i) => {
    const p = ports.find((q) => q && isOutput(q.ID) && q.ID.Index === i);
    return p ? p.Role || `Out ${i}` : null;
  });
  return names.every((n) => n !== null) ? names : null;
}

/**
 * What a player says, from one of its subscriptions (or none): `{kind,
 * words, reason}`. `kind` is "playing", "nosound" (connected, no sound
 * arriving), "silent" (nothing connected) or "unknown" (the page cannot
 * tell: never drawn as connected). Only the engine's word "receiving" (fine
 * state 3), or the standard state Running where the extension did not
 * answer, is "playing".
 */
export function playerStatus(sub, reachable) {
  if (!reachable) {
    return { kind: "unknown", words: "State unknown", reason: "the page cannot reach this engine now" };
  }
  if (!sub) return { kind: "silent", words: "Silent", reason: "nothing connected" };
  if (sub.state) {
    const s = sub.state;
    if (s.fine === 3) return { kind: "playing", words: "Playing", reason: sub.name };
    if (s.fine === 0) return { kind: "silent", words: "Silent", reason: "its subscription is turned off" };
    let reason = FINE_WORDS[s.fine] ?? `state ${s.fine}`;
    if (s.fine === 1 && s.lastHeard > 0) reason += `; last heard ${formatHeard(s.lastHeard)}`;
    return { kind: "nosound", words: "No sound arriving", reason };
  }
  if (sub.status) {
    const st = sub.status.State;
    if (st === 4) return { kind: "playing", words: "Playing", reason: sub.name };
    if (st === 1) return { kind: "silent", words: "Silent", reason: "its subscription is turned off" };
    if (st === 5) {
      const why =
        sub.status.ErrorCode === 1
          ? FINE_WORDS[4]
          : sub.status.ErrorCode === 2
            ? FINE_WORDS[5]
            : `error ${sub.status.ErrorCode}`;
      return { kind: "nosound", words: "No sound arriving", reason: why };
    }
    return { kind: "nosound", words: "No sound arriving", reason: ENDPOINT_WORDS[st] ?? "its state is not known" };
  }
  return { kind: "unknown", words: "State unknown", reason: "its state has not been read yet" };
}

/** The order of a player's statuses, worst first, for a player with two subscriptions. */
const WORST = ["unknown", "nosound", "silent", "playing"];

/** The key of a source: its stream name and destination. */
export function sourceKey(name, destination) {
  return `${name}\u0000${destination}`;
}

/**
 * The view, from the peers (each an engine as the page knows it: `{key,
 * url, served, reachable, identity, isEngine, ports, endpoints, statuses,
 * states, sendStates, streamsSeen, clock, pending, error}`):
 *
 * - `sources`: every stream any engine sees announced, and every engine's
 *   send (a send and the stream it announces are one source, by name and
 *   destination), and a stream a player is connected to that no engine sees
 *   (`missing`), sorted by name;
 * - `players`: every peer that is an Anyway Route engine, with its status;
 * - `wires`: one per player and source it plays, of the player's status
 *   `kind`: a player that is not playing has no "playing" wire;
 * - `clocks`: each engine's clock rows;
 * - `others`: AES70 devices found that are not Anyway Route engines.
 */
export function buildView(peers) {
  const list = Array.isArray(peers) ? peers : [];
  const engines = list.filter((p) => p.isEngine === true);
  const sources = new Map();
  const source = (name, destination) => {
    const key = sourceKey(name, destination);
    let s = sources.get(key);
    if (!s) {
      s = {
        key,
        name,
        destination,
        channels: null,
        encoding: "",
        sampleRate: 0,
        hosts: [],
        sendOf: null,
        sendWords: "",
        sending: null,
        missing: false,
        stereo: true,
        feeds: 0,
      };
      sources.set(key, s);
    }
    return s;
  };
  for (const p of engines) {
    for (const st of p.streamsSeen ?? []) {
      const s = source(st.name, st.destination);
      if (s.channels === null) {
        s.channels = st.channels;
        s.encoding = st.encoding;
        s.sampleRate = st.sampleRate;
      }
      if (st.host && !s.hosts.includes(st.host)) s.hosts.push(st.host);
    }
  }
  for (const p of engines) {
    const eps = Array.isArray(p.endpoints) ? p.endpoints : [];
    for (const send of p.sendStates ?? []) {
      const s = source(send.name, send.destination);
      s.sendOf = engineName(p);
      s.sendWords = SEND_WORDS[send.fine] ?? `state ${send.fine}`;
      s.sending = send.fine === 1;
      if (s.channels === null) {
        const ep = eps.find((e) => e.IDInternal === send.id);
        if (ep && Array.isArray(ep.ChannelMap)) s.channels = ep.ChannelMap.length;
      }
    }
  }
  const players = [];
  const wires = [];
  for (const p of engines) {
    const outputs = stereoOutputs(p);
    const subs = stereoSubscriptions(p).filter((s) => s.on);
    const statuses = subs.map((s) => ({ sub: s, status: playerStatus(s, p.reachable) }));
    let status;
    if (!p.reachable) status = playerStatus(null, false);
    else if (p.endpoints == null) status = { kind: "unknown", words: "State unknown", reason: "reading this engine" };
    else if (!outputs && p.ports) status = { kind: "silent", words: "Cannot play stereo", reason: "it has fewer than two outputs" };
    else if (statuses.length === 0) status = playerStatus(null, true);
    else {
      const worst = [...statuses].sort((a, b) => WORST.indexOf(a.status.kind) - WORST.indexOf(b.status.kind));
      status = worst[0].status;
    }
    const plays = [...new Set(subs.map((s) => s.name))];
    if (status.kind === "playing" && plays.length) status = { ...status, reason: plays.join(", ") };
    const player = {
      key: p.key,
      name: engineName(p),
      outputs: outputs ? outputs.join(" + ") : "",
      canPlay: Boolean(outputs) && p.reachable,
      status,
      plays,
      subscriptions: subs.map((s) => s.id),
      pending: p.pending ?? "",
      error: p.error ?? "",
      served: Boolean(p.served),
    };
    players.push(player);
    for (const { sub, status: st } of statuses) {
      let matched = [...sources.values()].filter((s) => s.name === sub.name && !s.missing);
      // Of two sources of one name, the one its stored description names (the engine keeps
      // the description of what it hears).
      if (matched.length > 1 && sub.destination) {
        const exact = matched.filter((s) => s.destination === sub.destination);
        if (exact.length) matched = exact;
      }
      if (matched.length === 0) {
        const s = source(sub.name, "");
        s.missing = true;
        matched = [s];
      }
      for (const s of matched) {
        s.feeds += 1;
        wires.push({ from: s.key, to: p.key, kind: p.reachable ? st.kind : "unknown", subscription: sub.id, name: sub.name });
      }
    }
  }
  const named = new Map();
  for (const s of sources.values()) if (!s.missing) named.set(s.name, (named.get(s.name) ?? 0) + 1);
  for (const s of sources.values()) {
    s.stereo = s.channels === null || s.channels >= 2;
    s.shared = !s.missing && named.get(s.name) > 1;
    s.detail = sourceDetail(s);
  }
  const sorted = [...sources.values()].sort(
    (a, b) => a.name.localeCompare(b.name) || a.destination.localeCompare(b.destination),
  );
  players.sort((a, b) => Number(b.served) - Number(a.served) || a.name.localeCompare(b.name));
  const clocks = engines.map((p) => ({ key: p.key, name: engineName(p), rows: clockRows(p.clock, p.reachable) }));
  clocks.sort((a, b) => a.name.localeCompare(b.name));
  const others = list
    .filter((p) => p.isEngine === false)
    .map((p) => ({ key: p.key, name: (p.identity && (p.identity.name || p.identity.model)) || p.key }));
  return { sources: sorted, players, wires, clocks, others };
}

function engineName(p) {
  return (p.identity && p.identity.name) || p.foundName || p.key;
}

/** A source's line under its name. */
function sourceDetail(s) {
  if (s.missing) return "not seen on the network";
  const parts = [];
  if (s.sendOf) parts.push(`${s.sendOf}'s inputs, ${s.sendWords}`);
  if (s.channels !== null) {
    let fmt = `${s.channels} ch`;
    if (s.encoding) fmt += ` ${s.encoding}`;
    if (s.sampleRate) fmt += ` ${s.sampleRate / 1000} kHz`;
    parts.push(fmt);
  }
  if (!s.sendOf && s.hosts.length) parts.push(`from ${s.hosts.join(", ")}`);
  if (!s.stereo) parts.push("mono: not playable in this version");
  // A subscription names a stream by its name alone: of two, the engine picks.
  if (s.shared) parts.push("another source has this name: a player picks either");
  return parts.join(" · ");
}

// ---------------------------------------------------------------------
// What a connection does, as AES70 calls on the player's transport object.

/** A new subscription to `name` on the stereo outputs, turned on. */
export function newSubscription(name) {
  return {
    IDInternal: 0,
    IDExternal: [],
    Direction: 1,
    UserLabel: "",
    NetworkAssignmentIDs: [],
    StreamModeCapabilityIDs: [],
    ClockONo: 0,
    ChannelMapDynamic: true,
    ChannelMap: stereoMap(),
    AlignmentLevel: 0,
    CurrentStreamMode: { FrameFormat: 0, EncodingType: "", SamplingRate: 0, ChannelCount: 0, PacketTime: 0 },
    SecurityType: 0,
    StreamCastMode: 0,
    AdaptationData: streamAdaptation(name),
    RedundantSetID: 0,
  };
}

/** Why a stream name cannot be given to an engine, or "". */
export function nameProblem(name) {
  if (typeof name !== "string" || name.trim() === "") return "the source has no name";
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f]/.test(name)) return "the source's name holds a control character";
  if (Array.from(name).length > 255) return "the source's name is longer than 255 characters";
  return "";
}

/**
 * The calls that make a player play the stream `name` on its outputs 1 and
 * 2, replacing what it played there: `{ops: [{method, args}]}` or
 * `{error}`. One subscription there (with one path) is pointed at the new
 * stream, given the stereo map if it has another, and turned on; with none,
 * one is added; with more, or one of two paths, they are removed and one is
 * added.
 */
export function connectPlan(peer, name) {
  const problem = nameProblem(name);
  if (problem) return { error: problem };
  if (!stereoOutputs(peer)) return { error: "this player has fewer than two outputs" };
  const subs = stereoSubscriptions(peer);
  const ops = [];
  if (subs.length === 1 && !subs[0].redundant) {
    const s = subs[0];
    if (s.name !== name) ops.push({ method: "SetEndpointAdaptationData", args: [s.id, streamAdaptation(name)] });
    if (!s.stereo) ops.push({ method: "SetEndpointChannelMap", args: [s.id, stereoMap()] });
    // Turned on whatever it was: enabling one that is on changes nothing.
    ops.push({ method: "ApplyEndpointCommand", args: [s.id, "Start"] });
    return { ops };
  }
  for (const s of subs) ops.push({ method: "DeleteEndpoint", args: [s.id] });
  ops.push({ method: "AddEndpoint", args: [newSubscription(name), "Running"] });
  return { ops };
}

/** The calls that stop a player playing `name`: its subscriptions to it removed. */
export function disconnectPlan(peer, name) {
  const subs = stereoSubscriptions(peer).filter((s) => s.name === name);
  if (subs.length === 0) return { error: "it does not play that source" };
  return { ops: subs.map((s) => ({ method: "DeleteEndpoint", args: [s.id] })) };
}

/**
 * The engines named in the page's address besides those found by DNS-SD
 * (`?engine=ws://host:port/`, repeatable): for a network where multicast DNS
 * does not reach. Only `ws:` URLs, at most MAX_PEERS.
 */
export function extraEngines(search) {
  const out = [];
  let params;
  try {
    params = new URLSearchParams(search ?? "");
  } catch {
    return out;
  }
  for (const v of params.getAll("engine")) {
    try {
      const u = new URL(v);
      if (u.protocol !== "ws:" || u.username || u.password) continue;
      const text = u.toString();
      if (!out.includes(text)) out.push(text);
    } catch {
      // not a URL: left out
    }
    if (out.length >= MAX_PEERS) break;
  }
  return out;
}

/** A WebSocket URL in one spelling, to tell two names of one engine apart from two engines. */
export function normalUrl(url) {
  try {
    return new URL(url).toString();
  } catch {
    return String(url);
  }
}

/** A refused call's error as a short sentence. */
export function refusalText(error) {
  const text = String(error ?? "").slice(0, 200);
  const words = {
    ParameterOutOfRange: "the engine refused it (out of range)",
    ParameterError: "the engine refused it (a bad name or value)",
    BufferOverflow: "the engine has no room for another subscription",
    DeviceError: "the engine could not save its patch",
    NotImplemented: "the engine does not do that",
    Locked: "another controller has locked it",
    Timeout: "the engine did not answer in time",
  };
  const m = /answered ([A-Za-z]+)/.exec(text);
  if (m && Object.hasOwn(words, m[1])) return words[m[1]];
  return text || "it failed";
}

// ---------------------------------------------------------------------
// One engine: an anyway-control-web engine over a WebSocket.

// setTimeout fires at once for a delay past 2^31 - 1 ms.
const MAX_DELAY = 2147483647;
// The device closes a WebSocket that sends a message over 64 KiB.
const MAX_MESSAGE = 64 * 1024;

/**
 * One engine the page talks to. `glue` is the anyway-control-web module
 * (its `Engine`); `WebSocketImpl` the WebSocket class; `onChange()` is
 * called after anything this peer knows changes.
 */
export class Peer {
  constructor({ url, glue, WebSocketImpl, now, onChange, served = false, foundName = "" }) {
    this.key = normalUrl(url);
    this.url = url;
    this.served = served;
    this.foundName = foundName;
    this.now = now;
    this.onChange = onChange;
    this.WebSocketImpl = WebSocketImpl;
    this.engine = new glue.Engine(now());
    this.sock = null;
    this.timer = null;
    this.clockTimer = null;
    this.answers = new Map();
    this.link = { state: "connecting" };
    this.reachable = false;
    this.identity = null;
    this.isEngine = null;
    this.streams = null;
    this.ext = null;
    this.ports = null;
    this.endpoints = null;
    this.statuses = null;
    this.states = null;
    this.sendStates = null;
    this.streamsSeen = null;
    this.engines = null;
    this.clock = null;
    this.webUrl = "";
    this.pending = "";
    this.error = "";
    this.closedForGood = false;
    this.subscribed = false;
  }

  start() {
    this.drive();
  }

  close() {
    this.closedForGood = true;
    clearTimeout(this.timer);
    clearInterval(this.clockTimer);
    try {
      this.engine.close(this.now());
    } catch {
      // already closed
    }
    if (this.sock) {
      this.sock.socket.close();
      this.sock = null;
    }
    for (const a of this.answers.values()) a.reject(new Error("the page closed this engine"));
    this.answers.clear();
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
    let changed = false;
    for (const c of e.takeChanges()) changed = this.change(c) || changed;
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
    if (changed) this.onChange(this);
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
      this.engine.receive(id, ev.data, this.now());
      this.drive();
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
          if (c.id === "3.1") this.ports = c.state === "current" || c.state === "stale" ? c.value : this.ports;
          else if (c.id === "3.10") this.endpoints = c.state === "current" || c.state === "stale" ? c.value : this.endpoints;
          else if (c.id === "3.11") this.statuses = c.state === "current" || c.state === "stale" ? c.value : this.statuses;
          else return false;
          return true;
        }
        return false;
      case "notification":
        if (c.ono === this.ext && c.event === "1.1" && Array.isArray(c.data)) {
          try {
            const d = decodePropertyChanged(c.data);
            if (d.key && d.key !== "webUrl") {
              this[d.key] = d.value;
              return true;
            }
          } catch {
            // a value this page cannot read: left as it was
          }
        }
        return false;
      case "answer": {
        const a = this.answers.get(c.request);
        if (a) {
          this.answers.delete(c.request);
          if (c.ok) a.resolve(c);
          else a.reject(new Error(c.error || "refused"));
        }
        return false;
      }
      case "overflow":
        this.readAll();
        return false;
      default:
        return false;
    }
  }

  onLive() {
    const e = this.engine;
    this.identity = e.identity();
    this.isEngine = this.identity.model === ROUTE_MODEL;
    if (!this.isEngine) return;
    try {
      this.streams = e.find(STREAMS_ROLE);
    } catch {
      this.streams = null;
    }
    try {
      this.ext = e.find(EXTENSION_ROLE);
    } catch {
      this.ext = null;
    }
    const t = this.now();
    if (this.streams !== null) {
      const o = e.object(this.streams);
      if (!o || !o.watched) e.watch(this.streams, t);
      this.readStreams();
    }
    if (this.ext !== null) {
      // Once: the session makes its subscriptions again on every new connection.
      if (!this.subscribed) {
        e.subscribe(this.ext, "1.1", t);
        this.subscribed = true;
      }
      this.readAll();
      clearInterval(this.clockTimer);
      this.clockTimer = setInterval(() => this.readExt("clock"), CLOCK_POLL_MS);
    }
    queueMicrotask(() => this.drive());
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
      } catch {
        // not watched yet: its values come as changes
      }
    }
  }

  readAll() {
    for (const key of ["states", "sendStates", "streamsSeen", "engines", "clock", "webUrl"]) this.readExt(key);
  }

  /** Reads one of the extension's values into `this[key]`. */
  readExt(key) {
    if (this.ext === null || !this.reachable) return;
    const m = EXTENSION[key];
    this.callRaw(m.method)
      .then((a) => {
        this[key] = decodeAnswer(a.bytes, m.read);
        this.onChange(this);
      })
      .catch(() => {
        // an older engine, or the connection went: left as it was
      });
  }

  /** An extension method with no inputs; resolves to its answer. */
  callRaw(index) {
    return new Promise((resolve, reject) => {
      let r;
      try {
        r = this.engine.callRaw(this.ext, 3, index, 0, new Uint8Array(0), this.now());
      } catch (err) {
        reject(err);
        return;
      }
      this.answers.set(r, { resolve, reject });
      this.drive();
    });
  }

  /** A method of the transport object, by name, with its inputs; resolves to its answer. */
  call(method, args) {
    return new Promise((resolve, reject) => {
      if (this.streams === null) {
        reject(new Error("this engine has no transport object"));
        return;
      }
      let r;
      try {
        r = this.engine.call(this.streams, method, args, this.now());
      } catch (err) {
        reject(err);
        return;
      }
      this.answers.set(r, { resolve, reject });
      this.drive();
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
      identity: this.identity,
      isEngine: this.isEngine,
      ports: this.ports,
      endpoints: this.endpoints,
      statuses: this.statuses,
      states: this.states,
      sendStates: this.sendStates,
      streamsSeen: this.streamsSeen,
      clock: this.clock,
      pending: this.pending,
      error: this.error,
    };
  }
}

/**
 * Every engine the page talks to: the one that served it (`homeUrl`), each
 * engine that one finds by DNS-SD, and those named in the address
 * (`extraUrls`). One Peer each.
 */
export class Network {
  constructor({ homeUrl, extraUrls = [], glue, WebSocketImpl, now, onChange }) {
    this.glue = glue;
    this.WebSocketImpl = WebSocketImpl;
    this.now = now;
    this.onChange = onChange;
    this.peers = new Map();
    this.homeKey = normalUrl(homeUrl);
    this.extras = extraUrls.map(normalUrl);
    this.add(homeUrl, true, "");
    for (const u of extraUrls) this.add(u, false, "");
  }

  add(url, served, foundName) {
    const key = normalUrl(url);
    if (this.peers.has(key) || this.peers.size >= MAX_PEERS) return;
    const peer = new Peer({
      url,
      glue: this.glue,
      WebSocketImpl: this.WebSocketImpl,
      now: this.now,
      served,
      foundName,
      onChange: (p) => this.changed(p),
    });
    this.peers.set(key, peer);
    peer.start();
  }

  changed(peer) {
    if (peer.key === this.homeKey) this.follow(peer.engines);
    if (peer.isEngine === false && !peer.closedForGood) peer.close();
    this.onChange();
  }

  /** Opens a peer for each engine found, and closes those no longer listed. */
  follow(found) {
    if (!Array.isArray(found)) return;
    const listed = new Set();
    for (const f of found) {
      if (!f.wsUrl) continue;
      const key = normalUrl(f.wsUrl);
      listed.add(key);
      this.add(f.wsUrl, false, f.name);
    }
    for (const [key, p] of this.peers) {
      if (key === this.homeKey || this.extras.includes(key) || listed.has(key)) continue;
      p.close();
      this.peers.delete(key);
    }
  }

  snapshots() {
    return [...this.peers.values()].map((p) => p.snapshot());
  }

  peer(key) {
    return this.peers.get(key) ?? null;
  }

  /** Runs a plan's calls on the player's engine, one after another. */
  async run(peer, plan, pending) {
    if (plan.error) throw new Error(plan.error);
    peer.pending = pending;
    peer.error = "";
    this.onChange();
    try {
      for (const op of plan.ops) await peer.call(op.method, op.args);
    } catch (err) {
      peer.error = refusalText(err && err.message);
      throw err;
    } finally {
      peer.pending = "";
      // The states may not have been raised yet: read them now.
      peer.readExt("states");
      this.onChange();
    }
  }

  /** Makes player `playerKey` play the source named `name`. */
  connect(playerKey, name) {
    const peer = this.peer(playerKey);
    if (!peer || !peer.reachable) return Promise.reject(new Error("the page cannot reach that player now"));
    return this.run(peer, connectPlan(peer.snapshot(), name), `connecting ${name}`);
  }

  /** Stops player `playerKey` playing the source named `name`. */
  disconnect(playerKey, name) {
    const peer = this.peer(playerKey);
    if (!peer || !peer.reachable) return Promise.reject(new Error("the page cannot reach that player now"));
    return this.run(peer, disconnectPlan(peer.snapshot(), name), `disconnecting ${name}`);
  }

  wake() {
    for (const p of this.peers.values()) p.wake();
  }
}

// ---------------------------------------------------------------------
// The browser part.

const MARKS = { playing: "●", nosound: "!", silent: "○", unknown: "?" };

function start() {
  const $ = (id) => document.getElementById(id);
  const ui = {
    link: $("link"),
    linkText: $("link-text"),
    hint: $("hint"),
    routing: $("routing"),
    sources: $("sources"),
    players: $("players"),
    wires: $("wires"),
    clocks: $("clocks"),
    others: $("others"),
    emptySources: $("empty-sources"),
    emptyPlayers: $("empty-players"),
    dialog: $("confirm"),
    dialogText: $("confirm-text"),
    sourceTemplate: $("source-template"),
    playerTemplate: $("player-template"),
    clockTemplate: $("clock-template"),
  };
  const now = () => performance.now();
  let network = null;
  let view = { sources: [], players: [], wires: [], clocks: [], others: [] };
  let selected = null; // a source key
  let drawQueued = false;
  let drag = null;
  let suppressClick = false;
  const sourceEls = new Map();
  const playerEls = new Map();
  const clockEls = new Map();

  const say = (text) => {
    if (ui.hint.textContent !== text) ui.hint.textContent = text;
  };

  function queueDraw() {
    if (drawQueued) return;
    drawQueued = true;
    requestAnimationFrame(() => {
      drawQueued = false;
      draw();
    });
  }

  // --- lists, kept by key so that focus stays where it was

  function keep(container, els, items, make, update) {
    const seen = new Set();
    let before = container.firstElementChild;
    for (const item of items) {
      let el = els.get(item.key);
      if (!el) {
        el = make(item);
        els.set(item.key, el);
      }
      update(el, item);
      seen.add(item.key);
      if (el !== before) container.insertBefore(el, before);
      else before = before.nextElementSibling;
      before = el.nextElementSibling;
    }
    for (const [key, el] of els) {
      if (!seen.has(key)) {
        el.remove();
        els.delete(key);
      }
    }
  }

  const text = (el, t) => {
    const v = t ?? "";
    if (el.textContent !== v) el.textContent = v;
  };

  function makeSource(item) {
    const li = ui.sourceTemplate.content.firstElementChild.cloneNode(true);
    const button = li.querySelector(".card");
    button.addEventListener("click", () => {
      if (suppressClick) return;
      tapSource(li.dataset.key);
    });
    button.addEventListener("pointerdown", (ev) => startDrag(ev, li));
    li.dataset.key = item.key;
    return li;
  }

  function updateSource(li, s) {
    const button = li.querySelector(".card");
    text(li.querySelector(".name"), s.name);
    text(li.querySelector(".detail"), s.detail);
    const feeds = s.feeds === 0 ? "feeds no player" : s.feeds === 1 ? "feeds 1 player" : `feeds ${s.feeds} players`;
    text(li.querySelector(".feeds"), feeds);
    li.dataset.missing = s.missing ? "yes" : "no";
    li.dataset.sending = s.sending === false ? "no" : "yes";
    const playable = s.stereo && !s.missing;
    button.disabled = !playable;
    button.setAttribute("aria-pressed", selected === s.key ? "true" : "false");
    li.classList.toggle("selected", selected === s.key);
  }

  function makePlayer(item) {
    const li = ui.playerTemplate.content.firstElementChild.cloneNode(true);
    li.dataset.key = item.key;
    li.querySelector(".card").addEventListener("click", () => tapPlayer(li.dataset.key));
    li.querySelector(".disconnect").addEventListener("click", () => {
      const p = view.players.find((q) => q.key === li.dataset.key);
      if (p && p.plays.length) askDisconnect(p.key, p.plays[0]);
    });
    return li;
  }

  function updatePlayer(li, p) {
    const card = li.querySelector(".card");
    text(li.querySelector(".name"), p.name);
    text(li.querySelector(".detail"), p.outputs ? `plays on ${p.outputs}` : "");
    text(li.querySelector(".mark"), MARKS[p.status.kind] ?? "?");
    text(li.querySelector(".words"), p.status.words);
    text(li.querySelector(".reason"), p.pending ? `${p.status.reason} — ${p.pending}…` : p.status.reason);
    li.dataset.status = p.status.kind;
    li.classList.toggle("target", selected !== null && p.canPlay);
    card.disabled = !p.canPlay;
    const d = li.querySelector(".disconnect");
    d.hidden = p.plays.length === 0 || !p.canPlay;
    d.setAttribute("aria-label", p.plays.length ? `Disconnect ${p.plays[0]} from ${p.name}` : "Disconnect");
    text(li.querySelector(".error"), p.error ? `Not done: ${p.error}.` : "");
    card.setAttribute(
      "aria-label",
      `${p.name}${p.outputs ? `, ${p.outputs}` : ""}: ${p.status.words}, ${p.status.reason}`,
    );
  }

  function makeClock(item) {
    const li = ui.clockTemplate.content.firstElementChild.cloneNode(true);
    li.dataset.key = item.key;
    return li;
  }

  function updateClock(li, c) {
    text(li.querySelector(".name"), c.name);
    const dl = li.querySelector("dl");
    while (dl.children.length < c.rows.length * 2) {
      dl.append(document.createElement("dt"), document.createElement("dd"));
    }
    c.rows.forEach((row, i) => {
      text(dl.children[i * 2], row.label);
      const dd = dl.children[i * 2 + 1];
      text(dd, row.value);
      dd.classList.toggle("unknown", row.value.startsWith("unknown"));
    });
  }

  function draw() {
    if (!network) return;
    view = buildView(network.snapshots());
    if (selected !== null && !view.sources.some((s) => s.key === selected && s.stereo && !s.missing)) {
      selected = null;
      say("The source chosen is gone.");
    }
    keep(ui.sources, sourceEls, view.sources, makeSource, updateSource);
    keep(ui.players, playerEls, view.players, makePlayer, updatePlayer);
    keep(ui.clocks, clockEls, view.clocks, makeClock, updateClock);
    ui.emptySources.hidden = view.sources.length > 0;
    ui.emptyPlayers.hidden = view.players.length > 0;
    ui.others.hidden = view.others.length === 0;
    text(
      ui.others,
      view.others.length
        ? `Also found, not Anyway Route engines: ${view.others.map((o) => o.name).join(", ")}.`
        : "",
    );
    const servedBy = network.peer(network.homeKey);
    const link = servedBy ? servedBy.link : { state: "connecting" };
    const words =
      link.state === "live"
        ? `Connected to ${engineName(servedBy)}`
        : link.state === "waiting"
          ? `Lost the engine that served this page; trying again`
          : link.state === "closed"
            ? "Disconnected"
            : "Connecting";
    ui.link.dataset.state = link.state;
    text(ui.linkText, words);
    drawWires();
  }

  // --- wires: an SVG under the two columns, a path from a source's right
  // edge to a player's left edge, and a wider see-through path over it to
  // tap.

  const SVG = "http://www.w3.org/2000/svg";

  function anchor(el, side, box) {
    const r = el.getBoundingClientRect();
    return { x: (side === "right" ? r.right : r.left) - box.left, y: r.top + r.height / 2 - box.top };
  }

  function pathFor(a, b) {
    const dx = Math.max(24, (b.x - a.x) / 2);
    return `M${a.x.toFixed(1)},${a.y.toFixed(1)} C${(a.x + dx).toFixed(1)},${a.y.toFixed(1)} ${(b.x - dx).toFixed(1)},${b.y.toFixed(1)} ${b.x.toFixed(1)},${b.y.toFixed(1)}`;
  }

  function drawWires() {
    const box = ui.routing.getBoundingClientRect();
    ui.wires.setAttribute("width", String(box.width));
    ui.wires.setAttribute("height", String(box.height));
    ui.wires.setAttribute("viewBox", `0 0 ${box.width} ${box.height}`);
    const parts = [];
    for (const w of view.wires) {
      const s = sourceEls.get(w.from);
      const p = playerEls.get(w.to);
      if (!s || !p) continue;
      const d = pathFor(anchor(s.querySelector(".card"), "right", box), anchor(p.querySelector(".card"), "left", box));
      const line = document.createElementNS(SVG, "path");
      line.setAttribute("d", d);
      line.setAttribute("class", `wire ${w.kind}`);
      line.dataset.player = w.to;
      const hit = document.createElementNS(SVG, "path");
      hit.setAttribute("d", d);
      hit.setAttribute("class", "wire-hit");
      hit.dataset.player = w.to;
      hit.dataset.name = w.name;
      hit.addEventListener("click", () => askDisconnect(w.to, w.name));
      parts.push(line, hit);
    }
    if (drag && drag.moved) {
      const line = document.createElementNS(SVG, "path");
      const a = anchor(drag.li.querySelector(".card"), "right", box);
      line.setAttribute("d", pathFor(a, { x: drag.x - box.left, y: drag.y - box.top }));
      line.setAttribute("class", "wire dragging");
      parts.push(line);
    }
    ui.wires.replaceChildren(...parts);
  }

  // --- taps

  function sourceName(key) {
    const s = view.sources.find((q) => q.key === key);
    return s ? s.name : "";
  }

  function tapSource(key) {
    if (selected === key) {
      selected = null;
      say("Nothing chosen.");
    } else {
      selected = key;
      say(`${sourceName(key)} chosen: now tap the player that should play it, or press Escape.`);
    }
    draw();
  }

  function tapPlayer(key) {
    const p = view.players.find((q) => q.key === key);
    if (!p) return;
    if (selected === null) {
      say("Tap a source first, then this player.");
      return;
    }
    const name = sourceName(selected);
    selected = null;
    connect(p, name);
  }

  function connect(p, name) {
    say(`Connecting ${name} to ${p.name}…`);
    network
      .connect(p.key, name)
      .then(() => say(`${p.name} now plays ${name}.`))
      .catch((err) => say(`${p.name} could not be connected: ${refusalText(err && err.message)}.`));
    draw();
  }

  function askDisconnect(playerKey, name) {
    const p = view.players.find((q) => q.key === playerKey);
    if (!p) return;
    const question = `Disconnect ${name} from ${p.name}? It stops playing.`;
    const go = () => {
      say(`Disconnecting ${name} from ${p.name}…`);
      network
        .disconnect(p.key, name)
        .then(() => say(`${p.name} no longer plays ${name}.`))
        .catch((err) => say(`Not disconnected: ${refusalText(err && err.message)}.`));
    };
    const dialog = ui.dialog;
    if (dialog && typeof dialog.showModal === "function") {
      text(ui.dialogText, question);
      dialog.returnValue = "";
      dialog.onclose = () => {
        dialog.onclose = null;
        if (dialog.returnValue === "remove") go();
        const back = playerEls.get(playerKey);
        if (back) back.querySelector(".card").focus();
      };
      dialog.showModal();
    } else if (window.confirm(question)) go();
  }

  // --- dragging, with a mouse (a finger taps: dragging would fight scrolling)

  function startDrag(ev, li) {
    if (ev.pointerType !== "mouse" || ev.button !== 0) return;
    const button = li.querySelector(".card");
    if (button.disabled) return;
    drag = { li, id: ev.pointerId, x0: ev.clientX, y0: ev.clientY, x: ev.clientX, y: ev.clientY, moved: false };
    button.setPointerCapture(ev.pointerId);
    button.addEventListener("pointermove", moveDrag);
    button.addEventListener("pointerup", endDrag);
    button.addEventListener("pointercancel", cancelDrag);
  }

  function moveDrag(ev) {
    if (!drag || ev.pointerId !== drag.id) return;
    drag.x = ev.clientX;
    drag.y = ev.clientY;
    if (!drag.moved && Math.hypot(drag.x - drag.x0, drag.y - drag.y0) > 8) {
      drag.moved = true;
      ui.routing.classList.add("dragging");
    }
    if (drag.moved) drawWires();
  }

  function stopDrag(button) {
    button.removeEventListener("pointermove", moveDrag);
    button.removeEventListener("pointerup", endDrag);
    button.removeEventListener("pointercancel", cancelDrag);
    ui.routing.classList.remove("dragging");
  }

  function endDrag(ev) {
    if (!drag || ev.pointerId !== drag.id) return;
    const d = drag;
    drag = null;
    const button = d.li.querySelector(".card");
    stopDrag(button);
    if (!d.moved) return;
    // The click that follows a drag is not a tap.
    suppressClick = true;
    setTimeout(() => {
      suppressClick = false;
    }, 0);
    const under = document.elementFromPoint(ev.clientX, ev.clientY);
    const target = under && under.closest(".player");
    const p = target && view.players.find((q) => q.key === target.dataset.key);
    if (p && p.canPlay) connect(p, sourceName(d.li.dataset.key));
    drawWires();
  }

  function cancelDrag(ev) {
    if (!drag || ev.pointerId !== drag.id) return;
    stopDrag(drag.li.querySelector(".card"));
    drag = null;
    drawWires();
  }

  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && selected !== null && !(ui.dialog && ui.dialog.open)) {
      selected = null;
      say("Nothing chosen.");
      draw();
    }
  });

  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && network) {
      network.wake();
      queueDraw();
    }
  });
  window.addEventListener("resize", () => queueDraw());
  if (typeof ResizeObserver === "function") new ResizeObserver(() => queueDraw()).observe(ui.routing);
  // "last heard" and the retry countdown age even when nothing is raised.
  setInterval(() => queueDraw(), 5000);

  import("./anyway_control_web.js")
    .then(async (glue) => {
      await glue.default();
      network = new Network({
        homeUrl: `ws://${location.host}/`,
        extraUrls: extraEngines(location.search),
        glue,
        WebSocketImpl: WebSocket,
        now,
        onChange: queueDraw,
      });
      queueDraw();
    })
    .catch((e) => {
      ui.link.dataset.state = "closed";
      text(ui.linkText, `Cannot start: the control engine did not load (${String((e && e.message) || e).slice(0, 120)})`);
    });
}

if (typeof document !== "undefined" && document.documentElement && document.documentElement.dataset.page === "routing") {
  start();
}
