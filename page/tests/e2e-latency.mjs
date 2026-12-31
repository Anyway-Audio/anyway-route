// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore
/**
 * The whole path, from one engine's input to another's output, on a PipeWire of its own: clicks
 * go into the sender's card and come out of the receiver's Speakers, measured by
 * scripts/measure-latency.py. It is Route's own part alone: what is compared goes through one
 * PipeWire graph, so a sound card's blocks and converters are not in it, whatever the block
 * (LATENCY_QUANTUM). Those are measured with cables. 2026-12-31: 41.0 ms on PTP, 92.0 on
 * packet timing (LATENCY_WIFI=1).
 * Only by name (E2E_SCENE=latency), inside `scripts/test-pipewire-card.sh --run`. Needs numpy
 * (MEASURE_PYTHON names the Python that has it). LATENCY_SECONDS: how long (20).
 */
import { spawnSync } from "node:child_process";
import { cable } from "./e2e-lines.mjs";
import { newSendPlan, portsOf, routePlan } from "../page.mjs";

const TO = "10.77.0.1";
const FROM = "10.77.0.2";

export async function latency({ startEngine, checker, until, ok, pipewire, sleep, temp }) {
  if (!process.env.ANYWAY_ROUTE_PRIVATE_PIPEWIRE) throw new Error("run by scripts/test-pipewire-card.sh --run, on a private PipeWire");
  const node = (name, cls) =>
    pipewire("pw-cli", "create-node", "adapter", `{ factory.name = support.null-audio-sink node.name = ${name} media.class = ${cls} object.linger = true audio.position = [ FL FR ] session.suspend-timeout-seconds = 0 }`);
  // The clicks go out of `test.out`; `test.in` is what is recorded; the Speakers are `test.sys`.
  node("test.out", "Audio/Sink");
  node("test.in", "Audio/Source/Virtual");
  node("test.sys", "Audio/Sink");
  pipewire("pw-metadata", "-n", "default", "0", "default.configured.audio.sink", '{"name":"test.sys"}', "Spa:String:JSON");
  // LATENCY_QUANTUM: the frames PipeWire hands over at once (its own choice otherwise).
  if (process.env.LATENCY_QUANTUM) pipewire("pw-metadata", "-n", "settings", "0", "clock.force-quantum", process.env.LATENCY_QUANTUM);
  // A port by its node's name: { id, name }. Two engines have nodes of the same names here.
  const ports = (way, name) =>
    pipewire("pw-link", way, "-I")
      .split("\n")
      .map((l) => /^\s*(\d+)\s+(\S+):(\S+)\s*$/.exec(l))
      .filter((m) => m && m[2] === name)
      .map((m) => ({ id: m[1], name: m[3] }));
  const link = (from, to) => pipewire("pw-link", from.id, to.id);

  // Two computers on a cable of their own, on PTP, as wired ones are; LATENCY_WIFI=1: on loopback,
  // each on its own clock, as over Wi-Fi.
  const wifi = process.env.LATENCY_WIFI === "1";
  if (!wifi) cable([TO], temp);
  const place = (at, host) => (wifi ? { sound: false } : { sound: false, at, host });
  const to = await startEngine("to", ["--card", "virtual"], wifi ? null : 8080, place(TO, ""));
  const receiver = await checker(to);
  const before = new Set((await until("the receiver's card", () => { const p = ports("-i", "anyway_route.inputs"); return p.length ? p : null; }, 20000).catch(() => [])).map((p) => p.id));
  const from = await startEngine("from", ["--card", "virtual", "--no-speakers"], wifi ? null : 8080, place(FROM, "sender"));
  const sender = await checker(from);
  const card = await until("the sender's card", () => { const p = ports("-i", "anyway_route.inputs").filter((x) => !before.has(x.id)); return p.length ? p : null; }, 20000);
  for (const op of newSendPlan(sender.snapshot(), "Clicks", [1]).ops) await sender.call(op.method, op.args);

  const speaker = await until("the Speakers", () => portsOf(receiver.snapshot()).outputs.find((o) => o.index === 257), 20000);
  await until("routed", async () => {
    const plan = routePlan(receiver.snapshot(), { name: "Clicks", channel: 1, output: speaker.index }, true);
    if (plan.error) return null;
    for (const op of plan.ops) await receiver.call(op.method, op.args);
    return true;
  }, 20000);

  const [left, right] = await until("the clicks' ports", () => { const p = ports("-o", "test.out"); return p.length > 1 ? p : null; });
  const [straight, path] = await until("the recorder's ports", () => { const p = ports("-i", "test.in"); return p.length > 1 ? p : null; });
  link(left, straight);
  link(right, card[0]);
  link(ports("-o", "test.sys")[0], path);
  await sleep(Number(process.env.LATENCY_SETTLE ?? "20") * 1000); // the clock and the rate settle

  if (process.env.LATENCY_LOOK) console.log(pipewire("pw-top", "-b", "-n", "2"), pipewire("pw-link", "-l"), to.log(), from.log());
  const seconds = process.env.LATENCY_SECONDS ?? "20";
  const run = spawnSync(process.env.MEASURE_PYTHON ?? "python3", ["scripts/measure-latency.py", "--play", "test.out", "--record", "test.in", "--seconds", seconds, ...(process.env.LATENCY_KEEP ? ["--keep", process.env.LATENCY_KEEP] : [])], { encoding: "utf8" });
  if (run.status !== 0) throw new Error(`no measurement: ${run.stderr}\n${pipewire("pw-link", "-l")}\n${to.log().slice(-1500)}`);
  console.log(run.stdout.trim());
  const got = JSON.parse(run.stdout.trim().split("\n").at(-1));
  ok(got.lost === 0, `latency: every click came through (${got.clicks - got.lost} of ${got.clicks})`);
  ok(got.median_ms > 5 && got.median_ms < 150, `latency: input to output ${got.median_ms} ms`);
}
