// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The page's own readers of the device core's answers, as they were in page.mjs until the module
// took them over (tools/anyway-route-page/src/answers.rs): what answers.test.mjs holds the module
// against. Word for word; READERS gives each by its member's key.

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

/** One receiver's state (AnywayDevice GetStates, property 3.2). */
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

/** One send's state (AnywayDevice GetSendStates, property 3.3). */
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

/** One stream seen (AnywayEngine GetStreamsSeen, a page of it). */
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

/** A 16-byte device ID (no count before it: a fixed array) as 32 lower-case hex digits. */
export function readAid(r) {
  let out = "";
  for (let i = 0; i < 16; i++) out += r.u8().toString(16).padStart(2, "0");
  return out;
}

/**
 * One device found by DNS-SD (AnywayEngine GetDevicesFound, a page of it):
 * `wsUrl` its core listener's WebSocket, `aid` its device ID (NO_AID when its
 * TXT has none), `caps` its capability bits.
 */
export function readFoundDevice(r) {
  return { name: r.string(), wsUrl: r.string(), address: r.string(), aid: readAid(r), caps: r.u32() };
}

/**
 * TAI less UTC, in seconds (since 2017; IERS Bulletin C): a time whose source
 * is PTP is TAI, the page shows UTC.
 */
export const TAI_UTC_S = 37;

/**
 * A time (the face's AnywayTime: OcaTime's negative, seconds and
 * nanoseconds, then its source: 0 not set, 1 PTP TAI, 2 system clock) as
 * milliseconds since 1970 UTC; 0 when not set or before 1970.
 */
export function readTime(r) {
  const negative = r.bool();
  const seconds = Number(r.u64());
  const nanoseconds = r.u32();
  const source = r.u8();
  if (negative || source === 0 || !Number.isFinite(seconds)) return 0;
  const s = source === 1 ? seconds - TAI_UTC_S : seconds;
  return s > 0 ? s * 1000 + Math.floor(nanoseconds / 1e6) : 0;
}

/** Who made a change (the face's AnywaySource): kind, principal ID, name, via, peer. */
export function readSource(r) {
  return { kind: r.u8(), principal: r.string(), name: r.string(), via: r.u8(), peer: r.string() };
}

/**
 * The device's facts (AnywayDevice GetDeviceInfo, property 3.1): the core
 * version, its ID, capability and state bits, counts, its time and limits.
 */
export function readDeviceInfo(r) {
  return {
    coreVersion: r.u16(),
    aid: readAid(r),
    caps: r.u32(),
    state: r.u32(),
    bootCounter: r.u32(),
    restartCount: r.u32(),
    uptime: r.u64(),
    time: readTime(r),
    maxSenders: r.u16(),
    maxReceivers: r.u16(),
    maxChannelsPerSend: r.u16(),
    historySize: r.u16(),
  };
}

/**
 * A clock (AnywayDevice GetClock, property 3.5): the clock as it runs, then
 * the settings kept (priority1, priority2, never lead).
 */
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
    settings: { priority1: r.u8(), priority2: r.u8(), neverLead: r.bool() },
  };
}

/**
 * An alert raised (AnywayEngine GetAlerts, property 3.4). Kind: 1 clock unlocked, 2 leader
 * changed, 3 silence, 4 sync lost, 5 resyncing, 6 margin low, 7 patch recovered, 8 patch
 * unreadable, 9 changes not kept, 10 pinned, 11 patch edited, 12 streams seen full, 13 devices
 * found full, 14 keys not announced, 15 leader thrashing, 16 master contested, 17 leader stepped,
 * 18 path delay jumped, 19 clock role set from another host, 26 another NMOS system, 27 the NMOS
 * system's PTP domain, 28 the NMOS system's slow heartbeat, 31 the NMOS
 * registry refuses the engine or some of it; level 0 info, 1 warn, 2 fail;
 * `since` in milliseconds since 1970 (0 not known).
 */
export function readAlert(r) {
  return { seq: r.u64(), kind: r.u8(), level: r.u8(), id: r.u32(), since: readTime(r), text: r.string() };
}

/** An alert acknowledged on the engine (AnywayEngine class version 2, GetAcknowledgedAlerts): its number and the text it was acknowledged as. */
export function readAcknowledged(r) {
  return { seq: r.u64(), text: r.string() };
}

/** The outputs of one sound device of the engine's computer (AnywayEngine class version 4, GetOutputGroups). */
export function readOutputGroup(r) {
  return { first: r.u16(), channels: r.u16(), kind: r.u8(), name: r.string(), now: r.string(), state: r.u8(), next: r.string(), nextId: r.string() };
}

/** The engine's events cutoff (AnywayEngine class version 2, GetEventsCleared): its newest event's number and time when last cleared; 0 and 0 never. */
export function readEventsCleared(r) {
  return { seq: r.u64(), time: readTime(r) };
}

/** One subscription's health, in GetHealth. Grade: 0 off, 1 OK, 2 warn, 3 fail. */
export function readLinkHealth(r) {
  return {
    id: r.u32(),
    grade: r.u8(),
    known: r.u16(),
    lost: r.u64(),
    late: r.u64(),
    resyncs: r.u64(),
    missingSeconds: r.u64(),
    headroomMs: r.f32(),
    missingTotal: r.u64(),
  };
}

/** The health (AnywayEngine GetHealth): Known 1 path delay, 2 offset range, 4 jitter range. */
export function readHealth(r) {
  return {
    known: r.u16(),
    pathDelayNs: r.i64(),
    offsetMinNs: r.i64(),
    offsetMaxNs: r.i64(),
    jitterMinNs: r.i64(),
    jitterMaxNs: r.i64(),
    leaderChanges: r.u64(),
    links: r.list(readLinkHealth),
  };
}

/** One event of the event log (AnywayEngine GetEvents, a page of it): `time` in ms since 1970, `source` structured. */
export function readEvent(r) {
  return {
    seq: r.u64(),
    time: readTime(r),
    version: r.u8(),
    kind: r.u16(),
    id: r.u32(),
    source: readSource(r),
    text: r.string(),
  };
}

/** One history line (AnywayDevice GetHistory, and its HistoryAdded event). */
export function readHistoryLine(r) {
  return { seq: r.u64(), time: readTime(r), id: r.u32(), line: r.string(), source: readSource(r) };
}

/** The session's access (AnywayDevice GetMyAccess): role 1 viewer, 2 operator, 3 admin; the device lock. */
export function readMyAccess(r) {
  return { role: r.u8(), kind: r.u8(), name: r.string(), locked: r.bool() };
}

/** A device state (AnywayDevice GetDeviceStates): a device-wide fault, its code and text. */
export function readDeviceState(r) {
  return { code: r.u16(), text: r.string() };
}

/** One clock point (AnywayEngine GetClockHistory): Known 1 offset, 2 path delay, 4 jitter, 8 leader. */
export function readClockPoint(r) {
  return {
    time: readTime(r),
    role: r.u8(),
    locked: r.bool(),
    known: r.u16(),
    offsetNs: r.i64(),
    pathDelayNs: r.i64(),
    jitterNs: r.i64(),
    leader: r.string(),
  };
}

/** The Dante output blocks (AnywayEngine GetDanteBlocks, class version 7), read by hand beside the module's layout. */
export function readDanteBlocks(r) {
  const source = () => ({ stream: r.string(), origin: r.string(), session: r.u64Text(), channel: r.u16() });
  const block = () => ({
    uid: readAid(r),
    number: r.u16(),
    name: r.string(),
    group: r.string(),
    port: r.u16(),
    channels: r.list(() => ({ label: r.string(), source: source(), state: r.u8(), text: r.string(), late: r.u16() })),
    delay: r.u16(),
    home: readAid(r),
    sender: readAid(r),
    changes: r.u64(),
    state: r.u8(),
    flags: r.u16(),
    text: r.string(),
  });
  const engine = () => ({ deviceId: readAid(r), name: r.string(), kind: r.u8(), rank: r.u8(), state: r.u8(), sends: r.u16(), maxBlocks: r.u16(), maxChannels: r.u16() });
  return {
    system: readAid(r),
    chain: r.list(engine),
    wait: r.u16(),
    total: r.u32(),
    generation: r.u32(),
    blocks: r.list(block),
    text: r.string(),
  };
}

/** A paged answer's three outputs, (total: u32, generation: u32, items), the items read by `item`. */
export function readPage(item) {
  return (r) => ({ total: r.u32(), generation: r.u32(), items: r.list(item) });
}

/** An answer's bytes read by `read`. */
export function decodeAnswer(bytes, read) {
  const r = new Reader(bytes);
  return read(r);
}

/** Each member's reader (a paged member's: of one item). */
export const READERS = {
  deviceInfo: readDeviceInfo,
  states: (r) => r.list(readState),
  sendStates: (r) => r.list(readSendState),
  deviceStates: (r) => r.list(readDeviceState),
  latencies: (r) => r.list((x) => ({ id: x.u32(), kind: x.u8(), us: x.u32() })),
  clock: readClock,
  history: (r) => r.list(readHistoryLine),
  access: readMyAccess,
  streamsSeen: readStreamSeen,
  devicesFound: readFoundDevice,
  webUrl: (r) => r.string(),
  alerts: (r) => r.list(readAlert),
  health: readHealth,
  clockHistory: (r) => r.list(readClockPoint),
  events: readEvent,
  acknowledgedAlerts: (r) => r.list(readAcknowledged),
  eventsCleared: readEventsCleared,
  outputGroups: (r) => r.list(readOutputGroup),
  danteBlocks: readDanteBlocks,
  metricsUrl: (r) => r.string(),
};
