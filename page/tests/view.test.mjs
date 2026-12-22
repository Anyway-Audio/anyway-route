// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The routing page's pure part: node --test page/tests/
import { glue } from "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";

import {
  leaderAlarms,
  observeAlerts,
  loadAlertBook,
  alertSections,
  settledAlarms,
  leaderAlerts,
  trustedLeaders,
  Reader,
  engineDetail,
  DEVICE,
  ENGINE,
  KNOWN,
  NO_AID,
  TAI_UTC_S,
  ROUTE_MODEL,
  buildView,
  clockRows,
  clockHealthRows,
  clockRanking,
  clockRankRows,
  clockRole,
  CLOCK_ROLE,
  linkHealth,
  alertList,
  eventList,
  EVENTS_SHOWN,
  memberMissing,
  notReported,
  listNote,
  decodeAnswer,
  decodePropertyChanged,
  orphanPlan,
  extraEngines,
  readCounterSet,
  readPage,
  pageParams,
  sourceText,
  counterRises,
  windowRises,
  formatNs,
  nameProblem,
  parseAdaptation,
  playerStatus,
  formatHeard,
  refusalText,
  portsOf,
  subscriptionsOf,
  sendsOf,
  routePlan,
  pickPlan,
  planShown,
  mapKey,
  toOutput,
  fromInput,
  routable,
  shown,
  NONE,
  clockSummary,
  streamAdaptation,
} from "../page.mjs";

// --- writing OCP.1 values, to make answers the way an engine does

class Writer {
  constructor() {
    this.out = [];
  }
  u8(v) {
    this.out.push(v & 0xff);
    return this;
  }
  bool(v) {
    return this.u8(v ? 1 : 0);
  }
  u16(v) {
    return this.u8(v >> 8).u8(v);
  }
  u32(v) {
    return this.u16(Math.floor(v / 65536)).u16(v % 65536);
  }
  u64(v) {
    const b = BigInt(v);
    for (let s = 56n; s >= 0n; s -= 8n) this.out.push(Number((b >> s) & 0xffn));
    return this;
  }
  i64(v) {
    return this.u64(BigInt.asUintN(64, BigInt(v)));
  }
  f32(v) {
    const dv = new DataView(new ArrayBuffer(4));
    dv.setFloat32(0, v);
    for (let i = 0; i < 4; i++) this.out.push(dv.getUint8(i));
    return this;
  }
  string(s) {
    this.u16(Array.from(s).length);
    for (const b of new TextEncoder().encode(s)) this.out.push(b);
    return this;
  }
  list(items, write) {
    this.u16(items.length);
    for (const i of items) write(this, i);
    return this;
  }
  bytes() {
    return this.out.slice();
  }
}

const writeState = (w, s) =>
  w.u32(s.id).u8(s.fine).u16(s.flags ?? 0).string(s.name).string(s.identity ?? "").u64(s.lastHeard ?? 0).f32(s.delay ?? 0);
const writeSend = (w, s) =>
  w.u32(s.id).u8(s.fine).u16(s.flags ?? 0).string(s.name).string(s.uid ?? "0".repeat(32)).string(s.destination).u64(s.sent ?? 0);
const writeSeen = (w, s) =>
  w
    .string(s.name)
    .string(s.origin)
    .u64(s.sessionId)
    .string(s.host)
    .string(s.destination)
    .u16(s.channels)
    .string(s.encoding)
    .u32(s.sampleRate)
    .u32(s.packetTime)
    .bool(s.own);

// --- reading


// The core's dropout rule (view::status), as the page judges by it.
const DROPOUT_RULE = JSON.parse(glue.dropoutRule());

test("a string counts characters, not bytes", () => {
  const w = new Writer().string("Küche \u{1F50A}").u8(7);
  const r = new Reader(w.bytes());
  assert.equal(r.string(), "Küche \u{1F50A}");
  assert.equal(r.u8(), 7);
});

test("an answer that ends early is refused, not read past", () => {
  const w = new Writer().u16(3).u8(65);
  assert.throws(() => new Reader(w.bytes()).string(), /ends early/);
  assert.throws(() => new Reader([0, 1, 0xff]).string(), /not UTF-8/);
});

test("a u64 past 2^53 is kept exact as text", () => {
  const r = new Reader(new Writer().u64("18446744073709551615").u64(42).bytes());
  assert.equal(r.u64(), "18446744073709551615");
  assert.equal(r.u64(), 42);
});

test("the states of GetStates are read in their order", () => {
  const bytes = new Writer()
    .list(
      [
        { id: 2, fine: 3, flags: 16, name: "A send", lastHeard: 1797625169000, delay: 71.5 },
        { id: 5, fine: 1, name: "Lobby" },
      ],
      writeState,
    )
    .bytes();
  const states = decodeAnswer(bytes, DEVICE.states.read);
  assert.equal(states.length, 2);
  assert.deepEqual(
    { ...states[0], delay: Math.round(states[0].delay * 10) / 10 },
    { id: 2, fine: 3, flags: 16, name: "A send", identity: "", lastHeard: 1797625169000, delay: 71.5 },
  );
  assert.equal(states[1].fine, 1);
});

test("an engine's real GetStreamsSeen answer is read", () => {
  // As engine A answered on loopback: two streams, the second its own.
  const bytes = [
    0, 2, 0, 6, 102, 101, 100, 111, 114, 97, 0, 9, 49, 50, 55, 46, 48, 46, 48, 46, 49, 0, 0, 0, 0, 69, 67, 39, 9, 0, 9,
    49, 50, 55, 46, 48, 46, 48, 46, 49, 0, 19, 50, 51, 57, 46, 54, 57, 46, 50, 49, 57, 46, 49, 53, 52, 58, 53, 48, 48, 52,
    0, 2, 0, 3, 76, 50, 52, 0, 0, 187, 128, 0, 0, 3, 232, 0, 0, 6, 102, 101, 100, 111, 114, 97, 0, 9, 49, 50, 55, 46, 48,
    46, 48, 46, 49, 0, 0, 0, 0, 120, 248, 190, 237, 0, 9, 49, 50, 55, 46, 48, 46, 48, 46, 49, 0, 18, 50, 51, 57, 46, 54,
    57, 46, 50, 53, 49, 46, 53, 55, 58, 53, 48, 48, 52, 0, 2, 0, 3, 76, 50, 52, 0, 0, 187, 128, 0, 0, 3, 232, 1,
  ];
  // The entries are a page's items now (GetStreamsSeen is paged); their layout is unchanged.
  const seen = decodeAnswer(bytes, (r) => r.list(ENGINE.streamsSeen.read));
  assert.equal(seen.length, 2);
  assert.deepEqual(seen[0], {
    name: "fedora",
    origin: "127.0.0.1",
    sessionId: "1162028809",
    host: "127.0.0.1",
    destination: "239.69.219.154:5004",
    channels: 2,
    encoding: "L24",
    sampleRate: 48000,
    packetTime: 1000,
    own: false,
  });
  assert.equal(seen[1].own, true);
});

test("a GetClock answer with nothing known is read", () => {
  // The clock (39 bytes with empty identities), then priority1, priority2 and never lead.
  const clock = decodeAnswer(new Array(42).fill(0), DEVICE.clock.read);
  assert.equal(clock.role, 0);
  assert.equal(clock.known, 0);
  assert.equal(clock.leader.identity, "");
});

test("a clock state is read field by field", () => {
  const w = new Writer()
    .u8(0)
    .u8(2)
    .bool(true)
    .u16(KNOWN.leaderIdentity | KNOWN.leaderQuality | KNOWN.jitter | KNOWN.timestamping)
    .string("00-1D-C1-FF-FE-12-34-56")
    .u8(128)
    .u8(6)
    .u8(0x21)
    .u16(0x4e5d)
    .string("AA-BB-CC-FF-FE-00-00-01")
    .u8(250)
    .u8(128)
    .u8(248)
    .u8(0xfe)
    .u16(0xffff)
    .i64(-1500)
    .i64(2300)
    .u16(0)
    .u8(1)
    .u8(128)
    .u8(127)
    .bool(true);
  const c = decodeAnswer(w.bytes(), DEVICE.clock.read);
  assert.equal(c.role, 2);
  assert.equal(c.locked, true);
  assert.equal(c.leader.identity, "00-1D-C1-FF-FE-12-34-56");
  assert.equal(c.leader.priority1, 128);
  assert.equal(c.own.priority1, 250);
  assert.equal(c.offsetNs, -1500);
  assert.equal(c.jitterNs, 2300);
  assert.equal(c.timestamping, 1);
  assert.deepEqual(c.settings, { priority1: 128, priority2: 127, neverLead: true });
});

test("a PropertyChanged from AnywayDevice or AnywayEngine gives the property and its value", () => {
  // As engine B raised it (then as the extension's 3.2; AnywayDevice's SendStates is 3.3): one
  // send, then the change type.
  const data = [
    0, 3, 0, 3, 0, 1, 0, 0, 0, 1, 1, 0, 2, 0, 6, 66, 32, 115, 101, 110, 100, 0, 32, 55, 56, 48, 56, 52, 50, 57, 101, 101,
    57, 98, 53, 52, 100, 49, 49, 57, 56, 99, 51, 53, 102, 55, 52, 52, 51, 98, 55, 100, 97, 51, 57, 0, 19, 50, 51, 57, 46,
    54, 57, 46, 50, 49, 57, 46, 49, 53, 52, 58, 53, 48, 48, 52, 0, 0, 0, 0, 0, 0, 0, 19, 1,
  ];
  const d = decodePropertyChanged(data, DEVICE);
  assert.equal(d.id, "3.3");
  assert.equal(d.key, "sendStates");
  assert.deepEqual(d.value, [
    {
      id: 1,
      fine: 1,
      flags: 2,
      name: "B send",
      uid: "7808429ee9b54d1198c35f7443b7da39",
      destination: "239.69.219.154:5004",
      sent: 19,
    },
  ]);
  // DeviceStates (3.4): an empty list. A property the page does not read gives no key.
  assert.deepEqual(decodePropertyChanged([0, 3, 0, 4, 0, 0, 1], DEVICE), { id: "3.4", key: "deviceStates", value: [] });
  assert.deepEqual(decodePropertyChanged([0, 3, 0, 6, 0, 0, 1], DEVICE), { id: "3.6", key: null, value: null });
  // A paged list's property raises its generation only.
  assert.deepEqual(decodePropertyChanged([0, 3, 0, 2, 0, 0, 1, 2, 1], ENGINE), { id: "3.2", key: "devicesFound", value: 258 });
  assert.deepEqual(decodePropertyChanged([0, 3, 0, 1, 0, 0, 0, 7, 1], ENGINE), { id: "3.1", key: "streamsSeen", value: 7 });
});

// --- adaptation data

test("a subscription names its stream as the engine reads it", () => {
  const bytes = streamAdaptation("Studio Mac");
  assert.equal(new TextDecoder().decode(Uint8Array.from(bytes)), "anyway-route-stream 1\nname: Studio Mac\n");
  assert.deepEqual(parseAdaptation(bytes), { kind: "stream", name: "Studio Mac", identity: "", destination: "" });
});

test("adaptation data is read in either line ending and either name, the SDP left alone", () => {
  const text = "cielo-stream 1\r\nname: Stage\r\nidentity: unit-1\r\n\r\nv=0\r\ns=Other\r\n";
  assert.deepEqual(parseAdaptation(new TextEncoder().encode(text)), {
    kind: "stream",
    name: "Stage",
    identity: "unit-1",
    destination: "",
  });
  assert.equal(parseAdaptation(new TextEncoder().encode("something else\n")), null);
  assert.equal(parseAdaptation([0xff, 0xfe]), null);
  assert.equal(parseAdaptation(new TextEncoder().encode("anyway-route-send 1\nname: S\n")).kind, "send");
});

test("the stored description says where the stream is: its destination", () => {
  const text =
    "anyway-route-stream 1\nname: Desk PC\n\nv=0\r\no=- 1 1 IN IP4 192.0.2.11\r\ns=Desk PC\r\nc=IN IP4 239.69.0.11/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 97\r\n";
  assert.deepEqual(parseAdaptation(new TextEncoder().encode(text)), {
    kind: "stream",
    name: "Desk PC",
    identity: "",
    destination: "239.69.0.11:5004",
  });
  // A media-level c= line stands for the session's.
  const two = "anyway-route-stream 1\nname: X\n\nc=IN IP4 239.69.0.1/32\nm=audio 5006 RTP/AVP 97\nc=IN IP4 239.69.0.2/32\n";
  assert.equal(parseAdaptation(new TextEncoder().encode(two)).destination, "239.69.0.2:5006");
});

test("a name the engine would refuse is caught before it is sent", () => {
  assert.equal(nameProblem("Studio"), "");
  assert.match(nameProblem(""), /no name/);
  assert.match(nameProblem("a\nb"), /control character/);
  assert.match(nameProblem("x".repeat(256)), /255/);
});

// --- an engine's channels

const out = (i, role = `Out ${i}`) => ({ Owner: 4096, ID: { Direction: 2, Index: i }, Role: role });
const inp = (i, role = `In ${i}`) => ({ Owner: 4096, ID: { Direction: 1, Index: i }, Role: role });
const PORTS = [out(1, "Speakers L"), out(2, "Speakers R"), inp(1), inp(2)];
const STEREO = [toOutput(1, 1), toOutput(2, 2)];

function sub(id, name, map = STEREO, extra = {}) {
  return {
    IDInternal: id,
    IDExternal: [],
    Direction: 1,
    UserLabel: "",
    ChannelMap: map,
    AdaptationData: streamAdaptation(name),
    RedundantSetID: 0,
    ...extra,
  };
}

function send(id, name, inputs = [1, 2]) {
  return {
    IDInternal: id,
    Direction: 2,
    UserLabel: name,
    ChannelMap: inputs.map((input, i) => fromInput(i + 1, input)),
    AdaptationData: [],
    RedundantSetID: 0,
  };
}

function engine(key, name, more = {}) {
  return {
    key,
    url: key,
    served: false,
    reachable: true,
    identity: { name, model: ROUTE_MODEL },
    isAnyway: true,
    ports: PORTS,
    endpoints: [],
    statuses: [],
    states: [],
    sendStates: [],
    streamsSeen: [],
    clock: null,
    ...more,
  };
}

/** A view's rows and columns by key, in words. */
/** `peer` as an engine whose AES70 DeviceRole (its location) is `role`. */
function located(peer, role) {
  peer.role = role;
  return peer;
}

function names(v) {
  const row = new Map();
  for (const d of v.sends) {
    for (const g of d.groups) {
      for (const c of g.channels) row.set(c.key, g.kind === "inputs" ? `${d.name}:${c.label}` : `${g.name} ${c.n}`);
    }
  }
  const col = new Map();
  for (const d of v.receives) {
    for (const b of d.blocks) {
      for (const c of b.channels) col.set(c.key, b.kind === "outputs" ? `${d.name} ${c.label}` : `${d.name} ${b.name}#${c.n}`);
    }
  }
  return { row, col };
}

/** Every route of a view as [from, to, kind], in words. */
function routeList(v) {
  const { row, col } = names(v);
  const out = [];
  for (const [r, m] of v.routes) for (const [c, x] of m) out.push([row.get(r) ?? r, col.get(c) ?? c, x.kind]);
  return out.sort((a, b) => a[1].localeCompare(b[1]) || a[0].localeCompare(b[0]));
}

test("an engine's ports are its outputs and its inputs, by number, a port without a name named for it", () => {
  assert.deepEqual(portsOf({ ports: PORTS }), {
    outputs: [
      { index: 1, name: "Speakers L" },
      { index: 2, name: "Speakers R" },
    ],
    inputs: [
      { index: 1, name: "In 1" },
      { index: 2, name: "In 2" },
    ],
  });
  // One output is one column: no engine is refused for having fewer than two.
  assert.deepEqual(portsOf({ ports: [{ ID: { Direction: 2, Index: 1 }, Role: "" }] }).outputs, [{ index: 1, name: "Out 1" }]);
  assert.deepEqual(portsOf({ ports: null }), { outputs: [], inputs: [] });
});

test("every subscription is the engine's, whatever its outputs, a second path counted once", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [
      send(1, "A inputs"),
      sub(2, "Stage"),
      sub(3, "Other", [toOutput(1, 3)]),
      sub(4, "Two paths", [toOutput(1, 1)], { RedundantSetID: 9 }),
      sub(5, "Two paths", [toOutput(1, 1)], { RedundantSetID: 9 }),
    ],
    states: [
      { id: 2, fine: 3, flags: 0, name: "Stage" },
      { id: 4, fine: 1, flags: 0, name: "Two paths" },
      { id: 3, fine: 0, flags: 0, name: "Other" },
    ],
  });
  assert.deepEqual(
    subscriptionsOf(p).map((s) => [s.id, s.name, s.redundant, s.on, s.map.length]),
    [
      [2, "Stage", false, true, 2],
      [3, "Other", false, false, 1],
      [4, "Two paths", true, true, 1],
    ],
  );
  assert.deepEqual(sendsOf(p), [{ id: 1, name: "A inputs", destination: "", inputs: [1, 2], fine: null }]);
});

test("a subscription's state says playing only while the engine says it receives", () => {
  const s = (fine, more = {}) => ({ name: "Stage", state: { fine, flags: 0, lastHeard: 0, ...more }, status: null });
  assert.equal(playerStatus(s(3), true).kind, "playing");
  for (const fine of [1, 2, 4, 5, 6, 7]) {
    const st = playerStatus(s(fine), true);
    assert.equal(st.kind, "nosound", `fine ${fine}`);
    assert.equal(st.words, "No sound arriving");
    assert.ok(st.reason.length > 0);
  }
  assert.match(playerStatus(s(1), true).reason, /not seen on the network/);
  assert.match(playerStatus(s(1, { lastHeard: 1797625169000 }), true).reason, /last heard/);
  assert.match(playerStatus(s(6), true).reason, /no sound device/);
  assert.equal(playerStatus(s(0), true).kind, "silent");
  assert.equal(playerStatus(null, true).kind, "silent");
});

test("a subscription the page cannot reach is unknown, never playing", () => {
  const s = { name: "Stage", state: { fine: 3, flags: 0, lastHeard: 0 }, status: null };
  const st = playerStatus(s, false);
  assert.equal(st.kind, "unknown");
  assert.equal(st.words, "State unknown");
});

test("without the extension, the standard state decides, and only Running plays", () => {
  const s = (State, ErrorCode = 0) => ({ name: "Stage", state: null, status: { State, ErrorCode } });
  assert.equal(playerStatus(s(4), true).kind, "playing");
  assert.equal(playerStatus(s(3), true).kind, "nosound");
  assert.equal(playerStatus(s(2), true).kind, "nosound");
  assert.equal(playerStatus(s(1), true).kind, "silent");
  assert.match(playerStatus(s(5, 1), true).reason, /two sources/);
  assert.match(playerStatus(s(5, 2), true).reason, /format/);
  assert.equal(playerStatus({ name: "x", state: null, status: null }, true).kind, "unknown");
});

// --- the view

function network() {
  const a = engine("ws://192.0.2.10:8080/", "Studio Mac", {
    served: true,
    endpoints: [send(1, "Studio Mac"), sub(2, "Desk PC")],
    states: [{ id: 2, fine: 3, flags: 16, name: "Desk PC", identity: "", lastHeard: 0, delay: 34 }],
    sendStates: [{ id: 1, fine: 1, flags: 0, name: "Studio Mac", uid: "", destination: "239.69.0.10:5004", sent: 0 }],
    streamsSeen: [
      {
        name: "Desk PC",
        origin: "192.0.2.11",
        sessionId: "1",
        host: "192.0.2.11",
        destination: "239.69.0.11:5004",
        channels: 2,
        encoding: "L24",
        sampleRate: 48000,
        packetTime: 1000,
        own: false,
      },
      {
        name: "Studio Mac",
        origin: "192.0.2.10",
        sessionId: "2",
        host: "192.0.2.10",
        destination: "239.69.0.10:5004",
        channels: 2,
        encoding: "L24",
        sampleRate: 48000,
        packetTime: 1000,
        own: true,
      },
      {
        name: "Mono mic",
        origin: "192.0.2.20",
        sessionId: "3",
        host: "192.0.2.20",
        destination: "239.69.0.20:5004",
        channels: 1,
        encoding: "L24",
        sampleRate: 48000,
        packetTime: 1000,
        own: false,
      },
    ],
  });
  const b = engine("ws://192.0.2.11:8080/", "Desk PC", {
    endpoints: [send(1, "Desk PC"), sub(3, "Studio Mac", [toOutput(2, 1)]), sub(4, "Gone away", [toOutput(1, 2)])],
    states: [
      { id: 3, fine: 3, flags: 0, name: "Studio Mac", identity: "", lastHeard: 0, delay: 34 },
      { id: 4, fine: 1, flags: 0, name: "Gone away", identity: "", lastHeard: 0, delay: 0 },
    ],
    sendStates: [{ id: 1, fine: 1, flags: 0, name: "Desk PC", uid: "", destination: "239.69.0.11:5004", sent: 0 }],
  });
  // One output only (a Pi on HDMI, say): still a receive, of one channel.
  const c = engine("ws://192.0.2.12:8080/", "Kitchen", { ports: [out(1, "HDMI")], endpoints: [], states: [] });
  const amp = { key: "ws://192.0.2.30:80/", reachable: false, identity: { name: "Amp", model: "Amp 4" }, isAnyway: false };
  return { a, b, c, amp };
}

test("the Send rows: each engine's streams under it (its inputs are no rows), then other devices' streams, then those not seen", () => {
  const { a, b, c, amp } = network();
  const v = buildView([c, b, amp, a]);
  assert.deepEqual(
    v.sends.map((d) => [d.name, d.groups.map((g) => `${g.name}:${g.channels.map((x) => x.label).join(",")}`)]),
    // D3: the served engine (Studio Mac) in the order of names, not first.
    [
      ["Desk PC", ["Desk PC:1,2"]],
      // An engine that sends nothing, and a device that is no engine, sending nothing: listed all the same.
      ["Kitchen", []],
      ["Studio Mac", ["Studio Mac:1,2"]],
      ["192.0.2.20", ["Mono mic:1"]],
      ["Amp", []],
      ["Not seen", ["Gone away:1"]],
    ],
  );
  assert.deepEqual(
    v.sends.map((d) => d.note),
    ["", "no sends", "", "", "no streams", ""], // D3
  );
  const studio = v.sends[2].groups[0]; // D3
  assert.equal(studio.detail, "2 ch L24 48 kHz");
  assert.match(studio.title, /sending/);
  assert.equal(v.sends[5].groups[0].missing, true);
  assert.match(v.sends[5].groups[0].title, /not seen on the network/);
  assert.deepEqual(
    v.others.map((o) => o.name),
    ["Amp"],
  );
});

test("the Receive columns: each engine's outputs only (a send's channels are picked in the device view)", () => {
  const { a, b, c, amp } = network();
  const v = buildView([c, b, amp, a]);
  assert.deepEqual(
    v.receives.map((d) => [d.name, d.blocks.map((blk) => `${blk.name}:${blk.channels.map((x) => x.label).join(",")}`)]),
    // D3
    [
      ["Desk PC", ["Out:Speakers L,Speakers R"]],
      ["Kitchen", ["Out:HDMI"]],
      ["Studio Mac", ["Out:Speakers L,Speakers R"]],
    ],
  );
  // No "+" column anywhere: nothing on the matrix adds a channel.
  assert.ok(v.receives.every((d) => d.blocks.every((b) => b.kind === "outputs" && b.channels.every((c) => c.label !== "+"))));
});

test("a route for each channel each output plays, of its subscription's state", () => {
  const { a, b, c } = network();
  const v = buildView([a, b, c]);
  assert.deepEqual(routeList(v), [
    ["Studio Mac 2", "Desk PC Speakers L", "playing"],
    ["Gone away 1", "Desk PC Speakers R", "nosound"],
    ["Desk PC 1", "Studio Mac Speakers L", "playing"],
    ["Desk PC 2", "Studio Mac Speakers R", "playing"],
  ]);
});

test("which cells can be routed: a stream's channel to any output, nothing else", () => {
  const stream = { kind: "stream", name: "S", channel: 1 };
  const input = { kind: "input", engine: "A", index: 1 };
  assert.equal(routable(stream, { kind: "output", engine: "A", index: 1 }), true);
  assert.equal(routable(stream, { kind: "send", engine: "A", sendId: 1, k: 1 }), false);
  assert.equal(routable(input, { kind: "send", engine: "A", sendId: 1, k: 1 }), false);
  assert.equal(routable(input, { kind: "output", engine: "A", index: 1 }), false);
});

test("of two streams of one name, the route goes to the one the subscription's description names", () => {
  const seen = (host, group) => ({
    name: "fedora",
    origin: host,
    sessionId: "1",
    host,
    destination: `${group}:5004`,
    channels: 2,
    encoding: "L24",
    sampleRate: 48000,
    packetTime: 1000,
    own: false,
  });
  const stored = new TextEncoder().encode(
    "anyway-route-stream 1\nname: fedora\n\nv=0\r\nc=IN IP4 239.69.0.11/32\r\nm=audio 5004 RTP/AVP 97\r\n",
  );
  const a = engine("ws://a/", "A", {
    ports: [out(1), out(2)],
    endpoints: [sub(2, "fedora", STEREO, { AdaptationData: Array.from(stored) })],
    states: [{ id: 2, fine: 3, flags: 0, name: "fedora", identity: "", lastHeard: 0, delay: 0 }],
    streamsSeen: [seen("192.0.2.10", "239.69.0.10"), seen("192.0.2.11", "239.69.0.11")],
  });
  const rowsOn = (v) => [...v.routes.keys()].map((k) => k.split("\u0001")[1]);
  assert.deepEqual(rowsOn(buildView([a])), ["fedora\u0000239.69.0.11:5004", "fedora\u0000239.69.0.11:5004"]);
  // With no description stored yet, the page cannot tell which: on the first, and said so.
  const b = { ...a, endpoints: [sub(2, "fedora")] };
  const vb = buildView([b]);
  assert.deepEqual(rowsOn(vb), ["fedora\u0000239.69.0.10:5004", "fedora\u0000239.69.0.10:5004"]);
  const [route] = [...[...vb.routes.values()][0].values()];
  assert.match(route.reason, /one of 2 streams named fedora/);
  // The engine's flag 64: another stream carries the name of the one it plays.
  const c = { ...a, states: [{ ...a.states[0], flags: 64 }] };
  assert.match([...[...buildView([c]).routes.values()][0].values()][0].reason, /another stream carries its name/);
});

test("a stream whose name another carries says so: an engine finds a stream by its name", () => {
  const seen = (host, group) => ({
    name: "fedora",
    origin: host,
    sessionId: "1",
    host,
    destination: `${group}:5004`,
    channels: 2,
    encoding: "L24",
    sampleRate: 48000,
    packetTime: 1000,
    own: false,
  });
  const a = engine("ws://a/", "A", { streamsSeen: [seen("192.0.2.10", "239.69.0.10"), seen("192.0.2.11", "239.69.0.11")] });
  const groups = buildView([a]).sends.flatMap((d) => d.groups).filter((g) => g.kind === "stream");
  assert.equal(groups.length, 2);
  for (const g of groups) {
    assert.equal(g.shared, true);
    assert.match(g.title, /another stream has this name/);
  }
  const one = buildView([engine("ws://a/", "A", { streamsSeen: [seen("192.0.2.10", "239.69.0.10")] })]);
  assert.equal(one.sends.flatMap((d) => d.groups).find((g) => g.kind === "stream").shared, false);
});

test("an engine the page has lost keeps its routes, drawn unknown, never playing, and is not ready", () => {
  const { a, b } = network();
  const lost = { ...b, reachable: false };
  const v = buildView([a, lost]);
  const d = v.receives.find((q) => q.key === b.key);
  assert.equal(d.reachable, false);
  assert.equal(d.ready, false);
  const toB = routeList(v).filter(([, to]) => to.startsWith("Desk PC "));
  assert.ok(toB.length > 0);
  for (const [, , kind] of toB) assert.equal(kind, "unknown");
});

test("a turned-off subscription's routes are drawn off, not playing", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Stage")],
    states: [{ id: 2, fine: 0, flags: 0, name: "Stage", identity: "", lastHeard: 0, delay: 0 }],
  });
  assert.deepEqual(
    routeList(buildView([p])).map((r) => r[2]),
    ["off", "off"],
  );
});

test("a stream played on more channels than it is known to have shows them all", () => {
  // Not seen (no channel count known): as many rows as its highest channel played.
  const p = engine("ws://a/", "A", { ports: [out(1), out(2), out(3)], endpoints: [sub(2, "Far", [toOutput(3, 1), toOutput(1, 3)])] });
  const g = buildView([p]).sends.find((d) => d.name === "Not seen").groups[0];
  assert.deepEqual(
    g.channels.map((c) => c.label),
    ["1", "2", "3"],
  );
  // One channel of it may feed several outputs.
  const q = engine("ws://a/", "A", { ports: [out(1), out(2)], endpoints: [sub(2, "Far", [toOutput(1, 1), toOutput(1, 2)])] });
  assert.deepEqual(
    routeList(buildView([q])).map((r) => r.slice(0, 2)),
    [
      ["Far 1", "A Out 1"],
      ["Far 1", "A Out 2"],
    ],
  );
});

test("an engine not read yet is not ready, and has no columns yet", () => {
  const p = engine("ws://a/", "A", { endpoints: null, ports: null, states: null });
  const v = buildView([p]);
  assert.equal(v.receives[0].ready, false);
  assert.deepEqual(v.receives[0].blocks, []);
});

test("a device whose model is not the engine's is no receive", () => {
  const p = engine("ws://a/", "A", { identity: { name: "A", model: "Something" }, isAnyway: false });
  const v = buildView([p]);
  assert.equal(v.receives.length, 0);
  assert.equal(v.others.length, 1);
});

test("a value the engine does not know is shown as a dash", () => {
  assert.equal(shown("unknown"), NONE);
  assert.equal(shown("unknown (not reachable)"), NONE);
  assert.equal(shown("+12 ns"), "+12 ns");
  assert.equal(NONE, "—");
});

// --- clocks

test("each clock field the engine does not know says unknown", () => {
  const rows = clockRows({
    domain: 0,
    role: 2,
    locked: false,
    known: 0,
    leader: { identity: "", priority1: 0, clockClass: 0, accuracy: 0, variance: 0 },
    own: { identity: "", priority1: 0, priority2: 0, clockClass: 0, accuracy: 0, variance: 0 },
    offsetNs: 0,
    jitterNs: 0,
    steadiness: 0,
    timestamping: 0,
  });
  const by = Object.fromEntries(rows.map((r) => [r.label, r.value]));
  assert.equal(by.Clock, "following, not locked yet, domain 0");
  for (const k of ["Follows", "Offset", "Jitter", "Steadiness", "Timestamping"]) assert.equal(by[k], "unknown", k);
});

test("a following clock says who it follows, its jitter and its timestamping", () => {
  const rows = clockRows({
    domain: 0,
    role: 2,
    locked: true,
    known: KNOWN.leaderIdentity | KNOWN.leaderQuality | KNOWN.jitter | KNOWN.timestamping | KNOWN.offset | KNOWN.steadiness,
    leader: { identity: "00-1D-C1-FF-FE-12-34-56", priority1: 128, clockClass: 6, accuracy: 0x21, variance: 0x4e5d },
    own: { identity: "", priority1: 0, priority2: 0, clockClass: 0, accuracy: 0, variance: 0 },
    offsetNs: -1500,
    jitterNs: 830,
    steadiness: 0x4e5d,
    timestamping: 2,
  });
  const by = Object.fromEntries(rows.map((r) => [r.label, r.value]));
  assert.equal(by.Clock, "following, locked, domain 0");
  assert.equal(by.Follows, "00-1D-C1-FF-FE-12-34-56 (priority1 128, class 6, accuracy 0x21, variance 0x4E5D)");
  assert.equal(by.Offset, "−1.5 µs");
  assert.equal(by.Jitter, "830 ns");
  assert.equal(by.Steadiness, "0x4E5D (offsetScaledLogVariance)");
  assert.equal(by.Timestamping, "hardware");
});

test("leading and alone are said; an engine not reached says unknown everywhere", () => {
  const base = {
    domain: 3,
    locked: true,
    known: 0,
    leader: { identity: "", priority1: 0, clockClass: 0, accuracy: 0, variance: 0 },
    own: { identity: "", priority1: 0, priority2: 0, clockClass: 0, accuracy: 0, variance: 0 },
    offsetNs: 0,
    jitterNs: 0,
    steadiness: 0,
    timestamping: 0,
  };
  const lead = Object.fromEntries(clockRows({ ...base, role: 1 }).map((r) => [r.label, r.value]));
  assert.equal(lead.Clock, "leading: it serves as a PTP master, domain 3");
  assert.equal(lead.Follows, "nobody: it leads");
  const alone = Object.fromEntries(clockRows({ ...base, role: 3 }).map((r) => [r.label, r.value]));
  assert.equal(alone.Clock, "alone: free-running (no leader), domain 3");
  const lost = clockRows({ ...base, role: 2 }, false);
  assert.ok(lost.every((r) => r.value.startsWith("unknown")));
});

/** A clock property as GetClock reads it: `own` serving with these, or null; `leader` followed. */
function clockOf({ id, own = null, settings = 250, leader = null, domain = 0 }) {
  const known =
    KNOWN.ownIdentity | (own ? KNOWN.ownDataset : 0) | (leader ? KNOWN.leaderIdentity | KNOWN.leaderQuality : 0);
  const [p1, cls, acc, v, p2] = own ?? [0, 0, 0, 0, 0];
  return {
    domain,
    role: leader ? 2 : 1,
    locked: true,
    known,
    leader: leader ?? { identity: "", priority1: 0, clockClass: 0, accuracy: 0, variance: 0 },
    own: { identity: id, priority1: p1, priority2: p2, clockClass: cls, accuracy: acc, variance: v },
    offsetNs: 0,
    jitterNs: 0,
    steadiness: 0,
    timestamping: 1,
    settings: { priority1: settings, priority2: 128, neverLead: false },
  };
}

const COMPUTER = [250, 248, 0xfe, 0xffff, 128];
const DANTE = { identity: "00-1D-C1-FF-FE-12-34-56", priority1: 249, clockClass: 248, accuracy: 0xfe, variance: 0xffff };

test("clocks are ranked as the best master clock algorithm ranks them, pins first", () => {
  const a = engine("ws://a/", "A", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-01", own: COMPUTER, leader: DANTE }) });
  const b = engine("ws://b/", "B", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-09", own: [1, 248, 0xfe, 0xffff, 128], settings: CLOCK_ROLE.primary }),
  });
  const c = engine("ws://c/", "C", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-05", own: [2, 248, 0xfe, 0xffff, 128], settings: CLOCK_ROLE.backup }),
  });
  const r = clockRanking([a, b, c]);
  // B (pinned primary) beats C (backup), both beat the Dante unit (249), which beats A (250),
  // whatever the identities.
  assert.deepEqual(
    r.ranked.map((x) => x.name),
    ["B", "C", "00-1D-C1-FF-FE-12-34-56", "A"],
  );
  assert.equal(r.total, 4);
  assert.equal(r.byEngine.get("ws://a/"), 4);
  assert.equal(r.others.length, 1);
  assert.match(r.others[0].hint, /Preferred Leader in Dante Controller/);
  assert.equal(clockRole(b.clock), "primary");
  assert.equal(clockRole(a.clock), "auto");
  const rows = Object.fromEntries(clockRankRows(b, r).map((x) => [x.label, x.value]));
  assert.equal(rows.Role, "pinned primary");
  assert.equal(rows.Rank, "1 of 4 clocks seen in domain 0");
  assert.equal(rows.Quality, "class 248, accuracy 0xFE, variance 0xFFFF (priority1 1, priority2 128)");
  // In the view: the engines' clocks, then the other clock, with how to set it by hand.
  const v = buildView([a, b, c]);
  assert.deepEqual(
    v.clocks.map((x) => x.name),
    ["A", "B", "C", "Other clock 00-1D-C1-FF-FE-12-34-56"],
  );
  assert.equal(v.clocks[3].settable, false);
  assert.equal(v.clocks[1].role, "primary");
});

test("the Leader is the grandmaster the engines follow; a clock that serves beside it is a Rival", () => {
  // A bench as it was seen: a Dante unit leads at 249; one Pi follows it; a laptop that hears no
  // PTP (its firewall drops UDP 319-320) serves at 250 beside it; another Pi follows only.
  const laptop = engine("ws://laptop/", "Laptop", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-01", own: COMPUTER }) });
  const pi2 = engine("ws://pi2/", "Pi B", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-02", own: [250, 248, 0xfe, 0x5fae, 128], leader: DANTE }),
  });
  const pi1 = engine("ws://pi1/", "Pi A", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-03", leader: DANTE }) });
  const r = clockRanking([laptop, pi2, pi1]);
  assert.deepEqual(r.leaders.get(0), { identity: DANTE.identity, name: DANTE.identity, rank: 1, followers: ["Pi B", "Pi A"] });
  const lap = clockSummary(laptop, r);
  assert.equal(lap.state, "Rival");
  assert.equal(lap.rank, "3/3");
  assert.match(lap.warning, /^A second master in domain 0: Pi B, Pi A follow 00-1D-C1-FF-FE-12-34-56 \(rank 1\), the grandmaster/);
  assert.match(lap.warning, /UDP 319 and 320/);
  assert.equal(clockSummary(pi2, r).state, "Follower");
  assert.equal(clockSummary(pi2, r).rank, "2/3");
  // A clock that only follows has no dataset to rank.
  assert.deepEqual(clockSummary(pi1, r), { state: "Follower", offset: NONE, rank: NONE, warning: "" });
  // The Dante unit, which the engines follow, is the Leader, at rank 1 of 3 (trusted here: not
  // found by DNS-SD, it would be an unknown leader).
  const v = buildView([laptop, pi2, pi1], { knownLeaders: new Set([DANTE.identity]) });
  const dante = v.clocks.find((c) => c.key === `clock:${DANTE.identity}`);
  assert.deepEqual(dante.summary, { state: "Leader", offset: NONE, rank: "1/3", warning: "" });
  // In the laptop's view too.
  assert.ok(clockRankRows(laptop, r).some((x) => x.label === "Warning" && /second master/.test(x.value)));
  // Once the laptop hears the network it follows the Dante unit, and is no rival.
  const heard = engine("ws://laptop/", "Laptop", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-01", own: COMPUTER, leader: DANTE }) });
  const r2 = clockRanking([heard, pi2, pi1]);
  assert.equal(clockSummary(heard, r2).state, "Follower");
  // An engine that serves and that the others follow is the Leader, at rank 1.
  const lead = engine("ws://pi2/", "Pi B", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-02", own: [128, 248, 0xfe, 0xffff, 128] }) });
  const follow = (leader) => engine("ws://pi1/", "Pi A", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-03", leader }) });
  const r3 = clockRanking([lead, follow({ identity: "02-00-00-FF-FE-00-00-02", priority1: 128, clockClass: 248, accuracy: 0xfe, variance: 0xffff })]);
  assert.deepEqual(clockSummary(lead, r3), { state: "Leader", offset: NONE, rank: "1/1", warning: "" });
  // Two that serve and none followed: the better ranked leads, the other is a Rival.
  const r4 = clockRanking([laptop, lead]);
  assert.equal(clockSummary(lead, r4).state, "Leader");
  assert.equal(clockSummary(laptop, r4).state, "Rival");
  // A clock whose own identity is not known is not said to be a rival.
  const unknown = { ...laptop, clock: { ...laptop.clock, known: laptop.clock.known & ~KNOWN.ownIdentity } };
  assert.equal(clockSummary(unknown, r).state, "Leader");
});

test("a clock's row has no details of its own: its name opens its view, which has them all", () => {
  // The Clocks rows have no "+": each detail the overview's clock item holds is in the view its
  // name opens (an engine's device view; the role there is its select, not a row).
  const a = engine("ws://a/", "A", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-01", own: COMPUTER, leader: DANTE }) });
  const b = engine("ws://b/", "B", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-09", own: [1, 248, 0xfe, 0xffff, 128], settings: CLOCK_ROLE.primary }),
  });
  const v = buildView([a, b]);
  for (const p of [a, b]) {
    const item = v.clocks.find((c) => c.key === p.key);
    const detail = engineDetail([a, b], p.key).clock.rows.map((r) => `${r.label}: ${r.value}`);
    const overview = item.rows.filter((r) => r.label !== "Role").map((r) => `${r.label}: ${r.value}`);
    assert.ok(overview.length >= 5, overview.join("; "));
    for (const row of overview) assert.ok(detail.includes(row), `${p.key} ${row} is in its view`);
  }
});

test("among clocks alike the true quality decides, then the identity", () => {
  const better = engine("ws://a/", "A", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-09", own: [250, 248, 0xfe, 0x4000, 128] }) });
  const worse = engine("ws://b/", "B", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-01", own: COMPUTER }) });
  assert.deepEqual(
    clockRanking([worse, better]).ranked.map((x) => x.name),
    ["A", "B"],
  );
  // An appliance at 128 that is no engine leads every automatic engine.
  const appliance = { identity: "D8-3A-DD-FF-FE-00-00-01", priority1: 128, clockClass: 248, accuracy: 0xfe, variance: 0xffff };
  const following = engine("ws://c/", "C", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-03", own: COMPUTER, leader: appliance }) });
  const r = clockRanking([following]);
  assert.equal(r.ranked[0].identity, appliance.identity);
  assert.match(r.others[0].hint, /PTP_PRIORITY1 in its site.env/);
});

test("a role kept but not yet in force, two primaries and a hand-set pin are said", () => {
  // Kept as primary, still announcing 250 (its clock starts in the role next time).
  const a = engine("ws://a/", "A", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-01", own: COMPUTER, settings: 1 }) });
  const b = engine("ws://b/", "B", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-02", own: [1, 248, 0xfe, 0xffff, 128], settings: 1 }),
  });
  const r = clockRanking([a, b]);
  const rows = clockRankRows(a, r);
  const role = rows.find((x) => x.label === "Role").value;
  assert.match(role, /^pinned primary; its clock still announces priority1 250: the role is taken once its clock has locked/);
  const warnings = rows.filter((x) => x.label === "Warning").map((x) => x.value);
  assert.equal(warnings.length, 2);
  assert.match(warnings[0], /A and B are both pinned primary/);
  // Both serve, and B ranks first: A is a second master.
  assert.match(warnings[1], /^A second master in domain 0: B leads \(rank 1\)/);
  // A Dante unit set as Preferred Leader by hand, announcing 1 (UNVERIFIED value), beside a pin.
  const dante = { ...DANTE, priority1: 1 };
  const c = engine("ws://c/", "C", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-03", own: [2, 248, 0xfe, 0xffff, 128], settings: 2, leader: dante }),
  });
  const w = clockRankRows(c, clockRanking([c])).filter((x) => x.label === "Warning");
  assert.equal(w.length, 1);
  assert.match(w[0].value, /announces priority1 1, as a pinned clock does/);
  // An engine that only follows has no rank of its own.
  const follower = engine("ws://d/", "D", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-04", leader: DANTE }) });
  const fr = Object.fromEntries(clockRankRows(follower, clockRanking([follower])).map((x) => [x.label, x.value]));
  assert.match(fr.Rank, /^unknown/);
  assert.equal(fr.Quality, "unknown");
});

test("nanoseconds are said in a fitting unit", () => {
  assert.equal(formatNs(0), "0 ns");
  assert.equal(formatNs(999), "999 ns");
  assert.equal(formatNs(1500), "1.5 µs");
  assert.equal(formatNs(2_500_000, true), "+2.5 ms");
  assert.equal(formatNs(-3_000_000_000, true), "−3.00 s");
  assert.equal(formatNs(undefined), "unknown");
});

// --- routing, one channel at a time

const ops = (plan) => plan.ops.map((o) => [o.method, o.args[0] && o.args[0].IDInternal === 0 ? "new" : o.args[0]]);

test("a route to an engine with no subscription to the stream adds one, with that channel alone, turned on", () => {
  const plan = routePlan(engine("ws://a/", "A", { endpoints: [send(1, "A")] }), { name: "Desk PC", channel: 2, output: 1 }, true);
  assert.equal(plan.ops.length, 1);
  const [op] = plan.ops;
  assert.equal(op.method, "AddEndpoint");
  const [ep, initial] = op.args;
  assert.equal(initial, "Running");
  assert.equal(ep.Direction, 1);
  assert.deepEqual(ep.ChannelMap, [toOutput(2, 1)]);
  assert.deepEqual(parseAdaptation(ep.AdaptationData), { kind: "stream", name: "Desk PC", identity: "", destination: "" });
});

test("a route from a stream the engine has already joins its subscription's map", () => {
  const p = engine("ws://a/", "A", { ports: [out(1), out(2), out(3)], endpoints: [sub(2, "Desk", [toOutput(1, 1)])] });
  const plan = routePlan(p, { name: "Desk", channel: 2, output: 3 }, true);
  assert.deepEqual(plan.ops, [{ method: "SetEndpointChannelMap", args: [2, [toOutput(1, 1), toOutput(2, 3)]] }]);
  // A turned-off one is turned on too.
  const off = { ...p, states: [{ id: 2, fine: 0, flags: 0, name: "Desk" }] };
  assert.deepEqual(ops(routePlan(off, { name: "Desk", channel: 2, output: 3 }, true)), [
    ["SetEndpointChannelMap", 2],
    ["ApplyEndpointCommand", 2],
  ]);
});

test("a route to an output another stream plays takes it: the other loses it, and is removed when that was its last", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Old", [toOutput(1, 1), toOutput(2, 2)]), sub(3, "Lone", [toOutput(1, 3)])],
    ports: [out(1), out(2), out(3)],
  });
  const plan = routePlan(p, { name: "New", channel: 1, output: 1 }, true);
  // The new route first, so the output is silent no longer than the engine takes.
  assert.deepEqual(ops(plan), [
    ["AddEndpoint", "new"],
    ["SetEndpointChannelMap", 2],
  ]);
  assert.deepEqual(plan.ops[1].args[1], [toOutput(2, 2)]);
  assert.deepEqual(ops(routePlan(p, { name: "New", channel: 1, output: 3 }, true)), [
    ["AddEndpoint", "new"],
    ["DeleteEndpoint", 3],
  ]);
  // Another channel of the same stream on that output: its own map changes, nothing else.
  assert.deepEqual(routePlan(p, { name: "Old", channel: 2, output: 1 }, true).ops, [
    { method: "SetEndpointChannelMap", args: [2, [toOutput(2, 2), toOutput(2, 1)]] },
  ]);
  // Already so: nothing to do.
  assert.deepEqual(routePlan(p, { name: "Old", channel: 1, output: 1 }, true).ops, []);
});

test("a route turned off takes its entry out, and removes a subscription left with no output", () => {
  const p = engine("ws://a/", "A", { endpoints: [sub(2, "Desk"), sub(3, "Lone", [toOutput(1, 3)])], ports: [out(1), out(2), out(3)] });
  assert.deepEqual(routePlan(p, { name: "Desk", channel: 1, output: 1 }, false).ops, [
    { method: "SetEndpointChannelMap", args: [2, [toOutput(2, 2)]] },
  ]);
  assert.deepEqual(routePlan(p, { name: "Lone", channel: 1, output: 3 }, false).ops, [{ method: "DeleteEndpoint", args: [3] }]);
  assert.match(routePlan(p, { name: "Desk", channel: 2, output: 1 }, false).error, /not there/);
});

test("of two paths, the first is planned for, and a two-path subscription keeps its second path", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Two", STEREO, { RedundantSetID: 4 }), sub(3, "Two", STEREO, { RedundantSetID: 4 })],
  });
  assert.deepEqual(routePlan(p, { name: "Two", channel: 1, output: 2 }, true).ops, [
    { method: "SetEndpointChannelMap", args: [2, [toOutput(1, 1), toOutput(1, 2)]] },
  ]);
});

test("a two-path subscription is changed and removed by its first path's ID, both paths with it", () => {
  // The engine keeps one map for both paths, and DeleteEndpoint on the subscription's ID
  // removes both (a second path's ID removes that path only).
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Two", [toOutput(1, 1)], { RedundantSetID: 4 }), sub(3, "Two", [toOutput(1, 1)], { RedundantSetID: 4 })],
  });
  assert.deepEqual(routePlan(p, { name: "Two", channel: 1, output: 1 }, false).ops, [{ method: "DeleteEndpoint", args: [2] }]);
  assert.deepEqual(ops(routePlan(p, { name: "Other", channel: 1, output: 1 }, true)), [
    ["AddEndpoint", "new"],
    ["DeleteEndpoint", 2],
  ]);
});

test("a stream whose name holds the characters the page's keys are made with keeps its own rows and routes", () => {
  const odd = "a\u0001b\u0003c\u0000d";
  const p = engine("ws://a/", "A", { endpoints: [sub(2, odd, [toOutput(2, 1)])] });
  const v = buildView([p]);
  const g = v.sends.find((d) => d.name === "Not seen").groups[0];
  assert.equal(g.name, odd);
  assert.deepEqual(
    routeList(v).map((r) => r.slice(0, 2)),
    [[`${odd} 2`, "A Speakers L"]],
  );
  assert.equal(g.channels[1].row.name, odd);
});

test("an engine not read yet, or being read again, is not planned for", () => {
  const r = { name: "S", channel: 1, output: 1 };
  assert.match(routePlan(engine("ws://a/", "A", { endpoints: null }), r, true).error, /not been read yet/);
  assert.match(pickPlan(engine("ws://a/", "A", { endpoints: null }), 1, 1, 1).error, /not been read yet/);
  const stale = engine("ws://a/", "A", { endpoints: [sub(2, "Old")], endpointsStale: true });
  assert.match(routePlan(stale, r, true).error, /being read again/);
  assert.match(pickPlan(stale, 1, 1, 1).error, /being read again/);
});

test("a route the engine would refuse is not tried", () => {
  assert.match(routePlan(engine("ws://a/", "A"), { name: "a\tb", channel: 1, output: 1 }, true).error, /control character/);
  assert.match(routePlan(engine("ws://a/", "A"), { name: "S", channel: 1, output: 3 }, true).error, /no such output/);
  assert.match(routePlan(engine("ws://a/", "A"), { name: "S", channel: 0, output: 1 }, true).error, /no such channel/);
  assert.match(routePlan(engine("ws://a/", "A"), { name: "S", channel: 65, output: 1 }, true).error, /no such channel/);
});

test("a route leaves subscriptions that play on no output alone: the page cannot tell whose they are", () => {
  const p = engine("ws://a/", "A", { endpoints: [sub(5, "Stray", []), sub(6, "New", [])] });
  // One to the same stream with no output yet is joined, not doubled.
  assert.deepEqual(ops(routePlan(p, { name: "New", channel: 1, output: 1 }, true)), [["SetEndpointChannelMap", 6]]);
  assert.deepEqual(ops(routePlan(p, { name: "Other", channel: 1, output: 1 }, true)), [["AddEndpoint", "new"]]);
});

test("an input picked for a send's channel replaces the one it carried; one past the last adds a channel", () => {
  const p = engine("ws://a/", "A", { endpoints: [send(1, "A", [1, 2])] });
  assert.deepEqual(pickPlan(p, 1, 2, 1).ops, [{ method: "SetEndpointChannelMap", args: [1, [fromInput(1, 1), fromInput(2, 1)]] }]);
  assert.deepEqual(pickPlan(p, 1, 3, 2).ops, [
    { method: "SetEndpointChannelMap", args: [1, [fromInput(1, 1), fromInput(2, 2), fromInput(3, 2)]] },
  ]);
  assert.deepEqual(pickPlan(p, 1, 1, 1).ops, []);
  assert.match(pickPlan(p, 1, 4, 1).error, /no such channel/);
  assert.match(pickPlan(p, 1, 1, 3).error, /no such input/);
  assert.match(pickPlan(p, 9, 1, 1).error, /send is gone/);
  const full = engine("ws://a/", "A", { endpoints: [send(1, "A", [1, 2, 1, 2, 1, 2, 1, 2])] });
  assert.match(pickPlan(full, 1, 9, 1).error, /at most 8/);
});

test("a plan is shown once the engine's map holds the same entries, in any order", () => {
  const eps = [sub(2, "Desk", [toOutput(2, 2), toOutput(1, 1)])];
  const op = { method: "SetEndpointChannelMap", args: [2, [toOutput(1, 1), toOutput(2, 2)]] };
  assert.equal(planShown(eps, [op], new Set([2])), true);
  assert.equal(planShown(eps, [{ ...op, args: [2, [toOutput(1, 1)]] }], new Set([2])), false);
  assert.equal(mapKey([toOutput(1, 1), toOutput(2, 2)]), mapKey([toOutput(2, 2), toOutput(1, 1)]));
});

// --- the rest

test("engines named in the address are ws: URLs on the local network only, each once", () => {
  assert.deepEqual(
    extraEngines(
      "?engine=ws://127.0.0.2:8080/&engine=http://127.0.0.3/&engine=ws://127.0.0.2:8080/&engine=nonsense&engine=ws://u:p@127.0.0.4/&engine=ws://203.0.113.9:8080/",
    ),
    { urls: ["ws://127.0.0.2:8080/"], ignored: ["ws://203.0.113.9:8080/"] },
  );
  assert.deepEqual(extraEngines(""), { urls: [], ignored: [] });
});

test("a refusal says why in words", () => {
  assert.equal(refusalText("the device answered BufferOverflow"), "the engine has no room for another subscription");
  assert.equal(refusalText("something odd"), "something odd");
  assert.equal(refusalText(undefined), "it failed");
});

// --- how well a stream plays: the transport object's counter sets

// A receiver's counter set as anyway-control-web gives GetEndpointCounterSet's output: IDs 1
// lost packets, 2 late packets, 3 gaps played, 4 resyncs. The resyncs are those of two real
// reads (of the withdrawn GetCounters) 2 s apart, from an engine on this computer playing
// another engine's send there, each on its own clock (a null sound device): it resyncs over
// and over.
const counterSet = (c) => ({
  ID: [0, 0, 0, 2],
  Counters: [
    ["Lost packets", c.lost],
    ["Late packets", c.late],
    ["Gaps played", c.gaps],
    ["Resyncs", c.resyncs],
  ].map(([Role, v], i) => ({ ID: i + 1, Value: v ?? 0, InitialValue: 0, Role, Notifiers: [] })),
});
const COUNTS_1 = [readCounterSet(2, counterSet({ resyncs: 790 }))];
const COUNTS_2 = [readCounterSet(2, counterSet({ resyncs: 1230 }))];

test("a counter set is read by counter ID", () => {
  const set = counterSet({ lost: 3, late: 1, gaps: 5, resyncs: 790 });
  set.Counters.reverse();
  assert.deepEqual(readCounterSet(2, set), { id: 2, lost: 3, late: 1, gaps: 5, resyncs: 790 });
  // A counter it lacks reads 0; a value past 2^53 comes as text.
  assert.deepEqual(readCounterSet(4, { ID: [], Counters: [{ ID: 4, Value: "9007199254740993" }] }), {
    id: 4,
    lost: 0,
    late: 0,
    gaps: 0,
    resyncs: 9007199254740992,
  });
  assert.deepEqual(readCounterSet(5, null), { id: 5, lost: 0, late: 0, gaps: 0, resyncs: 0 });
});

test("the counts that rose between two reads are the rise, per subscription", () => {
  const rises = counterRises(COUNTS_1, COUNTS_2, 2000);
  const r = rises.get(2);
  assert.equal(r.resyncs, 1230 - 790);
  assert.equal(r.lost, 0);
  assert.equal(r.gaps, 0);
  assert.equal(r.ms, 2000);
  assert.equal(r.dropping, true);
  // A subscription with no read before it is not judged; nor one whose counts fell (reset, or
  // the stream joined again).
  assert.equal(counterRises([], COUNTS_2, 2000).size, 0);
  assert.equal(counterRises(COUNTS_2, COUNTS_1, 2000).size, 0);
});

test("the window's rises add up read by read, a reset losing only its own interval", () => {
  const at = (t, resyncs, gaps = 0) => ({ at: t, entries: [{ id: 2, lost: 0, late: 0, gaps, resyncs }] });
  const w = windowRises([at(0, 5), at(2000, 7), at(4000, 1), at(6000, 2, 4)]);
  assert.deepEqual(w.get(2), { resyncs: 3, lost: 0, gaps: 4, ms: 4000 });
});

test("with dropouts: any resync, or gaps, or lost and late packets past the threshold", () => {
  const entry = (more) => ({ id: 7, lost: 0, late: 0, gaps: 0, resyncs: 0, ...more });
  const rise = (more) => counterRises([entry({})], [entry(more)], 2000).get(7);
  assert.equal(rise({}).dropping, false);
  assert.equal(rise({ resyncs: DROPOUT_RULE.resyncs }).dropping, true);
  assert.equal(rise({ gaps: DROPOUT_RULE.gaps - 1 }).dropping, false);
  assert.equal(rise({ gaps: DROPOUT_RULE.gaps }).dropping, true);
  assert.equal(rise({ lost: DROPOUT_RULE.lostOrLate - 1 }).dropping, false);
  assert.equal(rise({ lost: DROPOUT_RULE.lostOrLate - 2, late: 2 }).dropping, true);
  assert.equal(rise({ lost: DROPOUT_RULE.lostOrLate - 2, late: 2 }).lost, DROPOUT_RULE.lostOrLate);
});

// Its counts read twice, 2 s apart, as a Peer holds them: the reads (which the core judges the
// route from) and what rose between them.
const kitchen = (before, after) =>
  engine("ws://a/", "A", {
    endpoints: [sub(2, "Kitchen line")],
    states: [{ id: 2, fine: 3, flags: 16, name: "Kitchen line", identity: "", lastHeard: 0, delay: 34 }],
    streamsSeen: [
      {
        name: "Kitchen line",
        origin: "192.0.2.11",
        sessionId: "1",
        host: "192.0.2.11",
        destination: "239.69.0.11:5004",
        channels: 2,
        encoding: "L24",
        sampleRate: 48000,
        packetTime: 1000,
        own: false,
      },
    ],
    counterReads: [
      { at: 0, entries: before },
      { at: 2000, entries: after },
    ],
    rises: counterRises(before, after, 2000),
  });

test("a route whose stream has dropouts says so with the count, and is not drawn as a clean one", () => {
  const v = buildView([kitchen(COUNTS_1, COUNTS_2)]);
  const routes = [...v.routes.values()].flatMap((m) => [...m.values()]);
  assert.deepEqual(
    routes.map((r) => r.kind),
    ["dropouts", "dropouts"],
  );
  // The page has read for 2 s only: it says so, not "the last minute".
  assert.equal(routes[0].words, "Playing with dropouts · 440 in the last 2 s");
  assert.equal(routes[0].reason, "Kitchen line: 440 resyncs");
  // The same stream with steady counts plays.
  const calm = buildView([kitchen(COUNTS_2, COUNTS_2)]);
  assert.equal([...[...calm.routes.values()][0].values()][0].kind, "playing");
});

test("the count beside it is the last minute's, each counter in words", () => {
  const last = { resyncs: 1, lost: 0, gaps: 0, ms: 2000, dropping: true };
  const minute = { resyncs: 4, lost: 8, gaps: 1, ms: 60000 };
  const st = playerStatus({ name: "Desk", state: { fine: 3 }, status: null, rise: { ...last, minute } }, true);
  assert.equal(st.kind, "dropouts");
  assert.equal(st.words, "Playing with dropouts · 13 in the last minute");
  assert.equal(st.reason, "Desk: 4 resyncs, 8 packets lost, 1 gap played");
  const one = playerStatus(
    { name: "Desk", state: { fine: 3 }, status: null, rise: { ...last, minute: { resyncs: 1, lost: 1, gaps: 0, ms: 60000 } } },
    true,
  );
  assert.equal(one.reason, "Desk: 1 resync, 1 packet lost");
  // Counts that rose earlier in the minute but not in the last read: still with dropouts, so
  // that a resync every few seconds does not make it flicker.
  const held = playerStatus({ name: "Desk", state: { fine: 3 }, status: null, rise: { ...last, dropping: false, minute } }, true);
  assert.equal(held.kind, "dropouts");
  assert.equal(held.words, "Playing with dropouts · 13 in the last minute");
  // A minute that no longer meets the rule (a few lost packets only): playing again.
  const few = { resyncs: 0, lost: DROPOUT_RULE.lostOrLate - 1, gaps: 0, ms: 60000 };
  const calm = playerStatus({ name: "Desk", state: { fine: 3 }, status: null, rise: { ...last, dropping: false, minute: few } }, true);
  assert.equal(calm.kind, "playing");
  // Gaps, and lost or late packets, are judged per read (ten in 2 s), not over the minute: fifty
  // scattered over a minute are seldom heard.
  const scattered = { resyncs: 0, lost: 50, gaps: 50, ms: 60000 };
  assert.equal(
    playerStatus({ name: "Desk", state: { fine: 3 }, status: null, rise: { ...last, dropping: false, minute: scattered } }, true).kind,
    "playing",
  );
  const clean = { resyncs: 0, lost: 0, gaps: 0, ms: 60000 };
  assert.equal(
    playerStatus({ name: "Desk", state: { fine: 3 }, status: null, rise: { ...last, dropping: false, minute: clean } }, true).kind,
    "playing",
  );
  // Only a receiving subscription is judged by its counts.
  assert.equal(playerStatus({ name: "x", state: { fine: 1, lastHeard: 0 }, status: null, rise: last }, true).kind, "nosound");
});

test("a name holding markup is kept as text, and the page writes no markup from data", async () => {
  const name = '<img src=x onerror="alert(1)"><b>Desk</b>';
  const p = engine("ws://a/", name, {
    endpoints: [sub(2, name)],
    states: [{ id: 2, fine: 3, flags: 0, name, identity: "", lastHeard: 0, delay: 0 }],
  });
  const v = buildView([p]);
  assert.equal(v.receives[0].name, name);
  assert.equal(v.sends.find((d) => d.name === "Not seen").groups[0].name, name);
  const { readFile } = await import("node:fs/promises");
  const source = await readFile(new URL("../page.mjs", import.meta.url), "utf8");
  assert.doesNotMatch(source, /innerHTML|outerHTML|insertAdjacentHTML|document\.write|createContextualFragment/);
});

test("a clock in one row: its state in a word, its offset, its rank in its domain", () => {
  const ranking = {
    ranked: [{ domain: 0, name: "Best", identity: "02-00-00-FF-FE-00-00-0B", rank: 1 }],
    byEngine: new Map([["ws://a/", 2]]),
    totals: new Map([[0, 3]]),
    total: 3,
    warnings: new Map([["ws://a/", ["two pins"]]]),
  };
  const clock = { role: 2, locked: true, domain: 0, known: KNOWN.offset, offsetNs: 412 };
  const p = { key: "ws://a/", reachable: true, clock };
  assert.deepEqual(clockSummary(p, ranking), { state: "Follower", offset: "+412 ns", rank: "2/3", warning: "two pins" });
  assert.equal(clockSummary({ ...p, clock: { ...clock, locked: false } }, ranking).state, "Locking");
  // A leader's offset is no measure of anything: a dash.
  assert.deepEqual(clockSummary({ ...p, clock: { ...clock, role: 1 } }, ranking).offset, NONE);
  assert.equal(clockSummary({ ...p, clock: { ...clock, role: 3 } }, ranking).state, "Free-run");
  assert.deepEqual(clockSummary({ ...p, reachable: false }, ranking), { state: NONE, offset: NONE, rank: NONE, warning: "" });
  assert.equal(clockSummary({ ...p, key: "ws://b/", clock: { ...clock, known: 0 } }, ranking).offset, NONE);
  assert.equal(clockSummary({ ...p, key: "ws://b/" }, ranking).rank, NONE);
});

test("subscriptions that play on no output are counted on their engine, and removed only when asked", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Old"), sub(5, "Stray", []), sub(6, "Stray 2", []), sub(7, "Zone 2", [toOutput(1, 3)])],
  });
  const v = buildView([p]);
  assert.deepEqual(v.receives[0].orphans, [5, 6]);
  // The plan removes those named that still play on no output, and nothing else.
  assert.deepEqual(orphanPlan(p, [5, 6, 2, 7]).ops, [
    { method: "DeleteEndpoint", args: [5] },
    { method: "DeleteEndpoint", args: [6] },
  ]);
  const mapped = { ...p, endpoints: [sub(2, "Old"), sub(5, "Stray")] };
  assert.match(orphanPlan(mapped, [5]).error, /none of them/);
  assert.deepEqual(buildView([engine("ws://a/", "A", { endpoints: [sub(2, "Old")] })]).receives[0].orphans, []);
});

// --- health, alerts and events

const writeLink = (w, l) =>
  w
    .u32(l.id)
    .u8(l.grade)
    .u16(l.known ?? 0)
    .u64(l.lost ?? 0)
    .u64(l.late ?? 0)
    .u64(l.resyncs ?? 0)
    .u64(l.missingSeconds ?? 0)
    .f32(l.headroomMs ?? 0)
    .u64(l.missingTotal ?? 0);

test("the health, alerts and events are read as the engine writes them", () => {
  const health = new Writer()
    .u16(1 | 4)
    .i64(31_000)
    .i64(0)
    .i64(0)
    .i64(400)
    .i64(900)
    .u64(2)
    .list([{ id: 3, grade: 2, known: 1, lost: 7, headroomMs: 1.5 }], writeLink)
    .bytes();
  const h = decodeAnswer(health, ENGINE.health.read);
  assert.equal(h.pathDelayNs, 31_000);
  assert.equal(h.leaderChanges, 2);
  assert.deepEqual(h.links[0], {
    id: 3,
    grade: 2,
    known: 1,
    lost: 7,
    late: 0,
    resyncs: 0,
    missingSeconds: 0,
    headroomMs: 1.5,
    missingTotal: 0,
  });
  // A time: negative, seconds, nanoseconds, then its source (2 the system clock, Unix time).
  const time = (w, seconds, ns = 0, source = 2) => w.bool(false).u64(seconds).u32(ns).u8(source);
  const alerts = new Writer()
    .list([1], (w) => time(w.u64(4).u8(3).u8(2).u32(3), 1_700_000_000, 250_000_000).string("silence: no packets"))
    .bytes();
  assert.deepEqual(decodeAnswer(alerts, ENGINE.alerts.read), [
    { seq: 4, kind: 3, level: 2, id: 3, since: 1_700_000_000_250, text: "silence: no packets" },
  ]);
  const source = (w, s) => w.u8(s.kind).string(s.principal).string(s.name).u8(s.via).string(s.peer);
  const ctl = { kind: 2, principal: "", name: "", via: 2, peer: "192.0.2.7:51000" };
  const events = new Writer()
    .u32(40)
    .u32(6)
    .list([1], (w) => source(time(w.u64(9), 1_700_000_000).u8(1).u16(3).u32(3), ctl).string("subscription \"Desk\": added"))
    .bytes();
  const page = decodeAnswer(events, readPage(ENGINE.events.read));
  assert.equal(page.total, 40);
  assert.equal(page.generation, 6);
  const e = page.items[0];
  assert.deepEqual(e.source, ctl);
  assert.equal(e.time, 1_700_000_000_000);
  assert.equal(e.kind, 3);
  assert.equal(e.version, 1);
  // A paged method takes (start, count); events ask one page of EVENTS_SHOWN, the newest.
  assert.deepEqual([...pageParams(0, ENGINE.events.pageSize)], [0, 0, 0, 0, 0, EVENTS_SHOWN]);
  assert.deepEqual([...pageParams(65536 + 64)], [0, 1, 0, 64, 0, 64]);
  assert.equal(ENGINE.events.pages, 1);
  // The Alerts property (AnywayEngine 3.4), raised.
  const raised = new Writer().u16(3).u16(4).bytes().concat(alerts);
  const d = decodePropertyChanged(raised, ENGINE);
  assert.equal(d.key, "alerts");
  assert.equal(d.value[0].text, "silence: no packets");
});

test("a time is read as ms since 1970 by its source, and a source as its name or its kind", () => {
  const t = (negative, seconds, ns, src) => {
    const w = new Writer().list([1], (x) => x.u64(1).u8(1).u8(1).u32(0).bool(negative).u64(seconds).u32(ns).u8(src).string(""));
    return decodeAnswer(w.bytes(), ENGINE.alerts.read)[0].since;
  };
  assert.equal(t(false, 1_700_000_000, 5_000_000, 2), 1_700_000_000_005);
  // PTP time is TAI: the page shows UTC.
  assert.equal(t(false, 1_700_000_000 + TAI_UTC_S, 0, 1), 1_700_000_000_000);
  // Not set, or negative: not known.
  assert.equal(t(false, 1_700_000_000, 0, 0), 0);
  assert.equal(t(true, 5, 0, 2), 0);
  assert.equal(sourceText({ kind: 3, principal: "ab", name: "Studio iPad", via: 2, peer: "" }), "Studio iPad");
  assert.equal(sourceText({ kind: 2, principal: "", name: "", via: 2, peer: "192.0.2.7:1" }), "anonymous");
  assert.equal(sourceText({ kind: 0, principal: "", name: "", via: 0, peer: "" }), "the device");
  assert.equal(sourceText({ kind: 99, principal: "", name: "", via: 0, peer: "" }), "source 99");
});

test("a device found and the device's facts are read, the device ID as 32 hex digits", () => {
  const aid = Array.from({ length: 16 }, (_, i) => i * 17);
  const w = new Writer().list([1], (x) => {
    x.string("Desk").string("ws://192.0.2.5:65001/").string("192.0.2.5:65000");
    for (const b of aid) x.u8(b);
    x.u32(0b11011);
  });
  const page = new Writer().u32(1).u32(3).bytes().concat(w.bytes());
  const found = decodeAnswer(page, readPage(ENGINE.devicesFound.read));
  assert.deepEqual(found, {
    total: 1,
    generation: 3,
    items: [
      {
        name: "Desk",
        wsUrl: "ws://192.0.2.5:65001/",
        address: "192.0.2.5:65000",
        aid: "00112233445566778899aabbccddeeff",
        caps: 0b11011,
      },
    ],
  });
  const info = new Writer().u16(1);
  for (let i = 0; i < 16; i++) info.u8(0);
  info.u32(0b10011).u32(2).u32(9).u32(1).u64(3600).bool(false).u64(1_700_000_000).u32(0).u8(2).u16(4).u16(8).u16(8).u16(32);
  const d = decodeAnswer(info.bytes(), DEVICE.deviceInfo.read);
  assert.equal(d.aid, NO_AID);
  assert.equal(d.caps, 0b10011);
  assert.equal(d.time, 1_700_000_000_000);
  assert.equal(d.historySize, 32);
});

test("the clock's health adds the path delay, the jitter's range and the leader's changes", () => {
  const by = Object.fromEntries(
    clockHealthRows({ known: 1 | 4, pathDelayNs: 31_000, jitterMinNs: 400, jitterMaxNs: 900, leaderChanges: 2 }).map((r) => [
      r.label,
      r.value,
    ]),
  );
  assert.equal(by["Path delay"], "31.0 µs");
  assert.equal(by["Jitter, last minute"], "400 ns to 900 ns");
  assert.equal(by["Leader changes"], "2");
  assert.ok(clockHealthRows(null).every((r) => r.value === "unknown"));
  assert.ok(clockHealthRows({ known: 0 }, false).every((r) => r.value === "unknown"));
});

test("each enabled link is graded OK, WARN or FAIL in words", () => {
  const peer = {
    key: "ws://192.0.2.1:8080/",
    reachable: true,
    states: [
      { id: 1, fine: 3, name: "Desk" },
      { id: 2, fine: 1, name: "Stage" },
      { id: 3, fine: 0, name: "Off" },
    ],
    health: {
      links: [
        { id: 1, grade: 1, known: 1, lost: 0, late: 0, resyncs: 0, missingSeconds: 0, headroomMs: 4.25 },
        { id: 2, grade: 3, known: 0, lost: 1, late: 2, resyncs: 0, missingSeconds: 12, headroomMs: 0 },
        { id: 3, grade: 0, known: 0, lost: 0, late: 0, resyncs: 0, missingSeconds: 0, headroomMs: 0 },
      ],
    },
  };
  const links = linkHealth(peer);
  assert.equal(links.length, 2, "a disabled subscription is not listed");
  assert.equal(links[0].words, "OK");
  assert.equal(links[0].detail, "nothing lost in the last minute; headroom 4.3 ms");
  assert.equal(links[1].words, "FAIL");
  assert.equal(links[1].grade, "fail");
  assert.equal(links[1].detail, "1 packet lost, 2 late, missing 12 s in the last minute");
  assert.deepEqual(linkHealth({ ...peer, reachable: false }), []);
  const v = buildView([{ ...peer, isAnyway: true, endpoints: [], identity: { name: "Studio" } }]);
  assert.deepEqual(v.receives[0].links.map((l) => l.words), ["OK", "FAIL"]);
});

test("alerts are listed fail first and events newest first across the engines", () => {
  const a = {
    key: "a",
    reachable: true,
    identity: { name: "Alpha" },
    states: [{ id: 2, fine: 1, name: "Stage" }],
    alerts: [
      { seq: 1, kind: 5, level: 1, id: 2, since: 3000, text: "resyncing" },
      { seq: 2, kind: 3, level: 2, id: 2, since: 1000, text: "silence: no packets" },
    ],
    events: [
      { seq: 1, time: 1000, source: { kind: 0, principal: "", name: "", via: 0, peer: "" }, text: "engine started" },
      { seq: 2, time: 5000, source: { kind: 3, principal: "ab", name: "Studio iPad", via: 2, peer: "" }, text: "subscription \"Stage\": added" },
    ],
  };
  const b = {
    key: "b",
    reachable: true,
    identity: { name: "Beta" },
    alerts: [{ seq: 1, kind: 1, level: 2, id: 0, since: 2000, text: "the PTP clock is not locked" }],
    events: [{ seq: 1, time: 3000, source: "engine", text: "engine started" }],
  };
  const alerts = alertList([a, b]);
  assert.deepEqual(
    alerts.map((x) => [x.engine, x.level, x.about]),
    [
      ["Beta", "fail", "clock"],
      ["Alpha", "fail", "Stage"],
      ["Alpha", "warn", "Stage"],
    ],
  );
  const events = eventList([a, b]);
  assert.deepEqual(
    events.map((x) => [x.engine, x.time, x.source]),
    [
      ["Alpha", 5000, "Studio iPad"],
      ["Beta", 3000, "engine"],
      ["Alpha", 1000, "the device"],
    ],
  );
  assert.equal(eventList([a, b], 1).length, 1);
  assert.deepEqual(alertList([{ ...a, reachable: false }]), []);
});

test("an engine's alerts about its patch file say so, not the clock", () => {
  const engine = (kind, level) => ({
    key: `k${kind}`,
    reachable: true,
    identity: { name: "Alpha" },
    alerts: [{ seq: 1, kind, level, id: 0, since: 1000, text: "about the patch file" }],
  });
  const alerts = alertList([engine(7, 1), engine(8, 2), engine(9, 1), engine(10, 0), engine(11, 1), engine(1, 2)]);
  assert.deepEqual(
    alerts.map((x) => [x.level, x.about]),
    [
      ["fail", "patch file"],
      ["fail", "clock"],
      ["warn", "patch file"],
      ["warn", "patch file"],
      ["warn", "patch file"],
      ["info", "patch file"],
    ],
  );
  assert.equal(refusalText("the device answered Locked"), "the engine's patch is pinned, or another controller has locked it");
});

test("an engine's alerts that a list of the network is full say it is about the network", () => {
  const engine = (kind) => ({
    key: `k${kind}`,
    reachable: true,
    identity: { name: "Alpha" },
    alerts: [{ seq: 1, kind, level: 1, id: 0, since: 1000, text: "more than it lists" }],
  });
  assert.deepEqual(
    alertList([engine(12), engine(13), engine(14)]).map((x) => x.about),
    ["network", "network", "network"],
  );
});

test("a device's missing members are said, not taken for an empty list", () => {
  assert.ok(memberMissing("the device answered BadMethod"));
  assert.ok(memberMissing("the device answered NotImplemented"));
  assert.ok(!memberMissing("the device answered Timeout"));
  assert.ok(!memberMissing(undefined));
  const old = { key: "o", reachable: true, isAnyway: true, identity: { name: "Old" }, unsupported: ["alerts", "health", "events"] };
  const now = { key: "n", reachable: true, isAnyway: true, identity: { name: "New" }, alerts: [], events: [], unsupported: [] };
  assert.deepEqual(notReported([old, now], "alerts"), ["Old"]);
  assert.equal(listNote(0, [], "No alerts.", "Alerts"), "No alerts.");
  assert.equal(listNote(2, [], "No alerts.", "Alerts"), "");
  assert.equal(listNote(0, ["Old"], "No alerts.", "Alerts"), "Alerts not reported by Old.");
  const v = buildView([{ ...old, endpoints: [] }]);
  assert.equal(v.alertsNote, "Alerts not reported by Old.");
  assert.equal(v.eventsNote, "Events not reported by Old.");
  const rows = Object.fromEntries(v.clocks[0].rows.map((r) => [r.label, r.value]));
  assert.equal(rows["Path delay"], "unknown (not reported by this engine)");
  assert.equal(buildView([{ ...now, endpoints: [] }]).alertsNote, "—");
  // A clock the device does not have.
  const noClock = buildView([{ ...now, endpoints: [], unsupported: ["clock"] }]);
  assert.equal(noClock.clocks[0].rows[0].value, "unknown (not reported by this device)");
});

test("a device with AnywayDevice and no AnywayEngine plays and sends; the engine's values are hidden", () => {
  const p = engine("ws://192.0.2.40:65001/", "Small box", {
    hasEngine: false,
    streamsSeen: null,
    endpoints: [sub(2, "Desk"), send(3, "Box out")],
    states: [{ id: 2, fine: 3, flags: 0, name: "Desk", identity: "", lastHeard: 0, delay: 0 }],
    sendStates: [{ id: 3, fine: 1, flags: 0, name: "Box out", uid: "", destination: "239.69.0.40:5004", sent: 1 }],
  });
  const v = buildView([p]);
  assert.equal(v.receives.length, 1);
  assert.deepEqual(
    [...v.routes.values()].flatMap((m) => [...m.values()]).map((r) => r.kind),
    ["playing", "playing"],
  );
  assert.deepEqual(
    v.sends.find((d) => d.name === "Small box").groups.map((g) => g.name),
    ["Box out"],
  );
  // No health rows, no note that it does not report alerts or events: it has none to report.
  const labels = v.clocks[0].rows.map((r) => r.label);
  assert.ok(labels.includes("Clock"));
  assert.ok(!labels.includes("Path delay"));
  assert.equal(v.alertsNote, "—");
  assert.equal(v.eventsNote, "—");
});

test("each PTP domain is ranked on its own, and pins in two domains are not a collision", () => {
  const pin = (key, name, id, domain, leader = null) =>
    engine(key, name, {
      clock: clockOf({ id, own: [1, 248, 0xfe, 0xffff, 128], settings: CLOCK_ROLE.primary, domain, leader }),
    });
  const a = pin("ws://a/", "A", "02-00-00-FF-FE-00-00-01", 0);
  const b = pin("ws://b/", "B", "02-00-00-FF-FE-00-00-02", 110);
  const c = engine("ws://c/", "C", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-03", own: COMPUTER, domain: 110 }) });
  // A hand-set clock at priority1 1 that an engine of domain 110 follows: domain 0's pin is not warned.
  const d = engine("ws://d/", "D", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-04", leader: { ...DANTE, priority1: 1 }, domain: 110 }),
  });
  const r = clockRanking([a, b, c, d]);
  assert.equal(r.byEngine.get("ws://a/"), 1);
  assert.equal(r.byEngine.get("ws://b/"), 1);
  assert.equal(r.byEngine.get("ws://c/"), 3);
  assert.deepEqual([...r.totals], [[0, 1], [110, 3]]);
  const rows = (p) => clockRankRows(p, r);
  assert.equal(rows(a).find((x) => x.label === "Rank").value, "1 of 1 clocks seen in domain 0");
  assert.equal(rows(c).find((x) => x.label === "Rank").value, "3 of 3 clocks seen in domain 110");
  assert.equal(rows(a).filter((x) => x.label === "Warning").length, 0, "one primary per domain");
  const bw = rows(b).filter((x) => x.label === "Warning").map((x) => x.value);
  assert.equal(bw.length, 2);
  assert.match(bw[0], /announces priority1 1, as a pinned clock does/);
  // B serves while D follows the hand-set clock: B is a second master in domain 110.
  assert.match(bw[1], /^A second master in domain 110: D follows 00-1D-C1-FF-FE-12-34-56 \(rank 2\)/);
  // Two primaries in one domain are.
  const e = pin("ws://e/", "E", "02-00-00-FF-FE-00-00-05", 110);
  const r2 = clockRanking([a, b, e]);
  assert.match(clockRankRows(e, r2).find((x) => x.label === "Warning").value, /B and E are both pinned primary in domain 110/);
  assert.equal(clockRankRows(a, r2).filter((x) => x.label === "Warning").length, 0);
});

// ER 1009 5.2, 5.14, 6.4 (F57): a leader that is not an engine, a Dante device found, or a clock
// trusted on this page is an "unknown leader" (fail), saying why it won; a known leader that
// wins on priority1 under 128 without being a pin is a "leader by priority" (fail).
const STRANGER = { identity: "02-00-00-FF-FE-AA-BB-CC", priority1: 0, clockClass: 248, accuracy: 0xfe, variance: 0xffff };
const followers = (leader) => [
  engine("ws://a/", "A", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-01", own: COMPUTER, leader }) }),
  engine("ws://b/", "B", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-02", leader }) }),
];

test("an unknown leader at priority1 under 128 is a fail saying it won by priority", () => {
  const engines = followers(STRANGER);
  const alarms = leaderAlarms(engines, clockRanking(engines));
  assert.equal(alarms.length, 1);
  assert.equal(alarms[0].kind, "unknown");
  assert.equal(alarms[0].text, "unknown leader 02-00-00-FF-FE-AA-BB-CC: won by priority (priority1 0)");
  const v = buildView(engines, { now: 5_000 });
  const a = v.alerts.find((x) => x.text.startsWith("unknown leader"));
  assert.equal(a.level, "fail");
  assert.equal(a.engine, "Clocks");
  assert.equal(a.about, "domain 0");
  assert.equal(a.since, 5_000);
  const item = v.clocks.find((c) => c.key === `clock:${STRANGER.identity}`);
  assert.equal(item.summary.state, "Leader");
  assert.match(item.summary.warning, /^unknown leader/);
  assert.ok(item.rows.some((r) => r.label === "Alarm" && /won by priority/.test(r.value)));
});

test("an unknown leader that wins on quality says so", () => {
  const gnss = { ...STRANGER, priority1: 128, clockClass: 6, accuracy: 0x21, variance: 0x4e5d };
  const engines = followers(gnss);
  const [a] = leaderAlarms(engines, clockRanking(engines));
  assert.equal(a.text, "unknown leader 02-00-00-FF-FE-AA-BB-CC: won by quality (class 6, accuracy 0x21, priority1 128)");
});

test("a trusted leader is known; at priority1 under 128 and no pin it leads by priority", () => {
  const engines = followers(STRANGER);
  const known = new Set([STRANGER.identity]);
  const [a, more] = leaderAlarms(engines, clockRanking(engines), { known });
  assert.equal(more, undefined);
  assert.equal(a.kind, "priority");
  assert.equal(a.text, "leader by priority 02-00-00-FF-FE-AA-BB-CC: priority1 0, not a pin");
  // Hand-set as a pin (priority1 1 or 2): no alarm.
  const pinned = followers({ ...STRANGER, priority1: 1 });
  assert.deepEqual(leaderAlarms(pinned, clockRanking(pinned), { known }), []);
  // But a stranger announcing a pin's priority1 is still unknown, and won by priority.
  const [u] = leaderAlarms(pinned, clockRanking(pinned));
  assert.equal(u.text, "unknown leader 02-00-00-FF-FE-AA-BB-CC: won by priority (priority1 1)");
});

test("a known leader that wins on priority1 over a better clock leads by priority", () => {
  const leader = { ...STRANGER, priority1: 128, clockClass: 248 };
  const engines = [
    engine("ws://a/", "A", { clock: clockOf({ id: "02-00-00-FF-FE-00-00-01", own: [250, 6, 0x21, 0x4e5d, 128], leader }) }),
  ];
  const [a] = leaderAlarms(engines, clockRanking(engines), { known: new Set([leader.identity]) });
  assert.equal(a.text, "leader by priority 02-00-00-FF-FE-AA-BB-CC: priority1 128 over A, a better clock (class 6)");
});

test("an engine or a Dante device found that leads raises no alarm", () => {
  const pin = engine("ws://p/", "P", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-09", own: [1, 248, 0xfe, 0xffff, 128], settings: CLOCK_ROLE.primary }),
  });
  const f = engine("ws://f/", "F", {
    clock: clockOf({ id: "02-00-00-FF-FE-00-00-03", leader: { identity: "02-00-00-FF-FE-00-00-09", priority1: 1, clockClass: 248, accuracy: 0xfe, variance: 0xffff } }),
  });
  assert.deepEqual(leaderAlarms([pin, f], clockRanking([pin, f])), []);
  const dante = followers(DANTE);
  dante[0].devicesFound = [{ name: "Stagebox", wsUrl: "", address: "192.0.2.40", aid: "001dc1fffe1234560000000000000000", caps: 1 << 16 }];
  assert.deepEqual(leaderAlarms(dante, clockRanking(dante), { dante: new Set([DANTE.identity]) }), []);
  assert.equal(buildView(dante).alerts.filter((a) => a.engine === "Clocks").length, 0);
});

test("trusting the leaders seen now lists each domain's leader, and reads back what was kept", () => {
  const engines = followers(STRANGER);
  assert.deepEqual(trustedLeaders.now(clockRanking(engines)), [STRANGER.identity]);
  assert.deepEqual([...trustedLeaders.read(JSON.stringify(["02-00-00-FF-FE-AA-BB-CC", 7, "bad"]))], ["02-00-00-FF-FE-AA-BB-CC"]);
  assert.deepEqual([...trustedLeaders.read("not json")], []);
});

test("a leader alarm is listed once it has stood its settling time, with a steady ID and since", () => {
  const engines = followers(STRANGER);
  const seen = new Map();
  const at = (now) => buildView(engines, { now, alarmsSeen: seen, settleMs: 10_000 }).alerts.filter((a) => a.engine === "Clocks");
  assert.deepEqual(at(1_000), [], "not yet: a leading engine may be out of reach a moment");
  const [a] = at(11_000);
  assert.equal(a.id, "clocks#unknown-0-02-00-00-FF-FE-AA-BB-CC#0");
  assert.equal(a.since, 1_000);
  assert.equal(at(20_000)[0].since, 1_000, "since holds across draws");
  // Gone (the leader trusted, say): forgotten, so a new one settles again.
  assert.deepEqual(settledAlarms([], 21_000, seen, 10_000), []);
  assert.equal(seen.size, 0);
  // In the alert book: acknowledged in this browser, resolved once it goes.
  const book = loadAlertBook(null);
  observeAlerts(book, [a], new Set(["clocks"]), 20_000);
  assert.equal(alertSections(book, [a]).standing.length, 1);
  observeAlerts(book, [], new Set(["clocks"]), 30_000);
  assert.equal(book.resolved[0].id, a.id);
  assert.deepEqual(leaderAlerts([]), []);
});

test("a blank name reads (no name) everywhere, never a dash or a number", () => {
  const a = engine("ws://192.0.2.11:8080/", " ﻿", { endpoints: [sub(4, "")], states: [{ id: 4, fine: 3, name: "" }] });
  const v = buildView([a]);
  assert.equal(v.receives[0].name, "ws://192.0.2.11:8080/"); // the key: name and found name are blank
  assert.ok(v.sends.flatMap((d) => d.groups).every((g) => g.name !== ""));
  assert.equal(subscriptionsOf(a)[0].name, "");
  assert.equal(nameProblem("﻿"), "the stream has no name"); // D4
});

test("engines are in the core's order, the served one among them", () => {
  const v = buildView([engine("ws://b/", "b", { served: true }), engine("ws://a/", "B"), engine("ws://c/", "a")]);
  assert.deepEqual(
    v.receives.map((r) => r.name),
    ["a", "B", "b"],
  ); // D2, D3
});

test("the drawn rows and the summary come from the core", () => {
  const a = engine("ws://192.0.2.11:8080/", "Stagebox A", {
    endpoints: [send(1, "Stagebox A")],
    sendStates: [{ id: 1, fine: 1, name: "Stagebox A", destination: "239.0.0.1:5004" }],
  });
  const b = engine("ws://192.0.2.12:8080/", "Console", { endpoints: [sub(2, "Stagebox A")], states: [{ id: 2, fine: 1, name: "Stagebox A" }] });
  const v = buildView([a, b]);
  const rows = JSON.parse(v.core.rows("[]"));
  assert.deepEqual(
    rows.map((r) => r.type),
    ["location", "device", "device", "group", "channel", "channel"],
  );
  const keys = rows.filter((r) => r.type === "channel").map((r) => r.key);
  const cols = JSON.parse(v.core.columns("[]")).map((c) => c.key);
  assert.deepEqual(JSON.parse(v.core.summary(JSON.stringify(keys), JSON.stringify(cols))), { on: true, problem: true }); // fine 1: no sound arriving
});

test("a stream last heard is said in this computer's time, on the matrix and in a player's state", () => {
  const was = process.env.TZ;
  process.env.TZ = "America/New_York";
  try {
    // 2026-12-19 18:59:29 UTC: 1:59:29 PM in New York.
    const at = 1797620369000;
    const local = formatHeard(at);
    assert.match(local, /01:59:29/);
    const a = engine("ws://192.0.2.11:8080/", "Console", {
      endpoints: [sub(2, "Stagebox A")],
      states: [{ id: 2, fine: 1, flags: 0, name: "Stagebox A", identity: "", lastHeard: at, delay: 0 }],
    });
    const routes = [...buildView([a]).routes.values()].flatMap((m) => [...m.values()]);
    assert.ok(routes.length > 0);
    for (const r of routes) {
      assert.equal(r.reason, `the stream is not seen on the network; last heard ${local}`);
      assert.deepEqual(Object.keys(r).sort(), ["kind", "reason", "words"]);
    }
    const st = playerStatus({ name: "Stagebox A", state: { fine: 1, flags: 0, lastHeard: at }, status: null, rise: null }, true);
    assert.equal(st.reason, `the stream is not seen on the network; last heard ${local}`);
  } finally {
    if (was === undefined) delete process.env.TZ;
    else process.env.TZ = was;
  }
});

test("rows and columns are grouped by location, the first level, with No location last", () => {
  const a = located(
    engine("ws://192.0.2.11:8080/", "Console", { endpoints: [send(1, "Console mix")], sendStates: [{ id: 1, fine: 1, flags: 0, name: "Console mix", uid: "", destination: "239.69.0.11:5004", sent: 0 }] }),
    "FOH Booth / Rack B",
  );
  const b = engine("ws://192.0.2.12:8080/", "Laptop");
  const v = buildView([a, b]);
  const cols = JSON.parse(v.core.columns("[]"));
  const rows = JSON.parse(v.core.rows("[]"));
  assert.deepEqual(rows.filter((r) => r.type === "location").map((r) => r.name), ["FOH Booth", "No location"]);
  assert.ok(cols.length > 0);
  const console_ = v.receives.find((d) => d.name === "Console");
  assert.equal(console_.place, "Rack B");
  assert.equal(console_.located, "FOH Booth / Rack B");
  assert.equal(v.receives.find((d) => d.name === "Laptop").located, "No location");
  assert.ok(JSON.parse(v.core.columns(JSON.stringify(["c:l:FOH Booth"]))).some((c) => c.type === "location" && c.name === "FOH Booth"));
  // The options pass through: not grouped, no location rows; kinds not split.
  const flat = buildView([a, b], { byLocation: false, splitKind: false });
  assert.equal(JSON.parse(flat.core.rows("[]")).filter((r) => r.type === "location").length, 0);
  // The view keeps each device's location, for the headers.
  assert.deepEqual(v.receiveLocations.map((l) => [l.key, l.name, l.devices]), [["l:FOH Booth", "FOH Booth", [a.key]], ["l:", "No location", [b.key]]]);
});
