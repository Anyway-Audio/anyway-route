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
  Network,
  Peer,
  BLOCKS_PAGE,
  dropBlocks,
  labelProblem,
  inputBytes,
  movedTo,
  decodeAnswer,
  productFacts,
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

test("a red crosspoint of a Dante output block offers the delay the engine's words ask for, and no other", () => {
  // The engine's words (send_state::too_late), with "; last heard" after them as the page adds it.
  assert.equal(lateRemedy("Mic: its packets come too late for a delay of 5 ms: choose 10 ms (up to 6 ms late)", 5), 10);
  assert.equal(lateRemedy("about 2 % of its audio comes too late for a delay of 5 ms: choose 10 ms (up to 8 ms late); last heard 22:30", 5), 10);
  // Already so, measured too late for any, not measured yet, or long packets set at the sender.
  assert.equal(lateRemedy("too late for a delay of 5 ms: choose 10 ms (up to 6 ms late)", 10), null);
  assert.equal(lateRemedy("its packets come up to 25 ms late, too late for any delay: its sender sends late (an old one may), or the network between it and this computer holds it", 5), null);
  assert.equal(lateRemedy("its packets come too late for a delay of 5 ms; how late is not measured yet", 5), null);
  assert.equal(lateRemedy("Mic: its packets are 20 ms long, too long for a Dante output block: set it to 1 ms", 5), null);
  assert.equal(lateRemedy("Mic: its packets are 4 ms long: choose 10 ms", 5), 10);
  assert.equal(lateRemedy("", 5), null);
  assert.equal(lateRemedy(undefined, undefined), null);
});

// --- the Dante output blocks

const id = (n) => n.toString(16).padStart(2, "0").repeat(16);
const PI = id(5);
const RACK = id(6);
const STAGE = id(0xa1);
const FOYER = id(0xb2);
const NOTHING = { stream: "", origin: "", session: "0", channel: 0 };
const block = (uid, number, name, labels, more = {}) => ({
  uid, number, name, group: `239.69.7.${number}`, port: 5004,
  channels: labels.map((label) => ({ label, source: NOTHING, state: 0, text: "", late: 0 })),
  delay: 5, home: PI, sender: PI, changes: 1, state: 1, flags: 0, text: "", ...more,
});
const one = (deviceId, name, more = {}) => ({ deviceId, name, kind: 0, rank: 0, state: 1, sends: 1, maxBlocks: 16, maxChannels: 128, ...more });
const blocksOf = (blocks, chain = [one(PI, "Pi 1 route engine")]) => ({ system: id(7), chain, wait: 0, total: blocks.length, generation: 3, blocks, text: "" });
const withBlocks = (dante, more = {}) => engine({ deviceInfo: { aid: PI }, danteBlocks: dante, unsupported: [], ...more });
const KEY = engine().key;
const outOf = (...peers) => {
  const v = buildView(peers, { home: KEY });
  return JSON.parse(v.core.danteOut(KEY));
};

test("a block's column group is named by its block and labels, in the order of the list", () => {
  const v = buildView([withBlocks(blocksOf([block(FOYER, 2, "Foyer", ["", ""]), block(STAGE, 1, "Stage amps", ["Amp L", ""])]))], { home: KEY });
  const its = v.receives.filter((d) => d.dante);
  assert.deepEqual(its.map((d) => [d.name, d.uid, d.blocks[0].name, d.blocks[0].channels.map((c) => c.label)]), [
    ["Foyer", FOYER, "DANTE · 2 ch", ["1", "2"]],
    ["Stage amps", STAGE, "DANTE · 2 ch", ["Amp L", "2"]],
  ]);
});

test("the list says the order, who sends, and what is silent", () => {
  const out = outOf(withBlocks(blocksOf([block(STAGE, 1, "Stage amps", ["", ""]), block(FOYER, 2, "Foyer", [""], { sender: NO_AID, state: 0, text: "Foyer is silent: no room" })])));
  assert.deepEqual(out.list.map((r) => [r.place, r.name, r.size, r.sentBy, r.bad]), [
    [1, "Stage amps", "2 ch", "Pi 1 route engine", false],
    [2, "Foyer", "1 ch", "home Pi 1 route engine", true],
  ]);
  assert.equal(out.limits, "Dante out: 2 of 16 blocks, 3 of 128 ch");
});

test("an engine below class version 7 is told to update", () => {
  const old = engine({ key: "ws://192.0.2.22:80/", identity: { name: "Pi 2", model: ROUTE_MODEL }, deviceInfo: { aid: RACK }, unsupported: ["danteBlocks"] });
  const out = outOf(withBlocks(blocksOf([block(STAGE, 1, "Stage amps", [""])], [one(PI, "Pi 1"), one(RACK, "Pi 2")])), old);
  assert.equal(out.chain[1].update, "Pi 2 runs an older version: update it for Dante out");
  assert.equal(out.chain[1].takeOver, "");
});

/** A peer that writes down what it is asked, each answered at once. */
function asked() {
  const calls = [];
  const peer = Object.assign(Object.create(Peer.prototype), {
    key: KEY, reachable: true, history: [], danteBlocks: blocksOf([block(STAGE, 1, "Stage amps", [""])]),
    callEngine: async (m, count, bytes) => void calls.push([m.name, count, [...bytes]]),
    readMember() {},
  });
  const network = Object.assign(Object.create(Network.prototype), { peers: new Map([[KEY, peer]]), reach: () => peer, onChange() {} });
  return { calls, peer, network };
}
const hex = (uid) => uid.match(/../g).map((b) => parseInt(b, 16));

test("each change of the blocks is one call to the engine of the page, and no document is put", async () => {
  const { calls, network } = asked();
  await network.changeBlocks(KEY, "addDanteBlock", ["s", "Foyer"], ["h", 2], ["a", PI]);
  await network.changeBlocks(KEY, "setDanteBlockDelay", ["a", STAGE], ["h", 10]);
  await network.changeBlocks(KEY, "takeOverDanteBlocks", ["a", RACK]);
  await network.changeBlocks(KEY, "rebalanceDanteBlocks");
  await network.changeBlocks(KEY, "setDanteChain", ["A", [RACK, PI]], ["B", [1, 0]]);
  assert.deepEqual(calls, [
    ["AddDanteBlock", 3, [0, 5, ...Buffer.from("Foyer"), 0, 2, ...hex(PI)]],
    ["SetDanteBlockDelay", 2, [...hex(STAGE), 0, 10]],
    ["TakeOverDanteBlocks", 1, hex(RACK)],
    ["RebalanceDanteBlocks", 0, []],
    ["SetDanteChain", 2, [0, 2, ...hex(RACK), ...hex(PI), 0, 2, 1, 0]],
  ]);
});

test("a route of a block is taken by any engine of the chain, one that does not send it too", async () => {
  const { calls, peer } = asked();
  peer.danteBlocks.blocks[0].state = numbers.dante_line.not_our_turn;
  await peer.callOp({ method: "SetDanteRoute", args: [STAGE, 1, { stream: "FOH mix", origin: "192.0.2.20", session: "7", channel: 1 }] });
  assert.equal(calls[0][0], "SetDanteRoute");
  assert.equal(calls[0][1], 3);
});

test("a refusal is said in the engine's own words", async () => {
  const { peer, network } = asked();
  peer.callEngine = async () => {
    peer.history = [{ seq: "9", line: "Pi 1: the Dante output blocks were not changed: Pi 1 has no room" }];
    throw new Error("the engine answered DeviceError");
  };
  await assert.rejects(network.changeBlocks(KEY, "removeDanteBlock", ["a", STAGE]), /no room$/);
});

test("a refusal that names the block alone is said too", async () => {
  const { peer, network } = asked();
  peer.callEngine = async () => {
    peer.history = [{ seq: "9", line: "Pi 1: Stage amps was not renamed: a name like Foyer is taken" }];
    throw new Error("the engine answered DeviceError");
  };
  await assert.rejects(network.changeBlocks(KEY, "renameDanteBlock", ["a", STAGE], ["s", "Foyer"]), /a name like Foyer is taken$/);
});

test("a block's name and labels are held to what the engine takes", () => {
  assert.match(labelProblem("x".repeat(64), { most: 63 }), /63 bytes/);
  assert.equal(labelProblem("x".repeat(63), { most: 63 }), "");
  assert.match(labelProblem("Amp, left", { most: 40, comma: false }), /comma/);
  assert.equal(labelProblem("Amp, left"), "");
});

test("a block moved up or down, and held at the ends", () => {
  const all = ["a", "b", "c", "d"];
  assert.deepEqual(movedTo(all, "d", 0), ["d", "a", "b", "c"]);
  assert.deepEqual(movedTo(all, "a", 2), ["b", "c", "a", "d"]);
  assert.equal(movedTo(all, "a", -1), null);
  assert.equal(movedTo(all, "d", 4), null);
  assert.equal(movedTo(all, "b", 1), null, "where it is");
  assert.equal(movedTo(all, "x", 1), null, "gone meanwhile");
});

test("a drop sends the whole order once, and asks first only where a block goes silent", () => {
  const sent = [];
  const questions = [];
  let answer = () => {};
  const drop = (reorder) => dropBlocks(reorder, [FOYER, STAGE], (q, go, yes) => (questions.push([q, yes]), (answer = go)), (...x) => sent.push(x));
  drop({ takeOver: false, question: "" });
  assert.deepEqual([sent, questions], [[[[FOYER, STAGE], false]], []]);
  sent.length = 0;
  // One that nobody sends yet, and there is room for all: nothing goes silent.
  drop({ takeOver: true, question: "" });
  assert.deepEqual([sent, questions], [[[[FOYER, STAGE], true]], []]);
  sent.length = 0;
  drop({ takeOver: true, question: "Stage amps goes silent so Foyer can play." });
  assert.deepEqual([sent, questions], [[], [["Stage amps goes silent so Foyer can play.", "Move"]]], "cancelled, nothing is sent");
  answer();
  assert.deepEqual(sent, [[[FOYER, STAGE], true]]);
  assert.deepEqual([...inputBytes(["A", [FOYER]], ["b", true])], [0, 1, ...hex(FOYER), 1]);
});

test("the core says which block a drop would silence", () => {
  const full = [one(PI, "Pi 1", { maxBlocks: 1 })];
  const p = withBlocks(blocksOf([block(STAGE, 1, "Stage amps", [""]), block(FOYER, 2, "Foyer", [""], { sender: NO_AID, state: 0, text: "no room" })], full));
  const core = buildView([p], { home: KEY }).core;
  assert.deepEqual(JSON.parse(core.blockOrder(KEY, `${FOYER} ${STAGE}`)), { takeOver: true, question: "Stage amps goes silent so Foyer can play." });
  assert.equal(JSON.parse(core.blockOrder(KEY, `${STAGE} ${FOYER}`)).takeOver, false);
});

test("the blocks are read a page at a time, whole, and again when they change in between", () => {
  const all = Array.from({ length: BLOCKS_PAGE + 2 }, (_, i) => block(id(i + 1), i + 1, `B${i + 1}`, [""]));
  const asks = [];
  const got = [];
  const peer = Object.assign(Object.create(Peer.prototype), {
    engineObject: 1, reachable: true, unsupported: new Set(), paging: new Map(), generations: new Map(),
    ask: (ono, m, count, bytes, key, take) => asks.push([[...bytes], take]),
    took: (key, v) => (got.push(v), true),
  });
  const answer = (generation) => {
    const [bytes, take] = asks.shift();
    const start = bytes[3];
    assert.deepEqual(bytes, [0, 0, 0, start, 0, BLOCKS_PAGE]);
    return take({ ...blocksOf(all.slice(start, start + BLOCKS_PAGE)), total: all.length, generation }, []);
  };
  peer.readMember("danteBlocks");
  answer(1);
  answer(2);
  assert.equal(got.length, 0, "of two generations: begun again");
  answer(2);
  answer(2);
  assert.deepEqual(got.map((v) => v.blocks.map((b) => b.number)), [all.map((b) => b.number)]);
  assert.equal(peer.generations.get("danteBlocks"), 2);
  assert.equal(asks.length, 0);
});

test("the blocks reach the core as they were read", () => {
  const dante = blocksOf([block(STAGE, 1, "Stage amps", ["Amp L"])]);
  assert.equal(peerSnapshot(withBlocks(dante)).danteBlocks, dante);
  assert.equal(peerSnapshot(engine()).danteBlocks, undefined);
});

// As two AVIO adapters announced it on 2027-01-01 (network::product_lines makes the lines).
test("a Dante device's page shows what the device says of itself, and only that", () => {
  const answers = ["", "Audinate\tDAO2\t4.3.0\t192.0.2.116 192.0.2.117\nExample\t\t\t192.0.2.11"];
  const of = (host) => productFacts(answers, host).map((f) => `${f.label} ${f.value}`);
  assert.deepEqual(of("192.0.2.117"), ["Maker Audinate", "Model DAO2", "Firmware 4.3.0"]);
  assert.deepEqual(of("192.0.2.11"), ["Maker Example"]);
  assert.deepEqual(of("192.0.2.1"), []);
  assert.deepEqual(productFacts([""], ""), []);
});
