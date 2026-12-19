// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The routing page's pure part: node --test page/tests/
import test from "node:test";
import assert from "node:assert/strict";

import {
  Reader,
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
  connectPlan,
  decodeAnswer,
  decodePropertyChanged,
  disconnectPlan,
  orphanPlan,
  extraEngines,
  readCounterSet,
  readPage,
  pageParams,
  sourceText,
  counterRises,
  windowRises,
  DROPOUT_RULE,
  formatNs,
  nameProblem,
  parseAdaptation,
  playerStatus,
  refusalText,
  stereoMap,
  stereoOutputs,
  stereoSubscriptions,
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
  assert.deepEqual(decodePropertyChanged([0, 3, 0, 4, 0, 0, 1], DEVICE), { id: "3.4", key: null, value: null });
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

// --- a player

const out = (i, role = `Out ${i}`) => ({ Owner: 4096, ID: { Direction: 2, Index: i }, Role: role });
const inp = (i) => ({ Owner: 4096, ID: { Direction: 1, Index: i }, Role: `In ${i}` });
const PORTS = [out(1, "Speakers L"), out(2, "Speakers R"), inp(1), inp(2)];

function sub(id, name, map = stereoMap(), extra = {}) {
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

function send(id, name) {
  return {
    IDInternal: id,
    Direction: 2,
    UserLabel: name,
    ChannelMap: [
      [1, { Direction: 1, Index: 1 }],
      [2, { Direction: 1, Index: 2 }],
    ],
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

test("a player's outputs are its output ports 1 and 2", () => {
  assert.deepEqual(stereoOutputs({ ports: PORTS }), ["Speakers L", "Speakers R"]);
  assert.equal(stereoOutputs({ ports: [out(1), inp(1), inp(2)] }), null);
  assert.equal(stereoOutputs({ ports: null }), null);
});

test("only subscriptions on outputs 1 or 2 are the player's, a second path counted once", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [
      send(1, "A inputs"),
      sub(2, "Stage"),
      sub(3, "Other", [[1, { Direction: 2, Index: 3 }]]),
      sub(4, "Two paths", [[1, { Direction: 2, Index: 1 }]], { RedundantSetID: 9 }),
      sub(5, "Two paths", [[1, { Direction: 2, Index: 1 }]], { RedundantSetID: 9 }),
    ],
    states: [
      { id: 2, fine: 3, flags: 0, name: "Stage" },
      { id: 4, fine: 1, flags: 0, name: "Two paths" },
    ],
  });
  const subs = stereoSubscriptions(p);
  assert.deepEqual(
    subs.map((s) => [s.id, s.name, s.stereo, s.redundant, s.on]),
    [
      [2, "Stage", true, false, true],
      [4, "Two paths", false, true, true],
    ],
  );
});

test("a player says playing only while the engine says it receives", () => {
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

test("a player the page cannot reach is unknown, never playing", () => {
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
    endpoints: [send(1, "Desk PC"), sub(3, "Studio Mac"), sub(4, "Gone away")],
    states: [
      { id: 3, fine: 3, flags: 0, name: "Studio Mac", identity: "", lastHeard: 0, delay: 34 },
      { id: 4, fine: 1, flags: 0, name: "Gone away", identity: "", lastHeard: 0, delay: 0 },
    ],
    sendStates: [{ id: 1, fine: 1, flags: 0, name: "Desk PC", uid: "", destination: "239.69.0.11:5004", sent: 0 }],
  });
  const c = engine("ws://192.0.2.12:8080/", "Kitchen", { endpoints: [], states: [] });
  const amp = { key: "ws://192.0.2.30:80/", reachable: false, identity: { name: "Amp", model: "Amp 4" }, isAnyway: false };
  return { a, b, c, amp };
}

test("sources are the streams seen and the sends, one each, sorted by name", () => {
  const { a, b, c, amp } = network();
  const v = buildView([a, b, c, amp]);
  assert.deepEqual(
    v.sources.map((s) => [s.name, s.missing, s.stereo]),
    [
      ["Desk PC", false, true],
      ["Gone away", true, true],
      ["Mono mic", false, false],
      ["Studio Mac", false, true],
    ],
  );
  const studio = v.sources.find((s) => s.name === "Studio Mac");
  assert.equal(studio.sendOf, "Studio Mac");
  assert.match(studio.detail, /Studio Mac's inputs, sending/);
  assert.match(v.sources.find((s) => s.name === "Mono mic").detail, /mono/);
  assert.match(v.sources.find((s) => s.name === "Gone away").detail, /not seen on the network/);
  assert.deepEqual(
    v.others.map((o) => o.name),
    ["Amp"],
  );
});

test("players are the engines only, the engine that served the page first, each with its status in words", () => {
  const { a, b, c, amp } = network();
  const v = buildView([c, b, amp, a]);
  assert.deepEqual(
    v.players.map((p) => [p.name, p.status.kind, p.status.words]),
    [
      ["Studio Mac", "playing", "Playing"],
      ["Desk PC", "nosound", "No sound arriving"],
      ["Kitchen", "silent", "Silent"],
    ],
  );
  // The worst of a player's two subscriptions is what it says.
  assert.match(v.players[1].status.reason, /not seen on the network/);
  assert.equal(v.players[0].outputs, "Speakers L + Speakers R");
});

test("a wire for each source a player plays, of its own state", () => {
  const { a, b, c } = network();
  const v = buildView([a, b, c]);
  const wires = v.wires.map((w) => [w.from.split("\u0000")[0], w.to, w.kind]);
  assert.deepEqual(wires, [
    ["Desk PC", a.key, "playing"],
    ["Studio Mac", b.key, "playing"],
    ["Gone away", b.key, "nosound"],
  ]);
  assert.equal(v.sources.find((s) => s.name === "Studio Mac").feeds, 1);
});

test("of two sources of one name, the wire goes to the one the subscription's description names", () => {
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
    endpoints: [sub(2, "fedora", stereoMap(), { AdaptationData: Array.from(stored) })],
    states: [{ id: 2, fine: 3, flags: 0, name: "fedora", identity: "", lastHeard: 0, delay: 0 }],
    streamsSeen: [seen("192.0.2.10", "239.69.0.10"), seen("192.0.2.11", "239.69.0.11")],
  });
  const v = buildView([a]);
  assert.deepEqual(
    v.wires.map((w) => w.from),
    ["fedora\u0000239.69.0.11:5004"],
  );
  // With no description stored yet, the page cannot tell which: one wire, marked so, and the
  // player says it.
  const b = { ...a, endpoints: [sub(2, "fedora")] };
  const vb = buildView([b]);
  assert.equal(vb.wires.length, 1);
  assert.equal(vb.wires[0].ambiguous, true);
  assert.match(vb.players[0].status.reason, /one of 2 sources named fedora/);
  assert.equal(vb.sources.reduce((n, s) => n + s.feeds, 0), 1);
  // The engine's flag 64: another source carries the name of the one it plays.
  const c = { ...a, states: [{ ...a.states[0], flags: 64 }] };
  assert.match(buildView([c]).players[0].status.reason, /another source carries its name/);
});

test("a source whose name another carries says so: an engine finds a stream by its name", () => {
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
  const v = buildView([a]);
  for (const src of v.sources) assert.match(src.detail, /another source has this name/);
  const one = buildView([engine("ws://a/", "A", { streamsSeen: [seen("192.0.2.10", "239.69.0.10")] })]);
  assert.doesNotMatch(one.sources[0].detail, /another source/);
});

test("a player the page has lost keeps its wires, drawn unknown, never playing", () => {
  const { a, b } = network();
  const lost = { ...b, reachable: false };
  const v = buildView([a, lost]);
  const p = v.players.find((q) => q.key === b.key);
  assert.equal(p.status.kind, "unknown");
  assert.equal(p.canPlay, false);
  for (const w of v.wires.filter((x) => x.to === b.key)) assert.equal(w.kind, "unknown");
});

test("a disabled subscription is no wire, and its player is silent", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Stage")],
    states: [{ id: 2, fine: 0, flags: 0, name: "Stage", identity: "", lastHeard: 0, delay: 0 }],
  });
  const v = buildView([p]);
  assert.equal(v.wires.length, 0);
  assert.equal(v.players[0].status.kind, "silent");
});

test("an engine not read yet is unknown, not silent", () => {
  const p = engine("ws://a/", "A", { endpoints: null, ports: null, states: null });
  const v = buildView([p]);
  assert.equal(v.players[0].status.kind, "unknown");
});

test("a device whose model is not the engine's is no player", () => {
  const p = engine("ws://a/", "A", { identity: { name: "A", model: "Something" }, isAnyway: false });
  const v = buildView([p]);
  assert.equal(v.players.length, 0);
  assert.equal(v.others.length, 1);
});

// --- clocks

test("each clock field the engine does not know says unknown", () => {
  const rows = clockRows({
    domain: 0,
    role: 0,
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
  assert.equal(by.Clock, "no PTP clock, domain 0");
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
  assert.equal(lead.Clock, "leading (the grandmaster), domain 3");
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
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /A and B are both pinned primary/);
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

// --- connecting

test("connecting a player with no subscription adds one, stereo, turned on", () => {
  const plan = connectPlan(engine("ws://a/", "A", { endpoints: [send(1, "A")] }), "Desk PC");
  assert.equal(plan.ops.length, 1);
  const [op] = plan.ops;
  assert.equal(op.method, "AddEndpoint");
  const [ep, initial] = op.args;
  assert.equal(initial, "Running");
  assert.equal(ep.Direction, 1);
  assert.deepEqual(ep.ChannelMap, [
    [1, { Direction: 2, Index: 1 }],
    [2, { Direction: 2, Index: 2 }],
  ]);
  assert.deepEqual(parseAdaptation(ep.AdaptationData), { kind: "stream", name: "Desk PC", identity: "", destination: "" });
});

test("connecting replaces what the player played: its one subscription is pointed at the new stream", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Old")],
    states: [{ id: 2, fine: 0, flags: 0, name: "Old", identity: "", lastHeard: 0, delay: 0 }],
  });
  const plan = connectPlan(p, "New");
  assert.deepEqual(
    plan.ops.map((o) => o.method),
    ["SetEndpointAdaptationData", "ApplyEndpointCommand"],
  );
  assert.equal(plan.ops[0].args[0], 2);
  assert.equal(parseAdaptation(plan.ops[0].args[1]).name, "New");
  assert.deepEqual(plan.ops[1].args, [2, "Start"]);
});

test("a subscription with another map is given the stereo map", () => {
  const p = engine("ws://a/", "A", { endpoints: [sub(2, "Old", [[1, { Direction: 2, Index: 2 }]])] });
  assert.deepEqual(
    connectPlan(p, "Old").ops.map((o) => o.method),
    ["SetEndpointChannelMap", "ApplyEndpointCommand"],
  );
});

test("two subscriptions on the outputs, or one of two paths, are removed and one added", () => {
  const two = engine("ws://a/", "A", {
    endpoints: [sub(2, "L", [[1, { Direction: 2, Index: 1 }]]), sub(3, "R", [[1, { Direction: 2, Index: 2 }]])],
  });
  assert.deepEqual(
    connectPlan(two, "New").ops.map((o) => [o.method, o.args[0] && o.args[0].IDInternal === 0 ? "new" : o.args[0]]),
    [
      ["DeleteEndpoint", 2],
      ["DeleteEndpoint", 3],
      ["AddEndpoint", "new"],
    ],
  );
  const redundant = engine("ws://a/", "A", {
    endpoints: [sub(2, "Two", stereoMap(), { RedundantSetID: 4 }), sub(3, "Two", stereoMap(), { RedundantSetID: 4 })],
  });
  assert.deepEqual(
    connectPlan(redundant, "New").ops.map((o) => o.method),
    ["DeleteEndpoint", "AddEndpoint"],
  );
});

test("a player not read yet is not planned for", () => {
  assert.match(connectPlan(engine("ws://a/", "A", { endpoints: null }), "S").error, /not been read yet/);
  assert.match(disconnectPlan(engine("ws://a/", "A", { endpoints: null }), "S").error, /not been read yet/);
});

test("a connection leaves subscriptions that play on no output alone: the page cannot tell whose they are", () => {
  // One just made with the command line's add, its map still to come, say. The engine keeps no
  // mark of who made a subscription (its description has no field for one), so the page
  // removes none it did not plan to.
  const p = engine("ws://a/", "A", { endpoints: [sub(2, "Old"), sub(5, "Stray", []), sub(6, "Stray 2", [])] });
  assert.deepEqual(
    connectPlan(p, "New").ops.map((o) => [o.method, o.args[0]]),
    [
      ["SetEndpointAdaptationData", 2],
      ["ApplyEndpointCommand", 2],
    ],
  );
  const none = engine("ws://a/", "A", { endpoints: [sub(5, "Stray", [])] });
  assert.deepEqual(
    connectPlan(none, "New").ops.map((o) => o.method),
    ["AddEndpoint"],
  );
  // One with a map on other outputs is someone's route: kept.
  const other = engine("ws://a/", "A", { endpoints: [sub(5, "Zone 2", [[1, { Direction: 2, Index: 3 }]])] });
  assert.deepEqual(
    connectPlan(other, "New").ops.map((o) => o.method),
    ["AddEndpoint"],
  );
});

test("a connection the engine would refuse is not tried", () => {
  assert.match(connectPlan(engine("ws://a/", "A"), "a\tb").error, /control character/);
  assert.match(connectPlan(engine("ws://a/", "A", { ports: [out(1)] }), "S").error, /fewer than two outputs/);
});

test("disconnecting removes the player's subscriptions to that source only", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Keep", [[1, { Direction: 2, Index: 1 }]]), sub(3, "Go", [[1, { Direction: 2, Index: 2 }]])],
  });
  assert.deepEqual(disconnectPlan(p, "Go").ops, [{ method: "DeleteEndpoint", args: [3] }]);
  assert.match(disconnectPlan(p, "Other").error, /does not play/);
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

const kitchen = (rises) =>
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
    rises,
  });

test("a player whose stream has dropouts says so with the count, and its wire is not a clean one", () => {
  const v = buildView([kitchen(counterRises(COUNTS_1, COUNTS_2, 2000))]);
  assert.equal(v.players[0].status.kind, "dropouts");
  // The page has read for 2 s only: it says so, not "the last minute".
  assert.equal(v.players[0].status.words, "Playing with dropouts · 440 in the last 2 s");
  assert.equal(v.players[0].status.reason, "Kitchen line: 440 resyncs");
  assert.deepEqual(
    v.wires.map((w) => w.kind),
    ["dropouts"],
  );
  // The same player with steady counts plays.
  assert.equal(buildView([kitchen(counterRises(COUNTS_2, COUNTS_2, 2000))]).players[0].status.kind, "playing");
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
  assert.equal(v.players[0].name, name);
  assert.equal(v.sources[0].name, name);
  const { readFile } = await import("node:fs/promises");
  const source = await readFile(new URL("../page.mjs", import.meta.url), "utf8");
  assert.doesNotMatch(source, /innerHTML|outerHTML|insertAdjacentHTML|document\.write|createContextualFragment/);
});

test("a player's endpoints being read again are not planned from", () => {
  const p = engine("ws://a/", "A", { endpoints: [sub(2, "Old")], endpointsStale: true });
  assert.match(connectPlan(p, "New").error, /being read again/);
  assert.match(disconnectPlan(p, "Old").error, /being read again/);
});

test("subscriptions that play on no output are counted on their player, and removed only when asked", () => {
  const p = engine("ws://a/", "A", {
    endpoints: [sub(2, "Old"), sub(5, "Stray", []), sub(6, "Stray 2", []), sub(7, "Zone 2", [[1, { Direction: 2, Index: 3 }]])],
  });
  const v = buildView([p]);
  assert.deepEqual(v.players[0].orphans, [5, 6]);
  // The plan removes those named that still play on no output, and nothing else.
  assert.deepEqual(orphanPlan(p, [5, 6, 2, 7]).ops, [
    { method: "DeleteEndpoint", args: [5] },
    { method: "DeleteEndpoint", args: [6] },
  ]);
  const mapped = { ...p, endpoints: [sub(2, "Old"), sub(5, "Stray")] };
  assert.match(orphanPlan(mapped, [5]).error, /none of them/);
  assert.deepEqual(buildView([engine("ws://a/", "A", { endpoints: [sub(2, "Old")] })]).players[0].orphans, []);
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
  assert.deepEqual(v.players[0].links.map((l) => l.words), ["OK", "FAIL"]);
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
  assert.equal(buildView([{ ...now, endpoints: [] }]).alertsNote, "No alerts.");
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
  assert.equal(v.players.length, 1);
  assert.equal(v.players[0].status.kind, "playing");
  assert.ok(v.sources.some((s) => s.name === "Box out" && s.sendOf === "Small box"));
  // No health rows, no note that it does not report alerts or events: it has none to report.
  const labels = v.clocks[0].rows.map((r) => r.label);
  assert.ok(labels.includes("Clock"));
  assert.ok(!labels.includes("Path delay"));
  assert.equal(v.alertsNote, "No alerts.");
  assert.equal(v.eventsNote, "No events yet.");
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
  assert.equal(bw.length, 1);
  assert.match(bw[0], /announces priority1 1, as a pinned clock does/);
  // Two primaries in one domain are.
  const e = pin("ws://e/", "E", "02-00-00-FF-FE-00-00-05", 110);
  const r2 = clockRanking([a, b, e]);
  assert.match(clockRankRows(e, r2).find((x) => x.label === "Warning").value, /B and E are both pinned primary in domain 110/);
  assert.equal(clockRankRows(a, r2).filter((x) => x.label === "Warning").length, 0);
});
