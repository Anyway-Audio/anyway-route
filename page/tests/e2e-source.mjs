// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// A scene of e2e.mjs, on a cable of its own. "dantesource": a Dante device to be received, in steps; each
// is done only once the engine has seen it. The device is made up here: what it announces (multicast
// DNS, SAP) and the packets it sends.
import dgram from "node:dgram";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { newSendPlan, portCountPlan, portsOf, routePlan, sendsOf } from "../page.mjs";
import { announced, cable, HERE } from "./e2e-lines.mjs";

const BOX = ["Stagebox A", "020000fffe00000a", "192.0.2.31"];

/** A description of two channels, sent from `at` to `group`. */
const described = (name, at, group) =>
  ["v=0", `o=- 7 7 IN IP4 ${at}`, `s=${name}`, `c=IN IP4 ${group}/32`, "t=0 0", "m=audio 5004 RTP/AVP 97", "a=rtpmap:97 L24/48000/2", "a=ptime:1", "a=mediaclk:direct=0", ""].join("\r\n");

async function socket(at) {
  const s = dgram.createSocket({ type: "udp4", reuseAddr: true });
  await new Promise((r) => s.bind(0, at, r));
  s.setMulticastInterface(at);
  s.setMulticastTTL(8);
  return s;
}

/** Announces `sdp` from `at` by SAP (RFC 2974) once a second, until what it gives is called. */
async function sap(sdp, at) {
  const s = await socket(at);
  const head = Buffer.from([0x20, 0, 0x12, 0x34, ...at.split(".").map(Number)]);
  const packet = Buffer.concat([head, Buffer.from("application/sdp\0"), Buffer.from(sdp)]);
  const tell = () => s.send(packet, 9875, "239.255.255.255");
  tell();
  const telling = setInterval(tell, 1000);
  return () => {
    clearInterval(telling);
    s.close();
  };
}

/** Sends silence as L24, two channels, a packet a millisecond, from `at` to `group`, until what it gives is called. */
async function sound(at, group) {
  const s = await socket(at);
  let n = Date.now();
  const packet = Buffer.alloc(12 + 48 * 6);
  packet[0] = 0x80;
  packet[1] = 97;
  packet.writeUInt32BE(0x0a0b0c0d, 8);
  const sending = setInterval(() => {
    for (; n < Date.now(); n++) {
      packet.writeUInt16BE(n % 65536, 2);
      packet.writeUInt32BE((n * 48) % 2 ** 32, 4);
      s.send(Buffer.from(packet), 5004, group);
    }
  }, 2);
  return () => {
    clearInterval(sending);
    s.close();
  };
}

/** One engine with two outputs and a send, on a cable, its page open on a desktop. */
async function one(browser, t, label, send) {
  const { until, startEngine, checker, freePort, viewport, PAGE, temp } = t;
  cable([HERE, BOX[2]], temp);
  const web = await freePort(HERE);
  const A = await startEngine(label, ["--page", PAGE, "--domain", "42", "--card", "null"], web, { name: "Console", at: HERE });
  const a = await checker(A);
  for (const output of [true, false]) for (const op of portCountPlan(a, output, 2).ops) await a.call(op.method, op.args);
  await until("its channels", () => portsOf(a.snapshot()).inputs.length === 2 && portsOf(a.snapshot()).outputs.length === 2);
  for (const op of newSendPlan(a, send, [1, 2]).ops) await a.call(op.method, op.args);
  await until("the send", () => sendsOf(a.snapshot()).some((s) => s.name === send && s.destination));
  await viewport(browser, false);
  await browser.navigate(`http://${HERE}:${web}/`);
  await until("the matrix", () => browser.evaluate(`document.querySelectorAll('#matrix button.x').length > 0`), 30000);
  return { a };
}

const view = (browser) => browser.evaluate(`document.getElementById('device').innerText.replace(/\\s+/g, ' ')`);

/** A picture as wide as a desk's screen and one of a phone; the page is no wider than either. */
async function pictures(browser, t, name) {
  const { ok, viewport, screenshot, SHOTS } = t;
  for (const phone of [false, true]) {
    if (phone) await viewport(browser, true, 390, 844);
    await sleep(600);
    const wide = await browser.evaluate(`document.documentElement.scrollWidth - document.documentElement.clientWidth`);
    ok(wide <= 0, `${name}: nothing stands out at the side${phone ? " on a phone" : ""} (${wide})`);
    if (!SHOTS) continue;
    await browser.evaluate("window.scrollTo(0, 0)");
    await screenshot(browser, join(SHOTS, `${name}-${phone ? "phone" : "desktop"}.png`));
  }
  await viewport(browser, false);
}

export async function danteSource(browser, t) {
  const { ok, until } = t;
  const { a } = await one(browser, t, "DS", "Monitor feed");
  const stop = [await announced([BOX])];
  const steps = () => browser.evaluate(`[...document.querySelectorAll('#device .do.src li')].map((l) => l.lastElementChild.textContent)`);
  const step = (n, what, re, ms = 60000) => until(what, async () => re.test((await steps())[n] ?? ""), ms).then(() => ok(true, `Dante source: ${what}`));
  try {
    const link = `[...document.querySelectorAll('#matrix a')].find((x) => x.textContent === 'no AES67 flow')`;
    await until("the device with no flow", () => browser.evaluate(`Boolean(${link})`), 60000);
    await browser.evaluate(`${link}.click()`);
    await step(0, "the device is found, by whom", /^Done · Found by Console$/);
    const before = await steps();
    ok(before.length === 5 && before.slice(1).every((s) => !s.startsWith("Done")), `Dante source: nothing else is done (${JSON.stringify(before)})`);
    ok(before[1] === "Not visible from here" && before[2] === "Not visible from here", "Dante source: what no engine sees is said");
    const names = await view(browser);
    ok(/Device View, AES67 Config AES67 Mode Enabled/.test(names) && /Create Multicast Flow Stagebox A, AES67 Flow/.test(names), "Dante source: the steps name the places in Dante Controller");
    await pictures(browser, t, "dante-source-before");

    const group = "239.69.31.1";
    stop.push(await sap(described("Stagebox A : 2", BOX[2], group), BOX[2]), await sound(BOX[2], group));
    await step(3, "its flow is done once it is announced", /^Done · Stagebox A : 2, 2 ch, 239\.69\.31\.1:5004; seen by Console$/);
    const flow = await steps();
    ok(flow[4] === "Not routed" && flow[1] === "Not visible from here", `Dante source: then the route is next, and the mode still not seen (${JSON.stringify(flow)})`);
    for (const op of routePlan(a.snapshot(), { name: "Stagebox A : 2", channel: 1, output: 1 }, true).ops) await a.call(op.method, op.args);
    await step(4, "its route is done once it plays", /^Done · Plays on Console$/);
    await pictures(browser, t, "dante-source-after");
    // The packets stop: no route plays any more.
    stop.pop()();
    await until("the route is no longer done", async () => !(await steps())[4].startsWith("Done"), 60000);
    ok(true, `Dante source: silent again, it is not done ("${(await steps())[4]}")`);
  } finally {
    for (const f of stop) f();
  }
}
