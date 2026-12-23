// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// A headless Chrome (DevTools protocol) or Firefox (WebDriver BiDi), for how the routing page
// does in a large network: just enough to open a page and run a script in it.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { temp, track, until } from "./bench.mjs";

let count = 0;

async function connect(url) {
  const ws = new WebSocket(url);
  await new Promise((res, rej) => ((ws.onopen = res), (ws.onerror = () => rej(new Error("no connection")))));
  let next = 1;
  const waiting = new Map();
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    if (m.error) w.rej(new Error(m.message ?? m.error.message));
    else w.res(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((res, rej) => {
      // A browser that does not answer ends the scene, and the error says where.
      const limit = setTimeout(() => rej(new Error(`${method}: no answer in 300 s`)), 300_000);
      const ended = (f) => (x) => (clearTimeout(limit), f(x));
      waiting.set(next, { res: ended(res), rej: ended(rej) });
      ws.send(JSON.stringify({ id: next++, method, params, sessionId }));
    });
  return { ws, send };
}

async function chrome(bin) {
  const profile = join(temp, `chrome-${++count}`);
  const args = ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--no-default-browser-check", "--disable-gpu", "--no-sandbox", "--window-size=1400,1000", "about:blank"];
  const child = track(spawn(bin, args, { stdio: "ignore", detached: false }));
  const file = join(profile, "DevToolsActivePort");
  const port = await until("Chrome", () => existsSync(file) && readFileSync(file, "utf8").split("\n")[0]);
  const version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
  const { ws, send } = await connect(version.webSocketDebuggerUrl);
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Page.enable", {}, sessionId);
  return {
    name: "Chrome",
    child,
    navigate: (url) => send("Page.navigate", { url }, sessionId),
    async evaluate(expression) {
      const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, sessionId);
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
      return r.result.value;
    },
    screenshot: async () => (await send("Page.captureScreenshot", { format: "png" }, sessionId)).data,
    /** Where the time of `run()` goes, in ms: script, style and layout, and the functions with the most of their own. */
    async profile(run) {
      await send("Performance.enable", {}, sessionId);
      await send("Profiler.enable", {}, sessionId);
      const read = async () => Object.fromEntries((await send("Performance.getMetrics", {}, sessionId)).metrics.map((m) => [m.name, m.value]));
      const before = await read();
      await send("Profiler.start", {}, sessionId);
      await run();
      const { profile } = await send("Profiler.stop", {}, sessionId);
      const after = await read();
      const own = new Map();
      const at = new Map(profile.nodes.map((n) => [n.id, n]));
      profile.samples.forEach((id, i) => {
        const f = at.get(id).callFrame;
        const name = `${f.functionName || "(anonymous)"} ${f.url.split("/").pop()}:${f.lineNumber + 1}`;
        own.set(name, (own.get(name) ?? 0) + profile.timeDeltas[i] / 1000);
      });
      const ms = (k) => Math.round(1000 * (after[k] - before[k]));
      return {
        task: ms("TaskDuration"),
        script: ms("ScriptDuration"),
        style: ms("RecalcStyleDuration"),
        layout: ms("LayoutDuration"),
        layouts: after.LayoutCount - before.LayoutCount,
        own: [...own].filter(([n]) => !/^\((idle|program)\)/.test(n)).sort((a, b) => b[1] - a[1]).slice(0, 12).map(([n, t]) => `${Math.round(t)} ${n}`),
      };
    },
    close: () => (ws.close(), child.kill("SIGKILL")),
  };
}

async function firefox(bin) {
  const profile = join(temp, `firefox-${++count}`);
  mkdirSync(profile);
  writeFileSync(join(profile, "user.js"), ['user_pref("browser.startup.page", 0);', 'user_pref("app.normandy.enabled", false);', 'user_pref("datareporting.policy.dataSubmissionEnabled", false);', ""].join("\n"));
  const port = 9300 + count;
  const child = track(spawn(bin, ["--headless", "--no-remote", "--profile", profile, "--remote-debugging-port", String(port)], { stdio: "ignore" }));
  const { ws, send } = await until("Firefox", () => connect(`ws://127.0.0.1:${port}/session`).catch(() => null), 60_000, 500);
  await send("session.new", { capabilities: {} });
  // The tab it starts with: headless Firefox 150 does not answer when asked for a new one in front.
  const { context } = (await send("browsingContext.getTree")).contexts[0];
  await send("browsingContext.setViewport", { context, viewport: { width: 1400, height: 1000 } });
  return {
    name: "Firefox",
    child,
    navigate: (url) => send("browsingContext.navigate", { context, url, wait: "none" }),
    // The scripts here give JSON text, which needs no reading of BiDi's own value types.
    async evaluate(expression) {
      const r = await send("script.evaluate", { expression, target: { context }, awaitPromise: true, resultOwnership: "none" });
      if (r.type === "exception") throw new Error(r.exceptionDetails.text);
      return r.result.value;
    },
    screenshot: async () => (await send("browsingContext.captureScreenshot", { context })).data,
    close: () => (ws.close(), child.kill("SIGKILL")),
  };
}

export const open = { chrome, firefox };

/** The memory of a process and all it started, in MiB (proportional set size). */
export function treeMemory(pid) {
  const parents = new Map();
  for (const p of readdirSync("/proc").filter((x) => /^\d+$/.test(x))) {
    try {
      parents.set(Number(p), Number(readFileSync(`/proc/${p}/stat`, "utf8").split(") ").pop().split(" ")[1]));
    } catch {
      // ended meanwhile
    }
  }
  const mine = (p) => p === pid || (parents.has(p) && parents.get(p) > 1 && mine(parents.get(p)));
  let kib = 0;
  for (const p of parents.keys()) {
    if (!mine(p)) continue;
    try {
      kib += Number(readFileSync(`/proc/${p}/smaps_rollup`, "utf8").match(/^Pss:\s+(\d+)/m)?.[1] ?? 0);
    } catch {
      // ended meanwhile
    }
  }
  return kib / 1024;
}
