// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Every Dante device the engines find by Dante's own DNS-SD is on the page, by its name, whether
// or not it sends an AES67 stream (AnywayEngine DevicesFound, capability bit 16; docs/aes70.md,
// "AnywayEngine (role `Anyway Engine`)"). node --test page/tests/
//
// On the bench three AVIOs announced `_netaudio-arc._udp`; one sent an AES67 stream. The page
// listed that one by its address and the other two not at all. These fixtures are the bench's,
// with documentation addresses and made-up names and identities.
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

import {
  CAPS,
  DANTE_ONLY,
  DANTE_ONLY_SHORT,
  lateRemedy,
  KNOWN,
  NO_AID,
  ROUTE_MODEL,
  buildView,
  danteClockIdentity,
  foundDevices,
  hostDetail,
  isDanteFound,
  peerSnapshot,
  LINE_STANDS_BY,
  LINE_WORD,
  Network,
  Peer,
  lineWords,
  noteLine,
  decodeAnswer,
} from "../page.mjs";

const numbers = JSON.parse(await readFile(new URL("../numbers.json", import.meta.url), "utf8"));

const AID_1 = "f2313b2700b7dca5c947c26c4666e259";
const DANTE = 1 << 16;
/** The clock identity the third AVIO's cmc id= gives, as its device ID's first 8 bytes. */
const AVIO_AID = "001dc1fffe0a0b0c" + "0".repeat(16);
const AVIO_CLOCK = "00-1D-C1-FF-FE-0A-0B-0C";

/** The three AVIOs as an engine lists them: bit 16, no WebSocket URL, the bare address. */
const AVIOS = [
  { name: "AVIOAO2-0d0e0f", wsUrl: "", address: "192.0.2.116", aid: NO_AID, caps: DANTE },
  { name: "AVIOUSBC-101112", wsUrl: "", address: "192.0.2.44", aid: NO_AID, caps: DANTE },
  { name: "AVIOUSBC-1a2b3c", wsUrl: "", address: "192.0.2.26", aid: AVIO_AID, caps: DANTE },
];

const AVIO_STREAM = {
  name: "AVIOUSBC-1a2b3c : 2",
  origin: "192.0.2.26",
  sessionId: "2652466",
  host: "192.0.2.26",
  destination: "239.69.192.21:5004",
  channels: 2,
  encoding: "L24",
  sampleRate: 48000,
  packetTime: 1000,
  own: false,
};

const clockFollowing = (identity) => ({
  domain: 0,
  role: 2,
  locked: true,
  known: KNOWN.leaderIdentity | KNOWN.leaderQuality,
  leader: { identity, priority1: 249, clockClass: 248, accuracy: 0xfe, variance: 0xffff },
  own: { identity: "", priority1: 0, priority2: 0, clockClass: 0, accuracy: 0, variance: 0 },
  offsetNs: 0,
  jitterNs: 0,
  steadiness: 0,
  timestamping: 0,
  settings: { priority1: 250, priority2: 128, neverLead: false },
});

function engine(more = {}) {
  return {
    key: "ws://192.0.2.124:8080/",
    url: "ws://192.0.2.124:8080/",
    served: true,
    reachable: true,
    identity: { name: "Pi 1 route engine", model: ROUTE_MODEL },
    isAnyway: true,
    hasEngine: true,
    deviceInfo: { aid: AID_1 },
    ports: [],
    endpoints: [],
    endpointsStale: false,
    statuses: [],
    states: [],
    sendStates: [],
    streamsSeen: [AVIO_STREAM],
    devicesFound: AVIOS,
    clock: null,
    ...more,
  };
}

test("bit 16 is the register's dante_found, and a device found says it", () => {
  assert.equal(numbers.caps.dante_found, CAPS.danteFound);
  assert.equal(isDanteFound(AVIOS[0]), true);
  assert.equal(isDanteFound({ caps: 0 }), false);
  assert.equal(isDanteFound({ caps: (1 << 4) | (1 << 3) }), false);
  // Bit 31 set as well (an unsigned u32 read as a number): still read right.
  assert.equal(isDanteFound({ caps: 0x80010000 }), true);
  assert.equal(isDanteFound(null), false);
});

test("a Dante entry is read off the wire as any device found", () => {
  const bytes = [];
  const str = (s) => bytes.push(0, s.length, ...new TextEncoder().encode(s));
  str("AVIOUSBC-1a2b3c");
  str("");
  str("192.0.2.26");
  bytes.push(0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x0a, 0x0b, 0x0c, 0, 0, 0, 0, 0, 0, 0, 0);
  bytes.push(0x00, 0x01, 0x00, 0x00);
  const [f] = decodeAnswer([0, 0, 0, 1, 0, 0, 0, 0, 0, 1, ...bytes], "devicesFound", true).items;
  assert.deepEqual(f, { name: "AVIOUSBC-1a2b3c", wsUrl: "", address: "192.0.2.26", aid: AVIO_AID, caps: DANTE });
  assert.equal(danteClockIdentity(f.aid), AVIO_CLOCK);
});

test("a Dante device's clock identity is its device ID's first 8 bytes, or none", () => {
  assert.equal(danteClockIdentity(AVIO_AID), AVIO_CLOCK);
  assert.equal(danteClockIdentity(NO_AID), "");
  // Not the EUI-64-then-zeros shape (an Anyway device's random ID): none.
  assert.equal(danteClockIdentity(AID_1), "");
  assert.equal(danteClockIdentity("xyz"), "");
  assert.equal(danteClockIdentity(undefined), "");
});

test("every Dante device found is a Send device by its name, with or without a stream", () => {
  const v = buildView([engine()]);
  assert.deepEqual(
    v.sends.map((d) => [d.name, d.kind, d.note, d.groups.map((g) => g.name)]),
    [
      ["Pi 1 route engine", "engine", "no sends", []],
      // The stream's sender by its Dante name, not "192.0.2.26".
      ["AVIOUSBC-1a2b3c", "host", "", ["AVIOUSBC-1a2b3c : 2"]],
      // Those that send nothing are last, in a section of their own ("Not sending").
      ["AVIOAO2-0d0e0f", "host", DANTE_ONLY_SHORT, []],
      ["AVIOUSBC-101112", "host", DANTE_ONLY_SHORT, []],
    ],
  );
  assert.equal(DANTE_ONLY, "To hear it here, turn on AES67 and create a multicast flow in Dante Controller");
  // The Send side says it short; the whole hint is the note's title (and the device view's).
  assert.equal(DANTE_ONLY_SHORT, "no AES67 flow");
  assert.deepEqual(
    v.sends.map((d) => d.noteTitle),
    ["", "", DANTE_ONLY, DANTE_ONLY],
  );
  // Each opens read-only by its address.
  assert.deepEqual(
    v.sends.slice(1).map((d) => d.key),
    ["\u0002host\u0001192.0.2.26", "\u0002host\u0001192.0.2.116", "\u0002host\u0001192.0.2.44"],
  );
  // Nothing to route to: no receive, no route.
  assert.equal(v.receives.length, 1);
  assert.equal(v.routes.size, 0);
});

test("found by two engines, a Dante device is listed once", () => {
  const pi2 = engine({ key: "ws://192.0.2.22:65001/", url: "ws://192.0.2.22:65001/", served: false, identity: { name: "Pi 2 route engine", model: ROUTE_MODEL }, deviceInfo: { aid: "0a".repeat(16) } });
  const v = buildView([engine(), pi2]);
  assert.equal(v.sends.filter((d) => d.name === "AVIOAO2-0d0e0f").length, 1);
});

test("a Dante device is listed at its address even where an engine is (a Dante Virtual Soundcard on it)", () => {
  const dvs = { name: "Pi 1 DVS", wsUrl: "", address: "192.0.2.124", aid: NO_AID, caps: DANTE };
  const p = engine({ devicesFound: [dvs], streamsSeen: [] });
  assert.deepEqual(foundDevices([p], [p]), [{ host: "192.0.2.124", name: "Pi 1 DVS", dante: true, clock: "" }]);
  const v = buildView([p]);
  assert.deepEqual(v.sends.map((d) => [d.name, d.note]), [["Pi 1 route engine", "no sends"], ["Pi 1 DVS", "no streams"]]);
});

test("a Dante entry with no address is not listed", () => {
  const p = engine({ devicesFound: [{ ...AVIOS[0], address: "" }], streamsSeen: [] });
  assert.deepEqual(foundDevices([p], [p]), []);
});

test("an older engine's entry with no bit 16 and no address is not a Dante device", () => {
  const p = engine({ devicesFound: [{ ...AVIOS[0], caps: 0, address: "" }], streamsSeen: [] });
  assert.deepEqual(foundDevices([p], [p]), []);
});

test("a Dante device's view: read only, its name, address, kind, streams, and no clock unless it leads", () => {
  const d = hostDetail([engine()], "192.0.2.26");
  assert.equal(d.name, "AVIOUSBC-1a2b3c");
  assert.equal(d.dante, true);
  assert.equal(d.editable, false);
  const by = Object.fromEntries(d.facts.map((f) => [f.label, f.value]));
  assert.deepEqual(by, { Address: "192.0.2.26", Name: "AVIOUSBC-1a2b3c", Kind: "Dante", Streams: "1", Clock: "—" });
  assert.deepEqual(
    d.streams.map((s) => [s.name, s.channels, s.format, s.destination, s.seenBy]),
    [["AVIOUSBC-1a2b3c : 2", 2, "L24 48 kHz", "239.69.192.21:5004", "Pi 1 route engine"]],
  );
  // One with no stream: none, and the view says so with the same line.
  const quiet = hostDetail([engine()], "192.0.2.116");
  assert.equal(quiet.name, "AVIOAO2-0d0e0f");
  assert.equal(quiet.streams.length, 0);
  // Not a Dante device: no Kind row.
  const other = hostDetail([engine({ devicesFound: [] })], "192.0.2.26");
  assert.equal(other.dante, false);
  assert.ok(!other.facts.some((f) => f.label === "Kind"));
});

test("a Dante device whose clock an engine follows is the leader, in its view and in Clocks", () => {
  const p = engine({ clock: clockFollowing(AVIO_CLOCK) });
  const d = hostDetail([p], "192.0.2.26");
  const by = Object.fromEntries(d.facts.map((f) => [f.label, f.value]));
  assert.equal(by.Clock, `Leader ${AVIO_CLOCK} · followed by Pi 1 route engine`);
  // Another clock leads: not this one.
  const elsewhere = engine({ clock: clockFollowing("00-1D-C1-FF-FE-99-99-99") });
  assert.equal(Object.fromEntries(hostDetail([elsewhere], "192.0.2.26").facts.map((f) => [f.label, f.value])).Clock, "—");
  // Unreachable engine: nothing said.
  const away = engine({ clock: clockFollowing(AVIO_CLOCK), reachable: false });
  assert.equal(Object.fromEntries(hostDetail([away], "192.0.2.26").facts.map((f) => [f.label, f.value])).Clock, "—");
  // Clocks names the leader by its Dante name; a leader no Dante device is stays "Other clock".
  const v = buildView([p]);
  assert.deepEqual(
    v.clocks.filter((c) => c.key.startsWith("clock:")).map((c) => c.name),
    ["AVIOUSBC-1a2b3c"],
  );
  const v2 = buildView([elsewhere]);
  assert.deepEqual(
    v2.clocks.filter((c) => c.key.startsWith("clock:")).map((c) => c.name),
    ["Other clock 00-1D-C1-FF-FE-99-99-99"],
  );
});

test("a red Dante line's crosspoint offers the delay the engine's words ask for, and no other", () => {
  // The engine's words (send_state::too_late), with "; last heard" after them as the page adds it.
  assert.equal(lateRemedy("Mic: its packets come too late for a delay of 5 ms: choose 10 ms (up to 6 ms late)", 5), 10);
  assert.equal(lateRemedy("about 2 % of its audio comes too late for a delay of 5 ms: choose 10 ms (up to 8 ms late); last heard 22:30", 5), 10);
  // Already so, measured too late for any, not measured yet, or long packets set at the sender.
  assert.equal(lateRemedy("too late for a delay of 5 ms: choose 10 ms (up to 6 ms late)", 10), null);
  assert.equal(lateRemedy("its packets come up to 25 ms late, too late for any delay: its sender sends late (an old one may), or the network between it and this computer holds it", 5), null);
  assert.equal(lateRemedy("its packets come too late for a delay of 5 ms; how late is not measured yet", 5), null);
  assert.equal(lateRemedy("Mic: its packets are 20 ms long, too long for a Dante line: set it to 1 ms", 5), null);
  assert.equal(lateRemedy("Mic: its packets are 4 ms long: choose 10 ms", 5), 10);
  assert.equal(lateRemedy("", 5), null);
  assert.equal(lateRemedy(undefined, undefined), null);
});

// "I have done this" is this browser's word until an engine keeps it: it is told to the core as the
// engine's flag would be, for that line alone, and what the peer has read stays as it was.
const lineOf = (uid, deviceId, channel = 0) => ({ uid, flags: 2, receiver: { deviceId }, channels: [{ source: { channel } }] });

test("a line that this browser was told is set up says so to the core", () => {
  const p = engine({ danteLines: { lines: [lineOf("a1", "d1"), lineOf("b2", "d2")] } });
  const flags = () => peerSnapshot(p).danteLines.lines.map((l) => l.flags);
  assert.deepEqual(flags(), [2, 2]);
  lineWords.set("a1 d1", LINE_WORD.setUp);
  try {
    assert.deepEqual(flags(), [10, 2]);
    assert.equal(p.danteLines.lines[0].flags, 2);
  } finally {
    lineWords.clear();
  }
});

test("a route is no word that a line is set up, and a replacement is to be set up again", () => {
  try {
    // In use when first seen: not asked for, and nobody said that it is done.
    assert.equal(noteLine(lineOf("a1", "d1", 1)), true);
    assert.equal(lineWords.get("a1 d1"), LINE_WORD.inUse);
    // Added here: to do, routed or not, until somebody says so.
    noteLine(lineOf("b2", "d2", 1), new Set(["d2"]));
    assert.equal(lineWords.get("b2 d2"), LINE_WORD.toDo);
    assert.equal(noteLine(lineOf("b2", "d2", 1)), false);
    // Nothing is known of one that another browser added.
    assert.equal(noteLine(lineOf("c3", "d3")), false);
    lineWords.set("b2 d2", LINE_WORD.setUp);
    // Another unit in its place, whoever accepted it.
    for (const uid of ["a1", "b2"]) {
      noteLine(lineOf(uid, "d9", 1));
      assert.equal(lineWords.get(`${uid} d9`), LINE_WORD.toDo);
    }
    // A second computer's old copy of the line changes nothing of it.
    lineWords.set("b2 d9", LINE_WORD.setUp);
    assert.equal(noteLine(lineOf("b2", "d2", 1)), false);
    assert.equal(noteLine(lineOf("b2", "d9", 1)), false);
    assert.equal(lineWords.get("b2 d9"), LINE_WORD.setUp);
  } finally {
    lineWords.clear();
  }
});

test("a Dante device is removed from the copies first, and a copy alone", async () => {
  const uid = "ab".repeat(16);
  const peer = (key, aid, state, more = {}) => ({ key, reachable: true, deviceInfo: { aid }, danteLines: { lines: [{ uid, state }] }, ...more });
  const removed = async (peers, from) => {
    const told = [];
    const all = new Map(peers.map((p) => [p.key, p]));
    await Network.prototype.removeLine.call({ peers: all, peer: (k) => all.get(k), changeLines: async (...call) => told.push(call) }, from, uid);
    assert.ok(told.every((c) => c[1] === "removeDanteLine" && c[2][0] === "a" && c[2][1] === uid));
    return told.map((c) => c[0]);
  };
  const rack = peer("rack", "06", 1);
  const booth = peer("booth", "05", LINE_STANDS_BY);
  assert.deepEqual(await removed([rack, booth, peer("no lines", "07", 0, { danteLines: null })], "rack"), ["booth", "rack"]);
  assert.deepEqual(await removed([rack, booth], "booth"), ["booth"], "what is sent stays");
  assert.deepEqual(await removed([rack, { ...booth, reachable: false }], "rack"), ["rack"]);
  assert.deepEqual(await removed([rack, { ...rack, key: "rack again" }], "rack"), ["rack"], "one engine, under two addresses");
});

test("a computer that stands by takes no route for a Dante device: only its copy would change", async () => {
  assert.equal(numbers.dante_line.not_our_turn, LINE_STANDS_BY);
  const uid = "ab".repeat(16);
  const press = (state) => {
    const peer = { danteLines: { lines: [{ uid, state }] }, callEngine: async () => "called", readMember() {} };
    return Peer.prototype.callOp.call(peer, { method: "SetDanteRoute", args: [uid, 1, { stream: "FOH mix", origin: "192.0.2.20", session: "7", channel: 1 }] });
  };
  await assert.rejects(press(LINE_STANDS_BY), /^Error: another computer sends to it: change it there$/);
  assert.equal(await press(1), "called");
});
