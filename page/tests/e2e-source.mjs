// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Two scenes of e2e.mjs, each on a cable of its own. "dantesource": a Dante device to be received, in
// steps; each is done only once the engine has seen it. "sdp": a send's description seen and copied, and
// one pasted for a stream that nobody announces, then routed. The Dante device and the senders are made
// up here: what they announce (multicast DNS, SAP) and the packets they send.
import dgram from "node:dgram";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { newSendPlan, portCountPlan, portsOf, routePlan, sendsOf, subscriptionsOf } from "../page.mjs";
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
  const core = label === "DS" ? 65001 : 65002; // (The network is these scenes' own; the engine of the first still runs in the second.)
  const A = await startEngine(label, ["--page", PAGE, "--ws-port", String(core), "--domain", "42", "--card", "null"], web, { name: "Console", at: HERE });
  const a = await checker(A);
  for (const output of [true, false]) for (const op of portCountPlan(a, output, 2).ops) await a.call(op.method, op.args);
  await until("its channels", () => portsOf(a.snapshot()).inputs.length === 2 && portsOf(a.snapshot()).outputs.length === 2);
  for (const op of newSendPlan(a, send, [1, 2]).ops) await a.call(op.method, op.args);
  await until("the send", () => sendsOf(a.snapshot()).some((s) => s.name === send && s.destination));
  await viewport(browser, false);
  await browser.navigate(`http://${HERE}:${web}/`);
  await until("the matrix", () => browser.evaluate(`document.querySelectorAll('#matrix button.x').length > 0`), 30000);
  return { a, core };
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
    const facts = () => browser.evaluate(`[...document.querySelectorAll('#device dl.facts dt')].map((x) => x.textContent + ' ' + x.nextElementSibling.textContent).join(', ')`);
    await until("its maker", async () => /Maker Example/.test(await facts()), 20000).catch(() => {});
    ok(/Maker Example/.test(await facts()) && !/Model|Firmware/.test(await facts()), `Dante source: what the device says of itself, and only that (${await facts()})`);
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

export async function descriptions(browser, t) {
  const { ok, until, lockTo } = t;
  const pressOn = async (b, of) => {
    await b.evaluate(`document.querySelector(${JSON.stringify(of)})?.scrollIntoView({ block: 'center' })`);
    await t.pressOn(b, of);
  };
  const { a, core } = await one(browser, t, "SD", "Choir mix");
  const group = "239.69.31.2";
  const silent = await sound(HERE, group);
  try {
    const send = sendsOf(a.snapshot()).find((s) => s.name === "Choir mix");
    await browser.evaluate(`location.hash = [...document.querySelectorAll('#matrix a')].find((x) => x.textContent === 'Console').getAttribute('href')`);
    const button = `#device button[data-focus="sdp"][data-id="${send.id}"]`;
    await until("the button SDP", () => browser.evaluate(`Boolean(document.querySelector('${button}'))`), 30000);
    await pressOn(browser, button);
    const own = `document.querySelector('#device textarea[data-focus="sdp-own"]')`;
    await until("the description", () => browser.evaluate(`Boolean(${own})`));
    const lines = (s) => s.trim().split(/\r?\n/).join("|");
    const shown = lines(await browser.evaluate(`${own}.value`));
    const served = lines(await (await fetch(`http://${HERE}:${core}/sdp/${send.id}`)).text());
    ok(shown.startsWith("v=0|") && shown.includes("s=Choir mix") && shown === served, `SDP: a send's description is shown as the engine serves it (${shown === served ? shown : `${shown} / ${served}`})`);
    await browser.evaluate(`window.__copied = ''; document.addEventListener('copy', () => { const f = document.activeElement; window.__copied = f.value.slice(f.selectionStart, f.selectionEnd); })`);
    await pressOn(browser, `#device button[data-focus="sdp-copy"]`);
    await until("it is copied", async () => lines(await browser.evaluate("window.__copied")) === shown);
    ok(/Stream description copied/.test(await browser.evaluate("document.body.innerText")), "SDP: Copy copies all of it, on a page of plain http");

    const text = `document.querySelector('#device textarea[data-edit="sdp-text"]')`;
    ok(await browser.evaluate(`document.querySelector('#device button[data-edit="sdp-add"]').disabled && ${text}.readOnly`), "SDP: Locked, none can be added");
    await browser.evaluate(`location.hash = '#'`);
    await lockTo(browser, "direct");
    await browser.evaluate("history.back()");
    await until("the field", () => browser.evaluate(`Boolean(${text}) && !${text}.readOnly`), 10000);
    const paste = async (s) => {
      await browser.evaluate(`(() => { const f = ${text}; f.focus(); f.value = ${JSON.stringify(s)}; f.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      await pressOn(browser, `#device button[data-edit="sdp-add"]`);
    };
    const why = (re) => until(String(re), async () => re.test(await browser.evaluate(`document.querySelector('#device .sdp .problem')?.textContent ?? ''`)), 10000);
    const good = described("Organ loft", "192.0.2.50", group);
    await paste(good.replace("239.69.31.2", "<img src=x onerror=window.__bad=1>"));
    await why(/^line 4: .*<img src=x/);
    ok((await browser.evaluate(`document.querySelectorAll('#device img').length + (window.__bad ?? 0)`)) === 0, "SDP: a refusal names the line, and what was pasted is never part of the page");
    await pictures(browser, t, "sdp-refused");
    await paste(`${good}${"a=x\r\n".repeat(2000)}`);
    await why(/^4096 bytes at most$/);
    ok(subscriptionsOf(a.snapshot()).length === 0, "SDP: what is refused is not sent to the engine");

    await paste(good);
    const sub = await until("the engine has it", () => subscriptionsOf(a.snapshot())[0], 10000);
    ok(sub.name === "Organ loft" && sub.destination === "239.69.31.2:5004" && sub.map.length === 0, `SDP: pasted, the engine has the stream (${sub.name}, ${sub.destination})`);
    await until("the field is empty", () => browser.evaluate(`${text}.value === ''`), 10000);
    await pictures(browser, t, "sdp");
    await browser.evaluate(`location.hash = '#'`);
    const row = `[...document.querySelectorAll('#matrix tr')].filter((r) => r.querySelector('button.x'))`;
    const crosses = () => browser.evaluate(`[...document.querySelectorAll('#matrix button.x')].filter((b) => /Organ loft/.test(b.getAttribute('aria-label') ?? b.title)).length`);
    await until("its crosspoints", async () => (await crosses()) === 4, 20000).catch(async () => console.log(await browser.evaluate(`JSON.stringify(${row}.map((r) => r.outerHTML.slice(0, 600)))`)));
    ok((await crosses()) === 4, `SDP: it has a row for each of its channels (${await crosses()} crosspoints)`);
    await browser.evaluate(`[...document.querySelectorAll('#matrix button.x')].find((b) => /Organ loft/.test(b.getAttribute('aria-label') ?? b.title)).click()`);
    await until("it is routed and plays", () => subscriptionsOf(a.snapshot()).length === 1 && subscriptionsOf(a.snapshot())[0].map.length === 1 && a.states?.some((s) => s.fine === 3), 60000);
    ok(true, "SDP: pressed in the matrix, the stream that nobody announces plays");
    await pictures(browser, t, "sdp-matrix");
    const head = () => browser.evaluate(`[...document.querySelectorAll('#matrix tr.device th.rh, #matrix th.missing')].map((h) => (h.classList.contains('missing') ? '!' : '') + h.innerText.trim()).join(' | ')`);
    ok(/Added by description/.test(await head()) && !/Not found|!|no name/.test(await head()), `SDP: it stands under its own heading, which is no fault (${await head()})`);
    // Its only route off: it stays, and says so.
    await browser.evaluate(`[...document.querySelectorAll('#matrix button.x')].find((b) => /Organ loft/.test(b.getAttribute('aria-label') ?? b.title)).click()`);
    await until("no outputs", () => a.states?.some((s) => s.fine === 7) && subscriptionsOf(a.snapshot())[0]?.map.length === 0, 15000).catch(() => {});
    ok(subscriptionsOf(a.snapshot()).length === 1 && subscriptionsOf(a.snapshot())[0].map.length === 0, `SDP: with its last route off it is still there (${JSON.stringify(a.states)})`);
    ok((await crosses()) === 4 && /Added by description/.test(await head()), "SDP: and can be routed again");
    await pictures(browser, t, "sdp-no-outputs");
    // Four more, each with no output: one line a stream, and one for all of them.
    await browser.evaluate(`location.hash = [...document.querySelectorAll('#matrix a')].find((x) => x.textContent === 'Console').getAttribute('href')`);
    await until("the field again", () => browser.evaluate(`Boolean(${text}) && !${text}.readOnly`), 10000);
    for (const [i, name] of ["Bells", "Vestry", "Porch", "Crypt"].entries()) {
      await paste(described(name, "192.0.2.50", `239.69.31.${10 + i}`));
      await until(`${name} is there`, () => subscriptionsOf(a.snapshot()).length === i + 2, 10000);
    }
    await browser.evaluate(`location.hash = '#'`);
    const lineTexts = () => browser.evaluate(`[...document.querySelectorAll('#orphans li span')].map((x) => x.textContent).join(' | ')`);
    await until("a line each", async () => (await lineTexts()).split(" | ").length === 6, 20000).catch(() => {});
    ok((await lineTexts()) === "Console · Organ loft | Console · Bells | Console · Vestry | Console · Porch | Console · Crypt | Console · 5 subscriptions on no output", `SDP: a line and a Remove for each stream, and one for all (${await lineTexts()})`);
    await browser.evaluate(`document.querySelector('#orphans').scrollIntoView({ block: 'center' })`);
    await pictures(browser, t, "sdp-remove-lines");
    const remove = async (of) => {
      await browser.evaluate(`[...document.querySelectorAll('#orphans button')].find((b) => b.getAttribute('aria-label') === ${JSON.stringify(of)}).click()`);
      await until("the question", () => browser.evaluate(`document.querySelector('dialog')?.open ?? false`));
      await browser.evaluate(`[...document.querySelectorAll('dialog button')].find((b) => b.textContent === 'Remove').click()`);
    };
    const held = () => subscriptionsOf(a.snapshot()).map((s) => s.name).join(",");
    await remove("Remove Vestry on Console");
    ok(await until("Vestry gone", () => held() === "Organ loft,Bells,Porch,Crypt", 10000).catch(() => false), `SDP: Remove takes away that one stream (${held()})`);
    await remove("Remove Organ loft on Console");
    await until("three lines", async () => (await lineTexts()) === "Console · Bells | Console · Porch | Console · Crypt", 10000).catch(() => {});
    ok((await lineTexts()) === "Console · Bells | Console · Porch | Console · Crypt", `SDP: with three there is no line for all (${await lineTexts()})`);
    for (const [i, name] of ["Bells", "Porch", "Crypt"].entries()) {
      await remove(`Remove ${name} on Console`);
      await until(`${name} gone`, () => subscriptionsOf(a.snapshot()).length === 2 - i, 10000);
    }
    ok(await until("all gone", () => subscriptionsOf(a.snapshot()).length === 0, 10000).catch(() => false), "SDP: Remove takes the last away");
  } finally {
    silent();
  }
}
