// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Devices of a large network, simulated on one interface: Dante devices as Dante's own DNS-SD
// announces them (`_netaudio-arc._udp`, `_netaudio-cmc._udp`: PTR, SRV, TXT and A records over
// multicast DNS), and AES67 senders announced by SAP. Announcements only: no Dante protocol, no
// audio. Used by run.mjs, always in a network namespace of its own.
import dgram from "node:dgram";

const MDNS = "224.0.0.251";
const SAP = "239.255.255.255";
const [A, PTR, TXT, SRV, ANY] = [1, 12, 16, 33, 255];

/** The TTLs, in seconds: RFC 6762 section 10's (host records 120, others 4500), an assumption for Dante devices. */
export const TTLS = { host: 120, other: 4500 };

function nameBytes(labels) {
  const parts = labels.map((l) => {
    const b = Buffer.from(l, "utf8");
    return Buffer.concat([Buffer.from([b.length]), b]);
  });
  return Buffer.concat([...parts, Buffer.from([0])]);
}

function record(name, type, ttl, data, flush) {
  const h = Buffer.alloc(10);
  h.writeUInt16BE(type, 0);
  h.writeUInt16BE(flush ? 0x8001 : 1, 2);
  h.writeUInt32BE(ttl, 4);
  h.writeUInt16BE(data.length, 8);
  return Buffer.concat([name, h, data]);
}

function response(records) {
  const h = Buffer.alloc(12);
  h.writeUInt16BE(0x8400, 2);
  h.writeUInt16BE(records.length, 6);
  return Buffer.concat([h, ...records]);
}

/** A message's questions and its known answers of type PTR, or null for a response or nonsense. */
function parseQuery(m) {
  if (m.length < 12 || m.readUInt16BE(2) & 0x8000) return null;
  const readName = (at) => {
    const labels = [];
    let end = -1;
    for (let jumps = 0; ; ) {
      const n = m[at];
      if (n === undefined) throw new Error("cut");
      if ((n & 0xc0) === 0xc0) {
        if (end < 0) end = at + 2;
        at = m.readUInt16BE(at) & 0x3fff;
        if (++jumps > 100) throw new Error("loop");
      } else if (n === 0) return [labels.join(".").toLowerCase(), end < 0 ? at + 1 : end];
      else {
        labels.push(m.toString("utf8", at + 1, at + 1 + n));
        at += 1 + n;
      }
    }
  };
  const questions = [];
  const known = new Set();
  let at = 12;
  for (let i = 0; i < m.readUInt16BE(4); i++) {
    const [name, next] = readName(at);
    questions.push({ name, type: m.readUInt16BE(next) });
    at = next + 4;
  }
  for (let i = 0; i < m.readUInt16BE(6); i++) {
    const [, next] = readName(at);
    const size = m.readUInt16BE(next + 8);
    if (m.readUInt16BE(next) === PTR) known.add(readName(next + 10)[0]);
    at = next + 10 + size;
  }
  return { questions, known };
}

const ipBytes = (ip) => Buffer.from(ip.split(".").map(Number));

/** One Dante device: its two service instances and its host. */
export class DanteDevice {
  constructor({ name, ip, id, host = `dev-${id}` }) {
    Object.assign(this, { name, ip, id, host });
    this.services = [
      { type: ["_netaudio-arc", "_udp", "local"], port: 4440, txt: ["model=DIOUSBC", "mf=Audinate", "router_vers=4.0.2", "arcp_vers=2.7.41", "arcp_min=0.2.4", "router_info=DIOUSBC"] },
      { type: ["_netaudio-cmc", "_udp", "local"], port: 8800, txt: ["model=DIOUSBC", "mf=Audinate", `id=${id}`, "process=0", "cmcp_vers=1.2.0", "cmcp_min=1.0.0", "server_vers=4.0.2", "channels=0x6000004d"] },
    ];
  }
  hostKey() {
    return `${this.host}.local`.toLowerCase();
  }
  instanceKey(s) {
    return `${this.name}.${s.type.join(".")}`.toLowerCase();
  }
  records(s, ttl = TTLS) {
    const [service, instance, host] = [nameBytes(s.type), nameBytes([this.name, ...s.type]), nameBytes([this.host, "local"])];
    const port = Buffer.alloc(6);
    port.writeUInt16BE(s.port, 4);
    const txt = Buffer.concat(s.txt.map((t) => Buffer.concat([Buffer.from([t.length]), Buffer.from(t)])));
    return {
      ptr: record(service, PTR, ttl.other, instance, false),
      srv: record(instance, SRV, ttl.host, Buffer.concat([port, host]), true),
      txt: record(instance, TXT, ttl.other, txt, true),
      a: record(host, A, ttl.host, ipBytes(this.ip), true),
    };
  }
  /** Both services whole, in one packet, as an announcement or an answer. */
  whole(ttl = TTLS) {
    const sets = this.services.map((s) => this.records(s, ttl));
    return response([...sets.flatMap((r) => [r.ptr, r.srv, r.txt]), sets[0].a]);
  }
}

/** An Anyway engine as DNS-SD shows it, with nothing listening: a stand-in where a real one each is too many. */
export class EngineAd extends DanteDevice {
  constructor(d) {
    super(d);
    const txt = ["txtvers=1", "protovers=1", "anyway=1", `aid=${d.id}`, "caps=00000001", "st=0", "fw=0.1.0"];
    this.services = [
      { type: ["_oca", "_tcp", "local"], port: 65000, txt },
      { type: ["_ocaws", "_tcp", "local"], port: 65001, txt: [...txt, "path=/"] },
    ];
  }
}

const SERVICES = ["_netaudio-arc._udp.local", "_netaudio-cmc._udp.local", "_oca._tcp.local", "_ocaws._tcp.local"];

/** The multicast DNS side of every simulated Dante device, on one socket: each answers in its own packet, as a device of its own would. */
export class MdnsSide {
  constructor(address) {
    this.address = address;
    this.byService = SERVICES.map(() => new Map());
    this.byName = new Map();
    this.sent = 0;
    this.queries = 0;
  }
  async open() {
    this.socket = dgram.createSocket({ type: "udp4", reuseAddr: true });
    await new Promise((res, rej) => {
      this.socket.once("error", rej);
      this.socket.bind(5353, res);
    });
    this.socket.setRecvBufferSize(4 << 20);
    this.socket.addMembership(MDNS, this.address);
    this.socket.setMulticastInterface(this.address);
    this.socket.setMulticastTTL(255);
    this.socket.setMulticastLoopback(true);
    this.socket.on("message", (m) => this.query(m));
  }
  close() {
    this.socket.close();
  }
  send(packet) {
    this.sent += 1;
    this.socket.send(packet, 5353, MDNS);
  }
  put(d) {
    d.services.forEach((s) => {
      this.byService[SERVICES.indexOf(s.type.join("."))].set(d.instanceKey(s), d);
      this.byName.set(d.instanceKey(s), { d, s });
    });
    this.byName.set(d.hostKey(), { d, s: null });
  }
  /** A device powers up: it answers from now on, and announces itself twice, a second apart (RFC 6762 8.3). */
  up(d) {
    this.put(d);
    this.send(d.whole());
    setTimeout(() => this.byName.get(d.hostKey())?.d === d && this.send(d.whole()), 1000);
  }
  /** A device goes: with a goodbye (TTL 0), or silently, as when its power is pulled. */
  down(d, goodbye) {
    if (goodbye) this.send(d.whole({ host: 0, other: 0 }));
    for (const s of d.services) {
      const k = d.instanceKey(s);
      this.byService.forEach((m) => m.get(k) === d && m.delete(k));
      if (this.byName.get(k)?.d === d) this.byName.delete(k);
    }
    if (this.byName.get(d.hostKey())?.d === d) this.byName.delete(d.hostKey());
  }
  query(m) {
    let q;
    try {
      q = parseQuery(m);
    } catch {
      return;
    }
    if (!q) return;
    this.queries += 1;
    const whole = new Set();
    for (const { name, type } of q.questions) {
      const i = SERVICES.indexOf(name);
      if (i >= 0 && (type === PTR || type === ANY)) {
        for (const [k, d] of this.byService[i]) if (!q.known.has(k)) whole.add(d);
      } else {
        const hit = this.byName.get(name);
        if (hit) whole.add(hit.d);
      }
    }
    // Answers to a shared question wait 20 to 120 ms, each its own time (RFC 6762 6).
    for (const d of whole) {
      setTimeout(() => this.byName.get(d.hostKey())?.d === d && this.send(d.whole()), 20 + Math.random() * 100);
    }
  }
}

/** An AES67 sender's streams, announced by SAP: `streams` is `[{name, group, port, session, channels}]`. */
export class SapDevice {
  constructor({ ip, streams }) {
    Object.assign(this, { ip, streams });
  }
  packet(s, gone) {
    const sdp =
      `v=0\r\no=- ${s.session} ${s.session} IN IP4 ${this.ip}\r\ns=${s.name}\r\nt=0 0\r\nm=audio ${s.port ?? 5004} RTP/AVP 97\r\n` +
      `c=IN IP4 ${s.group}/32\r\na=rtpmap:97 L24/48000/${s.channels ?? 2}\r\na=ptime:1\r\na=recvonly\r\n`;
    const h = Buffer.alloc(4);
    h[0] = gone ? 0x24 : 0x20;
    h.writeUInt16BE((s.session * 2654435761) >>> 16 || 1, 2);
    return Buffer.concat([h, ipBytes(this.ip), Buffer.from("application/sdp\0"), Buffer.from(sdp)]);
  }
}

/** The SAP side of every simulated sender. Each stream is repeated every `every` ms. */
export class SapSide {
  constructor(address, every = 30_000) {
    Object.assign(this, { address, every, devices: new Map(), sent: 0 });
  }
  async open() {
    this.socket = dgram.createSocket("udp4");
    await new Promise((res) => this.socket.bind(0, this.address, res));
    this.socket.setMulticastInterface(this.address);
    this.socket.setMulticastLoopback(true);
  }
  close() {
    for (const t of this.devices.values()) clearInterval(t);
    this.socket.close();
  }
  tell(d, gone = false) {
    for (const s of d.streams) {
      this.sent += 1;
      this.socket.send(d.packet(s, gone), 9875, SAP);
    }
  }
  up(d) {
    this.tell(d);
    this.devices.set(d, setInterval(() => this.tell(d), this.every * (0.95 + Math.random() * 0.1)));
  }
  down(d, goodbye) {
    clearInterval(this.devices.get(d));
    this.devices.delete(d);
    if (goodbye) this.tell(d, true);
  }
}

/** RTP of one stream (L24, 48 kHz, 2 channels, 1 ms), a constant value in every sample; `stop()` ends it. */
export function sendAudio(address, group, port, value) {
  const socket = dgram.createSocket("udp4");
  const ssrc = (Math.random() * 2 ** 32) >>> 0;
  let [seq, sent, timer] = [0, 0, null];
  const packet = Buffer.alloc(12 + 48 * 6);
  packet[0] = 0x80;
  packet[1] = 97;
  packet.writeUInt32BE(ssrc, 8);
  for (let i = 0; i < 96; i++) packet.writeIntBE(value, 12 + 3 * i, 3);
  socket.bind(0, address, () => {
    socket.setMulticastInterface(address);
    socket.setMulticastLoopback(true);
    const start = performance.now();
    timer = setInterval(() => {
      for (const due = performance.now() - start; sent < due; sent++) {
        packet.writeUInt16BE(seq++ & 0xffff, 2);
        packet.writeUInt32BE((sent * 48) >>> 0, 4);
        socket.send(Buffer.from(packet), port, group);
      }
    }, 2);
  });
  return { stop: () => (clearInterval(timer), socket.close()) };
}
