// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The app itself on Linux, on a screen and a session bus of its own (Xvfb, openbox,
// dbus-run-session): a hostile engine's page inside its window, driven over WebDriver
// (WebKitWebDriver); the tray, the notifications, closing, a second start. The app is built with
// the feature `fake-core`, whose file (src/fake.rs) this test writes.
//
//   APP=target/debug/anyway-desktop node tests/live.mjs
import { spawn, spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { APP, HERE, answer, at, browsed, bus, engines, env, failed, finish, heard, key, lost, notices, ok, page, question, run, seen, serve, shoot, started, state, tell, title, until, windows } from "./desk.mjs";

const html = (a, body) => a.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><title>x</title>${body}`);
const other = await serve("other", (q, a) => html(a, "<h1 id=other>somebody else's</h1>"));
const engine = await serve("engine", (q, a) => {
  if (q.url.startsWith("/held")) return; // never answered: the page asks for it and stays
  if (q.url === "/away") return a.writeHead(302, { location: `${other.origin}/redirected` }).end();
  if (q.url === "/file") return a.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": "attachment; filename=x.bin" }).end("x");
  html(a, `<h1 id=engine>${q.url}</h1>`);
});
at.engine = engine.origin;

// --- WebDriver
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
  const through = answers.filter(([, a]) => /^ANSWERED/.test(a));
  ok(answers.length > 100 && through.length === 0, `none of the ${answers.length} commands Tauri has answers the page ${JSON.stringify(through.slice(0, 4))}`);
  const raw = await evaluate(`
    const get = (u, o) => fetch(u, o).then(async (r) => r.status + " " + (await r.text()).slice(0, 80), (e) => "failed");
    return [await get("ipc://localhost/plugin%3Aapp%7Cversion", { method: "POST" }), await get("tauri://localhost/index.html"), typeof window.__TAURI__, window.webkit?.messageHandlers?.ipc === undefined];`);
  ok(raw[0] === "failed" && raw[1] === "failed" && raw[2] === "undefined" && raw[3], `nor by hand: ${JSON.stringify(raw)}`);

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
  const link = (to, more = "") => `const a = document.createElement("a"); a.href = "${to}"; ${more} document.body.append(a); a.click()`;
  const known = "https://anyway.audio/";
  await stays("a script's location", `location.href = "${o}/1"`, []);
  await stays("a link nobody pressed", link(known), []);
  await stays("a redirect of its own server's", `location.href = "/away"`, []);
  await stays("a form sent elsewhere", `const f = document.createElement("form"); f.method = "post"; f.action = "${o}/5"; document.body.append(f); f.submit()`, []);
  await stays("a frame", `const f = document.createElement("iframe"); f.src = "${o}/6"; document.body.append(f)`, []);
  await stays("a frame made by a press", `const f = document.createElement("iframe"); f.src = "${o}/7"; document.body.append(f)`, [], true);
  await stays("a pressed link to the project's page", link(known + "x"), [known + "x"], true);
  await stays("a pressed link to a new window", link(known + "y", `a.target = "_blank";`), [known + "y"], true);
  await stays("fifty links at one press", `for (let i = 0; i < 50; i++) { ${link(`${known}many`, `a.target = "_blank";`).replaceAll("const a", "var a")} }`, [`${known}many`], true);
  ok(!question(), "none of it asked anything");
  // Elsewhere: the person is asked, with the whole address, once.
  const long = `${o}/${"long".repeat(60)}`;
  for (const [n, keys, opens] of [[1, ["Return"], []], [2, ["Escape"], []], [3, ["Tab", "Return"], [long]]]) {
    await stays(`a pressed link elsewhere (${n})`, `for (let i = 0; i < 5; i++) { ${link(long).replaceAll("const a", "var a")} }`, [], true);
    await until("the question", question);
    if (n === 1) shoot("question");
    const before = browsed().length;
    await answer(...keys);
    await until("the question gone", () => !question());
    await sleep(700);
    ok(JSON.stringify(browsed().slice(before)) === JSON.stringify(opens) && !question(), `the person is asked once; ${keys.join(" ")}: ${opens.length ? "it opens" : "nothing opens"}`);
  }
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
  const off = (n, from = 0) => ({ ...lost(), engines: Array.from({ length: n }, (_, i) => ({ id: `c${i + from}`, name: `Box ${i + from}`, state: "off", ok: false, answers: false })) });
  tell(off(3));
  await until("three lost", async () => (await shown("#engines")).includes("Box 2"));
  await evaluate(`document.getElementById("forget-all").click()`);
  ok((await shown("#forget-question")) === "Forget 3 engines that do not answer?", "to forget all that do not answer is asked first, with their number");
  tell(off(2));
  await until("another number", async () => !(await shown("#engines")).includes("Box 2"));
  ok(await evaluate(`return document.getElementById("forget-ask").hidden`), "another number closes the question");
  await evaluate(`document.getElementById("forget-all").click()`);
  tell(off(2, 1));
  await until("another two", async () => (await shown("#engines")).includes("Box 2"));
  ok(await evaluate(`return document.getElementById("forget-ask").hidden`), "and so do as many others");
  await evaluate(`document.getElementById("forget-all").click(); document.getElementById("forget-yes").click()`);
  await until("asked", () => cores().at(-1) === "fake core: forget c1 c2");
  ok(true, "a yes names the engines that were asked about to the core");
  // A press on what has just come under the pointer.
  tell({ ...off(2), engines: [engines[1], ...off(2, 1).engines] });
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
  shoot("after-held");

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
  failed.push(e.message);
  console.log(`FAIL ${e.message}`);
  console.log(`--- at ${await where().catch(String)}: ${JSON.stringify(await call("POST", `/session/${id}/execute/sync`, { script: "return [document.title, document.body.innerText.slice(0, 400), typeof window.__show]", args: [] }, 5000).catch(String))}`);
  console.log(`--- said: ${log.slice(-8).join(" | ").slice(0, 900)}`);
} finally {
  await finish();
}
console.log(failed.length === 0 ? "live: all passed" : `live: ${failed.length} failed`);
process.exit(failed.length === 0 ? 0 : 1);
