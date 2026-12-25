// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The app itself on Linux, on a screen and a session bus of its own (Xvfb, openbox,
// dbus-run-session): a hostile engine's page inside its window, driven over WebDriver
// (WebKitWebDriver); the tray, the notifications, closing, a second start. The app is built with
// the feature `fake-core`, whose file (src/fake.rs) this test writes.
//
//   APP=target/debug/anyway-desktop node tests/live.mjs
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
if (!process.env.ANYWAY_LIVE) {
  const r = spawnSync("dbus-run-session", ["--", "xvfb-run", "-a", "-s", "-screen 0 1400x1000x24", process.execPath, fileURLToPath(import.meta.url)], {
    stdio: "inherit",
    env: { ...process.env, ANYWAY_LIVE: "1", GDK_BACKEND: "x11", WAYLAND_DISPLAY: "" },
  });
  process.exit(r.status ?? 1);
}

const APP = resolve(process.env.APP ?? "target/debug/anyway-desktop");
const temp = mkdtempSync(join(tmpdir(), "anyway-live-"));
const started = [];
let failures = 0;
const ok = (cond, what) => {
  console.log(`${cond ? "ok  " : "FAIL"} ${what}`);
  if (!cond) failures += 1;
  return cond;
};
async function until(what, fn, ms = 15000) {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    try {
      last = await fn();
      if (last) return last;
    } catch (e) {
      last = e;
    }
    await sleep(100);
  }
  throw new Error(`timed out: ${what}${last instanceof Error ? ` (${last.message})` : ""}`);
}
const run = (cmd, ...args) => spawnSync(cmd, args, { encoding: "utf8" }).stdout.trim();

// --- the browser the app opens for outside links: writes them down
const bin = join(temp, "bin");
mkdirSync(bin);
const opened = join(temp, "opened.txt");
writeFileSync(opened, "");
writeFileSync(join(bin, "xdg-open"), `#!/bin/sh\necho "$1" >> ${opened}\n`);
chmodSync(join(bin, "xdg-open"), 0o755);
const browsed = () => readFileSync(opened, "utf8").split("\n").filter(Boolean);

// --- servers: an engine's page, and somebody else's
const seen = [];
function serve(name, answer) {
  return new Promise((res) => {
    const s = http.createServer((q, a) => {
      seen.push(`${name} ${q.method} ${q.url}`);
      answer(q, a);
    });
    s.listen(0, "127.0.0.1", () => res({ s, origin: `http://127.0.0.1:${s.address().port}` }));
  });
}
const html = (a, body) => a.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><title>x</title>${body}`);
const other = await serve("other", (q, a) => html(a, "<h1 id=other>somebody else's</h1>"));
const engine = await serve("engine", (q, a) => {
  if (q.url.startsWith("/held")) return; // never answered: the page asks for it and stays
  if (q.url === "/away") return a.writeHead(302, { location: `${other.origin}/redirected` }).end();
  if (q.url === "/file") return a.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": "attachment; filename=x.bin" }).end("x");
  html(a, `<h1 id=engine>${q.url}</h1>`);
});

// --- the fake core's file
const script = join(temp, "core.json");
const tell = (state) => {
  writeFileSync(`${script}.new`, JSON.stringify(state));
  renameSync(`${script}.new`, script);
};
const engines = [
  { id: "a1", name: "Stagebox A", state: "ok", ok: true, answers: true, chosen: true },
  { id: "b2", name: "Console & <b>FOH</b>", state: "ok", ok: true, answers: true, here: true },
];
const page = (visit = 1, more = {}) => ({ title: "Stagebox A", summary: "2 engines, all well", engines, page: [`${engine.origin}/`, visit], ...more });
const lost = (more = {}) => ({
  title: "Stagebox A: not reachable",
  summary: "1 of 2 engines not reachable",
  problem: true,
  engines: [{ ...engines[0], state: "not reachable since 14:02", ok: false, answers: false }, engines[1]],
  say: ["Stagebox A is not reachable", "Not reachable since 14:02. Looking for it."],
  gap: "Nothing was watched from 02:10 to 07:55.",
  ...more,
});

// --- the desktop's side of the bus
const session = spawn("python3", [join(HERE, "session.py")], { stdio: ["pipe", "pipe", "inherit"] });
started.push(session);
const heard = [];
createInterface({ input: session.stdout }).on("line", (l) => heard.push(JSON.parse(l)));
const bus = async (line) => {
  const from = heard.length;
  session.stdin.write(`${line}\n`);
  const a = await until(`the bus answers "${line}"`, () => heard.slice(from).find((h) => "done" in h || "menu" in h || "error" in h));
  if (a.error) throw new Error(a.error);
  return a;
};
const notices = () => heard.filter((h) => h.notice).map((h) => h.notice);

// --- WebDriver
const env = {
  ...process.env,
  PATH: `${bin}:${process.env.PATH}`,
  XDG_CONFIG_HOME: join(temp, "config"),
  XDG_DATA_HOME: join(temp, "data"),
  XDG_CACHE_HOME: join(temp, "cache"),
  ANYWAY_FAKE_CORE: script,
  TAURI_WEBVIEW_AUTOMATION: "true",
};
const PORT = 4444 + Math.floor(Math.random() * 2000);
async function call(method, path, body, wait = 20000) {
  const r = await fetch(`http://127.0.0.1:${PORT}${path}`, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(wait) });
  const { value } = await r.json();
  if (!r.ok) throw new Error(`${path}: ${value.error}: ${value.message}`);
  return value;
}
let id = null;
/** What the driver and the app print. */
const log = [];
const evaluate = (source, ...args) => call("POST", `/session/${id}/execute/async`, { script: `const done = arguments[arguments.length - 1]; (async () => { ${source} })().then((v) => done({ v }), (e) => done({ e: String(e?.message ?? e) }));`, args }).then((r) => {
  if (r.e !== undefined) throw new Error(r.e);
  return r.v;
});
const where = () => call("GET", `/session/${id}/url`);
// Asked again and again while pages change: a question the driver loses with the page it was put to
// is not waited for.
const shown = (sel) => call("POST", `/session/${id}/execute/sync`, { script: "return document.querySelector(arguments[0])?.innerText ?? null", args: [sel] }, 2000);
const windows = () => run("xdotool", "search", "--onlyvisible", "--class", "anyway-desktop").split("\n").filter(Boolean).filter((w) => /Anyway/.test(run("xdotool", "getwindowname", w)));
const title = () => run("xdotool", "getwindowname", windows()[0]);
const state = () => {
  const all = run("xdotool", "search", "--class", "anyway-desktop").split("\n").filter((w) => /Anyway/.test(run("xdotool", "getwindowname", w)));
  return all.map((w) => run("xprop", "-id", w, "WM_STATE")).join(" ");
};
async function key(k) {
  run("xdotool", "windowactivate", "--sync", windows()[0]);
  run("xdotool", "key", k);
}

async function main() {
  await until("the bus", () => heard.some((h) => h.ready));
  const wm = spawn("openbox", [], { stdio: "ignore" });
  started.push(wm);
  await bus("tray on");
  tell(page());
  const driver = spawn("WebKitWebDriver", [`--port=${PORT}`], { env, stdio: ["ignore", "pipe", "pipe"] });
  started.push(driver);
  for (const s of [driver.stdout, driver.stderr]) createInterface({ input: s }).on("line", (l) => log.push(l));
  const cores = () => log.filter((l) => l.startsWith("fake core:"));
  await until("WebKitWebDriver", () => call("GET", "/status"));
  id = (await call("POST", "/session", { capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary: APP, args: [] } } } })).sessionId;

  // --- the window on the engine's page
  await until("the engine's page", async () => (await shown("#engine")) === "/");
  ok(/Stagebox A . Anyway$/.test(title()) && title().startsWith("TEST BUILD"), `the window names the engine, and a test build says so: "${title()}"`);

  // --- no IPC for it
  const acl = JSON.parse(readFileSync(join(HERE, "../gen/schemas/acl-manifests.json"), "utf8"));
  const commands = Object.entries(acl).flatMap(([plugin, m]) => {
    const all = Object.values(m.permissions).flatMap((p) => p.commands.allow);
    return [...new Set(all)].map((c) => `plugin:${plugin.replace(/^core:/, "")}|${c}`);
  });
  const tries = await evaluate(
    `const out = {};
     for (const c of [...arguments[0], "choose", "quit", "plugin:single-instance|x"]) {
       out[c] = await Promise.race([
         window.__TAURI_INTERNALS__.invoke(c, {}).then(() => "ANSWERED", (e) => "refused: " + e),
         new Promise((r) => setTimeout(() => r("no answer"), 3000)),
       ]);
     }
     return out;`,
    commands,
  );
  const answers = Object.entries(tries);
  const through = answers.filter(([, a]) => !/^refused: .*not allowed/.test(a));
  ok(answers.length > 100 && through.length === 0, `each of the ${answers.length} commands Tauri has is refused to the page ${JSON.stringify(through.slice(0, 4))}`);
  const raw = await evaluate(`
    const get = (u, o) => fetch(u, o).then(async (r) => r.status + " " + (await r.text()).slice(0, 80), (e) => "failed");
    return [await get("ipc://localhost/plugin%3Aapp%7Cversion", { method: "POST" }), await get("tauri://localhost/index.html"), typeof window.__TAURI__];`);
  ok(!/^200/.test(raw[0]) && raw[1] === "failed" && raw[2] === "undefined", `nor by hand: ${JSON.stringify(raw)}`);

  // --- it goes nowhere else
  const press = async (sel) => {
    const el = Object.values(await call("POST", `/session/${id}/element`, { using: "css selector", value: sel }))[0];
    await call("POST", `/session/${id}/element/${el}/click`, {});
  };
  // `source` run by the page; or, with `pressed`, put on a button the person presses: a web engine
  // opens a new window for nothing less.
  const stays = async (what, source, browser, pressed = false) => {
    await sleep(1100); // the app opens at most one page a second in the browser
    const before = browsed().length;
    const asked = seen.length;
    if (pressed) {
      await evaluate(`document.getElementById("try")?.remove(); const b = document.createElement("button"); b.id = "try"; b.textContent = "try"; b.onclick = () => { ${source} }; document.body.prepend(b)`);
      await press("#try");
    } else await evaluate(source);
    await sleep(700);
    const at = await where();
    const new_ = browsed().slice(before);
    const direct = seen.slice(asked).filter((s) => s.startsWith("other"));
    ok(at.startsWith(engine.origin) && JSON.stringify(new_) === JSON.stringify(browser) && direct.length === 0 && windows().length === 1, `${what}: the window stays${browser.length ? ", the browser opens it" : ", nothing opens"} (${JSON.stringify(new_)}${direct})`);
  };
  const o = other.origin;
  await stays("a script's location", `location.href = "${o}/1"`, [`${o}/1`]);
  await stays("a link", `const a = document.createElement("a"); a.href = "${o}/2"; document.body.append(a); a.click()`, [`${o}/2`]);
  await stays("a link to a new window", `const a = document.createElement("a"); a.href = "${o}/3"; a.target = "_blank"; document.body.append(a); a.click()`, [`${o}/3`], true);
  await stays("window.open", `window.open("${o}/4")`, [`${o}/4`], true);
  await stays("a redirect of its own server's", `location.href = "/away"`, [`${o}/redirected`]);
  await stays("a form sent elsewhere", `const f = document.createElement("form"); f.method = "post"; f.action = "${o}/5"; document.body.append(f); f.submit()`, [`${o}/5`]);
  await stays("fifty links at once", `for (let i = 0; i < 50; i++) { const a = document.createElement("a"); a.href = "${o}/many" + i; a.target = "_blank"; document.body.append(a); a.click(); }`, [`${o}/many0`], true);
  await stays("the app's own page", `location.href = "tauri://localhost/index.html"`, []);
  await stays("a request to the app without its token", `location.href = "tauri://localhost/do?choose=b2"`, []);
  await stays("a file", `location.href = "file:///etc/hostname"`, []);
  await stays("a program's link", `location.href = "mailto:a@example.com"`, []);
  await stays("a download", `location.href = "/file"`, []);
  ok(cores().length === 0, `the core was asked for nothing ${JSON.stringify(cores())}`);
  await evaluate(`location.href = "/inside"`);
  await until("its own pages", async () => (await shown("#engine")) === "/inside");
  ok(true, "within its own origin it goes where it likes");

  // --- lost, and back
  tell(lost({ notices: [["Stagebox A <b>lost</b>", "<a href='http://example.com'>Console & co</a>"]] }));
  await until("the app's own page", async () => (await shown("#heading")) === "Stagebox A is not reachable");
  ok(/not reachable . Anyway$/.test(title()) && (await shown("#lines")).includes("since 14:02"), "lost: the engine's page is gone, the app says so and since when");
  await until("the notification", () => notices().length === 1);
  ok(notices()[0].body === "&lt;a href='http://example.com'&gt;Console &amp; co&lt;/a&gt;", `one notification, a name in it is never markup: ${notices()[0].body}`);
  const bad = await bus("menu");
  tell(page(2));
  await until("the page again", async () => (await shown("#engine")) === "/");
  ok(true, "back: the page is loaded again by itself");

  // --- the tray
  const good = await bus("menu");
  const labels = (m) => m.menu.map((e) => e.label?.replaceAll("__", "_") ?? "-");
  ok(JSON.stringify(labels(good)) === JSON.stringify(["2 engines, all well", "Stagebox A: ok", "Console & <b>FOH</b> (this computer): ok", "-", "Open Anyway", "Quit: alerts stop, audio goes on"]), `the tray: ${JSON.stringify(labels(good))}`);
  ok(labels(bad)[1] === "Stagebox A: not reachable since 14:02" && bad.icon !== good.icon, "a lost engine is in the tray's words and its icon");
  ok(good.menu[1]["toggle-state"] === 1 && good.menu[2]["toggle-state"] === 0, "the engine in the window is marked");
  await key("ctrl+w");
  await until("the window hidden", () => windows().length === 0);
  await bus("press Open Anyway");
  await until("the window back", () => windows().length === 1);
  ok(true, "closed, the window is in the tray, and opens from it");
  await bus("press Console & <b>FOH</b> (this computer): ok");
  await until("the core asked", () => cores().includes("fake core: choose b2"));
  ok(true, "an engine is chosen from the tray");

  // --- the app's own page
  tell(page(3));
  await until("the page", async () => (await shown("#engine")) === "/");
  await key("ctrl+l");
  await until("the list", async () => (await shown("#heading")) === "Choose an engine");
  ok((await shown("#engines")).includes("Console & <b>FOH</b>"), "Ctrl+L: the list of engines, names as text");
  await evaluate(`document.getElementById("address").value = "nonsense"; document.querySelector("#by-address button").click()`);
  await until("what is wrong with it", async () => /no address/.test(await shown("#error")));
  ok(cores().at(-1) === "fake core: address nonsense" && (await shown("#heading")) === "Choose an engine", "an address that is none: said, and the page stays");
  await evaluate(`document.querySelector('#engines button[data-id="a1"]').click()`);
  await until("the page again", async () => (await shown("#engine")) === "/");
  ok(cores().at(-1) === "fake core: choose a1", "the same engine chosen again: back on its page");

  // --- forgetting all that do not answer
  const off = (n) => ({ ...lost(), engines: Array.from({ length: n }, (_, i) => ({ id: `c${i}`, name: `Box ${i}`, state: "off", ok: false, answers: false })) });
  tell(off(3));
  await until("three lost", async () => (await shown("#engines")).includes("Box 2"));
  await evaluate(`document.getElementById("forget-all").click()`);
  ok((await shown("#forget-question")) === "Forget 3 engines that do not answer?", "to forget all that do not answer is asked first, with their number");
  tell(off(2));
  await until("another number", async () => !(await shown("#engines")).includes("Box 2"));
  ok(await evaluate(`return document.getElementById("forget-ask").hidden`), "another number closes the question");
  await evaluate(`document.getElementById("forget-all").click(); document.getElementById("forget-yes").click()`);
  await until("asked", () => cores().at(-1) === "fake core: forget the lost");
  ok(true, "and a yes goes to the core");
  // A press on what has just come under the pointer.
  tell({ ...off(2), engines: [engines[1], ...off(2).engines] });
  await until("a row more", async () => (await shown("#engines")).includes("Console"));
  const asked = cores().length;
  await press("#engines li:nth-child(2) button");
  const held = await shown("#error");
  await sleep(1000);
  await press("#engines li:nth-child(2) button");
  await until("the second press", () => cores().length === asked + 1);
  ok(/moved as you pressed/.test(held), `a row that slid under the pointer takes no press and says so ("${held}"); the next press counts`);
  tell(page(5));
  await until("the page", async () => (await shown("#engine")) === "/");

  // --- a second start
  const second = (...args) => spawnSync(APP, args, { env: { ...env, TAURI_WEBVIEW_AUTOMATION: "" }, encoding: "utf8", timeout: 10000 });
  await key("ctrl+w");
  await until("the window hidden", () => windows().length === 0);
  const r = second();
  await until("the window back", () => windows().length === 1);
  ok(r.status === 0 && windows().length === 1, `a second start ends by itself (exit ${r.status}) and brings the first one's window back`);
  second("--engine", other.origin.slice(7));
  await until("the other engine", async () => (await shown("#other")) !== null);
  ok(cores().at(-1) === `fake core: address ${other.origin.slice(7)}`, "--engine of a second start is opened in the first one's window");

  // --- no tray
  await bus("tray off");
  const said = notices().length;
  await key("ctrl+w");
  await until("minimized", () => /Iconic/.test(state()));
  await until("why", () => notices().length === said + 1);
  ok(/no tray/.test(notices().at(-1).body), `without a tray the window is minimized, not hidden, and the app says why: "${notices().at(-1).body}"`);
  await bus(`click-notice ${notices().at(-1).id}`);
  await until("the window from the notification", () => /Normal/.test(state()));
  ok(true, "pressing a notification opens the window");
  await bus("tray on");
  await until("the icon registers again", () => heard.filter((h) => h.tray).length >= 2);
  await key("ctrl+w");
  await until("the window hidden", () => windows().length === 0);
  await bus("tray off");
  await until("minimized", () => /Iconic/.test(state()));
  ok(true, "the tray goes while the window is hidden: the window comes back, minimized");

  // --- a page that will not go: the window is made again without it. The driver's hold on the page
  // goes with it, so what is looked at from here on is the screen.
  await bus("tray on");
  tell(page(4));
  second();
  await until("the page", async () => (await shown("#engine")) === "/");
  await sleep(1100);
  const before = browsed().length;
  await evaluate(`onbeforeunload = () => "stay"; setInterval(() => { location.href = "/held" + Math.random() }, 5)`);
  await until("it is there", () => seen.some((s) => s.includes("/held")));
  tell(lost());
  await until("the page is gone", async () => {
    const n = seen.length;
    await sleep(600);
    return seen.length === n;
  });
  await until("a window", () => windows().length === 1);
  ok(/not reachable . Anyway$/.test(title()) && browsed().length === before, `a page that fights to stay is gone too, and opened nothing in the browser meanwhile: "${title()}"`);
  if (process.env.SHOTS) run("import", "-window", windows()[0], join(process.env.SHOTS, "after-held.png"));

  // --- quit, and the next start
  second();
  await until("the window", () => windows().length === 1);
  run("xdotool", "windowsize", "--sync", windows()[0], "900", "640");
  await sleep(500);
  await key("ctrl+q");
  await until("gone", () => spawnSync("pgrep", ["-x", "anyway-desktop", "-P", String(driver.pid)]).status !== 0);
  const place = JSON.parse(readFileSync(join(env.XDG_CONFIG_HOME, "audio.anyway.desktop/window.json"), "utf8"));
  ok(place.width === 900, `Ctrl+Q ends the app, and the window's size is kept (${JSON.stringify(place)})`);
}

try {
  if (!existsSync(APP)) throw new Error(`missing: ${APP}`);
  await main();
} catch (e) {
  failures += 1;
  console.log(`FAIL ${e.message}`);
  console.log(`--- at ${await where().catch(String)}: ${JSON.stringify(await call("POST", `/session/${id}/execute/sync`, { script: "return [document.title, document.body.innerText.slice(0, 400), typeof window.__show]", args: [] }, 5000).catch(String))}`);
  console.log(`--- said: ${log.slice(-8).join(" | ").slice(0, 900)}`);
} finally {
  for (const c of started) c.kill("SIGTERM");
  engine.s.close();
  other.s.close();
  await sleep(500);
  rmSync(temp, { recursive: true, force: true });
}
console.log(failures === 0 ? "live: all passed" : `live: ${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
