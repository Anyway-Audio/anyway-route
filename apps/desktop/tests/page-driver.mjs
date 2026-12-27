// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The desktop app's window as a browser for the routing page's own end-to-end test
// (page/tests/e2e.mjs, DRIVER): WebKitWebDriver drives the web view inside the running app, built
// with the feature `fake-core` (it opens the page of the address it is given). See tests/page.sh.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const APP = resolve(process.env.APP ?? "target/debug/anyway-desktop");

/** The smallest the app's window gets (src/place.rs, SMALLEST), and the size of a phone's screen here:
 * narrow enough for the page's own narrow drawing (below 700 px). */
const SMALLEST = { width: 480, height: 360 };
const NARROW = { width: 480, height: 844 };

/** What this browser cannot do: the test goes on with the next scene. */
const notHere = (what) => Object.assign(new Error(what), { notHere: true });

export async function start({ freePort, until }) {
  const port = await freePort();
  const home = mkdtempSync(join(tmpdir(), "anyway-page-"));
  process.on("exit", () => rmSync(home, { recursive: true, force: true }));
  const env = { ...process.env, XDG_CONFIG_HOME: join(home, "config"), XDG_DATA_HOME: join(home, "data"), XDG_CACHE_HOME: join(home, "cache") };
  const child = spawn("WebKitWebDriver", [`--port=${port}`], { stdio: "ignore", env: { ...env, TAURI_WEBVIEW_AUTOMATION: "true" } });
  const call = async (method, path, body, wait = 60000) => {
    const r = await fetch(`http://127.0.0.1:${port}${path}`, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(wait) });
    const { value } = await r.json();
    if (!r.ok) throw new Error(`${value.error}: ${value.message}`);
    return value;
  };
  await until("WebKitWebDriver", () => call("GET", "/status"));
  const { sessionId } = await call("POST", "/session", { capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary: APP, args: [] } } } });
  const s = (method, path, body, wait) => call(method, `/session/${sessionId}${path}`, body, wait);
  await s("POST", "/timeouts", { script: 50000 });
  const errors = [];
  const evaluate = async (expression) => {
    // Written into the script: the page's security policy allows no eval.
    let body = `return (${expression}\n);`;
    try {
      new Function(body);
    } catch {
      body = expression; // statements, whose value nobody asks for
    }
    const r = await s("POST", "/execute/async", {
      script: `const done = arguments[arguments.length - 1];
        const said = () => (window.__errors ?? []).splice(0);
        Promise.resolve().then(() => { ${body} }).then((v) => done({ v: JSON.stringify(v) ?? "null", said: said() }), (e) => done({ e: String(e?.stack ?? e), said: said() }));`,
      args: [],
    });
    errors.push(...r.said);
    if ("e" in r) throw new Error(r.e);
    // As text: WebKit's WebDriver sorts an object's keys.
    return JSON.parse(r.v);
  };
  const at = ({ x, y }) => ({ x: Math.round(x), y: Math.round(y), origin: "viewport", duration: 0 });
  const act = (steps) => s("POST", "/actions", { actions: [{ type: "pointer", id: "mouse", parameters: { pointerType: "mouse" }, actions: steps }] });
  const down = { type: "pointerDown", button: 0 };
  const up = { type: "pointerUp", button: 0 };
  const KEYS = { Enter: "\uE007", Tab: "\uE004", Escape: "\uE00C", ArrowDown: "\uE015", Control: "\uE009" };
  const keys = (...steps) => s("POST", "/actions", { actions: [{ type: "key", id: "keys", actions: steps.map(([type, k]) => ({ type, value: KEYS[k] ?? k })) }] });
  const shot = () => s("GET", "/screenshot");
  return {
    child,
    /** WebKit's mouse is pointer 1, as Chrome's. */
    mousePointer: 1,
    evaluate,
    errors,
    close: () => s("DELETE", "").catch(() => {}),
    async before() {
      throw notHere("a script before the page's own: WebDriver has none");
    },
    async navigate(url) {
      // The window has no empty page: the next address is loaded anew all the same.
      if (url === "about:blank") return;
      const { host, origin } = new URL(url);
      if (!(await s("GET", "/url")).startsWith(`${origin}/`)) {
        // The person's own way to another engine: the running app is given its address.
        const r = spawnSync(APP, ["--engine", host], { env, timeout: 20000, encoding: "utf8" });
        if (r.status !== 0) throw new Error(`the app did not take ${host}: ${r.stderr}`);
        await until(`the app on ${host}`, async () => (await s("GET", "/url")).startsWith(`${origin}/`));
      }
      await s("POST", "/url", { url });
      errors.length = 0;
      await s("POST", "/execute/sync", {
        script: `window.__errors = []; const note = (t) => window.__errors.push(String(t));
          addEventListener("error", (e) => note(e.message)); addEventListener("unhandledrejection", (e) => note(e.reason?.stack ?? e.reason));
          const was = console.error; console.error = (...a) => { note(a.join(" ")); was(...a); };`,
        args: [],
      });
    },
    click: (p) => act([{ type: "pointerMove", ...at(p) }, down, up]),
    drag: (a, b) => act([{ type: "pointerMove", ...at(a) }, down, ...Array.from({ length: 10 }, (_, i) => ({ type: "pointerMove", ...at({ x: a.x + ((b.x - a.x) * (i + 1)) / 10, y: a.y + ((b.y - a.y) * (i + 1)) / 10 }), duration: 20 })), up]),
    move: (p) => act([{ type: "pointerMove", ...at(p) }]),
    mouseDown: (p) => act([{ type: "pointerMove", ...at(p) }, down]),
    mouseUp: () => act([up]),
    wheel: (p, dy) => s("POST", "/actions", { actions: [{ type: "wheel", id: "wheel", actions: [{ type: "scroll", ...at(p), deltaX: 0, deltaY: Math.round(dy) }] }] }),
    async tap() {
      throw notHere("a finger");
    },
    key: (k) => keys(["keyDown", k], ["keyUp", k]),
    keyDown: (k) => keys(["keyDown", k]),
    keyUp: (k) => keys(["keyUp", k]),
    dragTo: (p) => act([{ type: "pointerMove", ...at(p) }]),
    async second() {
      throw notHere("a second person's window: the app is one");
    },
    async viewport(phone, width = 1280, height = 1000) {
      if (phone) {
        // As the other browsers have it: a phone's own size (theirs is 390x844) unless another is named.
        if (height === 1000) height = NARROW.height;
        if (width === 1280 || (width === 390 && height === NARROW.height)) width = NARROW.width;
        if (width < SMALLEST.width || height < SMALLEST.height) throw notHere(`a screen of ${width}x${height}: the app's window is ${SMALLEST.width}x${SMALLEST.height} at least`);
      }
      // The page's own size: the window's is larger by the menu bar.
      for (let i = 0; i < 5; i++) {
        const { w, h } = await s("POST", "/execute/sync", { script: "return { w: innerWidth, h: innerHeight }", args: [] });
        if (w === width && h === height) return;
        const r = await s("GET", "/window/rect");
        await s("POST", "/window/rect", { width: r.width + width - w, height: r.height + height - h });
        await sleep(300);
      }
    },
    clip: shot,
    screenshot: shot,
  };
}
