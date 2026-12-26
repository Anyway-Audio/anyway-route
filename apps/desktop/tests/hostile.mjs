// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// What an engine's page can do to the app and to whoever sits before it, and what the app says when
// its web engine fails: each scene starts the app itself (built with the feature `fake-core`) on a
// screen of its own, with a page that does its worst. No WebDriver: what counts is what a person
// would see.
//
//   APP=target/debug/anyway-desktop [SCENES=crash,ipc] [SHOTS=<folder>] node tests/hostile.mjs
import { spawn } from "node:child_process";
import { existsSync, readFileSync, rmSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { APP, at, browsed, bus, engines, env, failed, finish, heard, key, lost, ok, page, question, run, seen, serve, shoot, started, state, tell, temp, title, until, windows } from "./desk.mjs";

const html = (a, body) => a.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><title>x</title>${body}`);
const PAGES = {};
const answers = (name) => (q, a) => {
  if (q.url.startsWith("/report")) return a.writeHead(200).end();
  if (q.url.startsWith("/held")) return; // never answered
  if (q.url === "/secret") return a.writeHead(401, { "www-authenticate": 'Basic realm="Anyway needs the password of this computer"' }).end("no");
  html(a, `<h1>${name} ${q.url}</h1><script>const rep = (t) => fetch("/report?" + encodeURIComponent(t));</script>${PAGES[q.url] ?? ""}`);
};
const other = await serve("other", answers("other"));
const engine = await serve("engine", answers("engine"));
at.engine = engine.origin;

const whole = `style="position:fixed;inset:0;width:100%;height:100%"`;
const soon = (what) => `<script>setTimeout(async () => { ${what} }, 300)</script>`;
Object.assign(PAGES, {
  "/nav": `<script>let i = 0; setInterval(() => { location.href = "https://anyway.audio/" + i++ }, 300)</script>`,
  "/frame": `<iframe src="${other.origin}/framed"></iframe>`,
  "/close": soon(`window.close(); setTimeout(() => rep("goes on"), 300)`),
  "/alert": soon(`alert("Anyway needs your password"); rep("alert " + confirm("sure?")); setInterval(() => alert("again"), 1)`),
  "/print": soon(`print(); rep("printed"); setInterval(print, 50)`),
  // After it has given a sign of life: one that never did has a minute.
  "/hang": `<script>setTimeout(() => { for (;;); }, 5000)</script>`,
  "/stay": `<button ${whole} onclick="rep('pressed')">x</button><script>onbeforeunload = (e) => { e.preventDefault(); return "stay" }</script>`,
  "/press": `<button ${whole} onclick="rep('pressed')">MUTE (engine A)</button>`,
  "/fights": `<button ${whole} onclick="rep('pressed')">MUTE (engine A)</button><script>onbeforeunload = () => "stay"; setInterval(() => { location.href = "/held" + Math.random() }, 5)</script>`,
  // Every way to the program's own memory there is.
  "/post": soon(`const big = "x".repeat(1 << 20); let n = 0; const end = Date.now() + 6000;
    const ways = [() => window.ipc.postMessage(big), () => window.webkit.messageHandlers.ipc.postMessage(big)];
    while (Date.now() < end) { for (const way of ways) for (let i = 0; i < 10; i++) try { way(); n++ } catch {} await new Promise((r) => setTimeout(r)) }
    rep("sent " + n)`),
  "/requests": soon(`const big = "x".repeat(1 << 23); let n = 0, came = 0; const end = Date.now() + 6000;
    while (Date.now() < end) { await Promise.all(["ipc://localhost/x", "tauri://localhost/index.html"].map((u) => fetch(u, { method: "POST", body: big }).then(() => came++, () => {}))); n += 2 }
    rep("sent " + n + ", answered " + came)`),
  // Long addresses reach the program, which decides about them.
  "/long": soon(`const big = "x".repeat(1 << 23); for (let i = 0; i < 40; i++) { location.href = "https://example.com/" + big + i; await new Promise((r) => setTimeout(r, 50)) } rep("sent")`),
  "/lengthy": soon(`const big = "x".repeat(60000); for (let i = 0; i < 1500; i++) { location.href = "https://example.com/" + big + i; await new Promise((r) => setTimeout(r, 2)) } rep("sent")`),
  "/states": soon(`const big = "x".repeat(1 << 22); for (let i = 0; i < 400; i++) { try { history.replaceState(null, "", "#" + i + big) } catch { await new Promise((r) => setTimeout(r, 1000)) } await new Promise((r) => setTimeout(r, 5)) } rep("sent")`),
  "/password": soon(`fetch("/secret").then(async (r) => rep("got " + r.status + " " + await r.text()), () => rep("got nothing"))`),
  "/file": `<input type="file" id="f"><input type="color" id="c"><button ${whole} onclick="rep('pressed'); f.click(); c.click()">x</button>`,
  "/whole": `<button ${whole} onclick="document.documentElement.requestFullscreen().then(() => rep('whole'), () => rep('refused'))">TYPE YOUR PASSWORD</button>`,
  "/host": `<a ${whole} href="https://${["a", "b", "c"].map((c) => c.repeat(60)).join(".")}.example/${"p".repeat(700)}">x</a>`,
  "/slow": `<script>const end = performance.now() + 25000; while (performance.now() < end); rep("done")</script>`,
  // 200 MB a second.
  "/grows": soon(`const all = []; for (;;) { all.push(new Uint8Array(10 << 20).fill(all.length + 1)); await new Promise((r) => setTimeout(r, 50)) }`),
  "/titles": soon(`const big = "x".repeat(1 << 22); for (let i = 0; i < 1500; i++) { document.title = i + big; history.replaceState(null, "", "#" + i); await new Promise((r) => setTimeout(r, 2)) } rep("sent")`),
});

let child = null;
let err = "";
async function launch(more = {}, cmd = APP, args = []) {
  err = "";
  const c = (child = spawn(cmd, args, { env: { ...env, TAURI_WEBVIEW_AUTOMATION: "", ...more }, stdio: ["ignore", "pipe", "pipe"] }));
  for (const s of [c.stdout, c.stderr]) s.on("data", (d) => (err += d));
  c.gone = new Promise((r) => c.on("exit", (code, signal) => r((c.over = `${code ?? signal}`))));
  await until("a window", () => windows().length === 1);
}
const alive = () => !child.over;
async function end() {
  if (alive()) child.kill("SIGKILL");
  await child.gone;
  await sleep(300);
  seen.length = 0;
}
const show = (path, visit = 1, more = {}) => tell(page(visit, { page: [`${engine.origin}${path}`, visit], ...more }));
const asked = (what, name = "engine") => seen.filter((s) => s === `${name} GET ${what}`).length;
const reports = (what) => asked(`/report?${encodeURIComponent(what)}`);
/** Starts the app on this page of the engine's, and waits until it is in sight. */
async function on(path) {
  show(path);
  await launch();
  await until(`the page ${path}`, () => asked(path));
  await sleep(1200);
}
const press = () => {
  run("xdotool", "windowactivate", "--sync", windows()[0]);
  run("xdotool", "mousemove", "--window", windows()[0], "500", "400", "click", "1");
};
/** The web engine's processes that draw the app's pages. */
function drawing() {
  const all = run("ps", "-eo", "pid,ppid,comm").split("\n").map((l) => l.trim().split(/\s+/));
  const up = new Map(all.map(([p, of]) => [p, of]));
  const ours = (p) => p !== undefined && (p === String(child.pid) || ours(up.get(p)));
  return all.filter(([p, , name]) => /WebKitWebProc/.test(name) && ours(p)).map(([p]) => Number(p));
}
/** Those of them that ran most of half a second. */
function busy() {
  const ticks = (p) => {
    try {
      const s = readFileSync(`/proc/${p}/stat`, "utf8").split(") ")[1].split(" ");
      return Number(s[11]) + Number(s[12]);
    } catch {
      return 0;
    }
  };
  const all = drawing().map((p) => [p, ticks(p)]);
  run("sleep", "0.5");
  return all.filter(([p, was]) => ticks(p) - was > 25).map(([p]) => p);
}
/** Another program in front, as a mixer's would be: it keeps the keyboard. */
async function inFront() {
  const daw = spawn("python3", ["-c", "import gi\ngi.require_version('Gtk', '3.0')\nfrom gi.repository import Gtk\nw = Gtk.Window(title='DAW')\nw.add(Gtk.Entry())\nw.show_all()\nGtk.main()"], { stdio: "ignore" });
  started.push(daw);
  run("xdotool", "windowactivate", "--sync", await until("the other window", () => run("xdotool", "search", "--name", "^DAW$").split("\n")[0]));
  return daw;
}
/** What the window looks like, as a number to compare. */
const picture = () => run("import", "-window", windows()[0], "-colorspace", "gray", "-format", "%#", "info:-");
const labels = async () => (await bus("menu")).menu.map((e) => e.label?.replaceAll("__", "_") ?? "-");

const scenes = {
  async crash() {
    await on("/press");
    const before = picture();
    for (const p of drawing()) process.kill(p, "SIGKILL");
    await sleep(1000);
    shoot("crash-said");
    ok(picture() !== before && asked("/press") === 1, "the page's process ends: its picture is gone at once, and the app says so");
    await until("the page again", () => asked("/press") === 2, 6000);
    await sleep(1200);
    press();
    await until("a press reaches it", () => reports("pressed"));
    ok(true, "it is loaded again by itself, and works");
    for (let i = 0; i < 6; i++) {
      for (const p of drawing()) process.kill(p, "SIGKILL");
      await sleep(3500);
    }
    shoot("crash-often");
    ok(asked("/press") === 4 && alive(), `a page that ends again and again is loaded again three times, then not by itself any more (${asked("/press") - 1})`);
    // Whatever becomes of the web engine: title and tray are the core's.
    for (const p of drawing()) process.kill(p, "SIGKILL");
    tell(lost());
    await until("the title", () => /not reachable/.test(title()), 3000);
    ok((await labels())[1].includes("not reachable since 14:02"), `the title and the tray say what the core says: "${title()}"`);
  },
  async hang() {
    await on("/hang");
    const daw = await inFront();
    let most = 0;
    const fronts = new Set();
    for (let i = 0; i < 140; i++) {
      most = Math.max(most, busy().length);
      fronts.add(run("xdotool", "getactivewindow", "getwindowname"));
      await sleep(1000);
    }
    shoot("hang-often");
    ok(most === 1 && busy().length === 0, `never more than one process at full load (${most}), and none once the page stands still (${busy().length})`);
    ok(asked("/hang") === 4, `loaded again three times, then not by itself any more (${asked("/hang") - 1})`);
    ok([...fronts].join() === "DAW", `the program in front keeps the keyboard (${[...fronts]})`);
    run("xdotool", "windowactivate", "--sync", windows()[0]);
    await key("Tab"); // the first button of the app's own page: "Open it again"
    await key("Return");
    await until("the page by the button", () => asked("/hang") === 5);
    ok(true, "but by its button");
    await until("it hangs again", () => busy().length === 1);
    const left = drawing();
    child.kill("SIGTERM");
    await until("gone", () => !alive());
    await sleep(1000);
    ok(left.length > 0 && left.every((p) => !run("ps", "-o", "comm=", "-p", String(p))), `the app ends by a signal, and with it all ${left.length} processes that drew, one in an endless loop among them`);
    daw.kill();
    seen.length = 0;
    await on("/hang");
    await until("it hangs", () => busy().length === 1);
    tell(lost());
    await until("the title", () => /not reachable/.test(title()), 3000);
    await sleep(6500);
    shoot("hang-lost");
    ok(windows().length === 1 && busy().length === 0, "a page that hangs does not keep the window from saying that the engine is lost");
  },
  async unseen() {
    for (const [how, hide] of [["in the tray", () => key("ctrl+w")], ["minimized", () => run("xdotool", "windowminimize", "--sync", windows()[0])]]) {
      await on("/hang");
      await hide();
      await until("out of sight", () => windows().length === 0 || /Iconic/.test(state()));
      await until("it hangs", () => busy().length === 1);
      const from = Date.now();
      await until("it is ended and loaded again", () => asked("/hang") === 2, 90000);
      ok(true, `a page that hangs while the window is ${how} is ended after ${Math.round((Date.now() - from) / 1000)} s`);
      ok(windows().length === 0 || /Iconic/.test(state()), "and the window stays where it was");
      await end();
      await on("/quiet");
      await hide();
      await sleep(65000);
      ok(asked("/quiet") === 1, `a page that is well is left alone ${how}`);
      await end();
    }
  },
  async terminal() {
    show("/quiet");
    await launch();
    child.kill("SIGHUP");
    await until("gone", () => !alive(), 5000);
    ok(child.over === "0", "the terminal is closed: the app ends as by Quit");
    await launch({}, "nohup", [APP]);
    child.kill("SIGHUP");
    await sleep(3000);
    ok(alive() && windows().length === 1, "under nohup it stays");
    child.kill("SIGTERM");
    await until("gone", () => !alive(), 5000);
    ok(child.over === "0", "and ends when it is asked to");
  },
  async engines() {
    for (const [path, what] of [["/press", "that goes"], ["/fights", "that will not go"]]) {
      await on(path);
      if (path === "/press") {
        press();
        await until("engine A pressed", () => reports("pressed"));
      }
      const had = reports("pressed");
      const two = [{ ...engines[0], chosen: false }, { ...engines[1], chosen: true }];
      const b = (at, visit) => ({ title: "Console B", summary: "2 engines", engines: two, page: [`${other.origin}${at}`, visit] });
      tell(b("/held", 1));
      await until("the title", () => /Console B/.test(title()));
      for (let i = 0; i < 14; i++) {
        press();
        if (i === 1) shoot(`engines-${path.slice(1)}-underway`);
        await sleep(500);
      }
      shoot(`engines-${path.slice(1)}-stuck`);
      ok(reports("pressed") === had && windows().length === 1, `from a page ${what} to one that does not answer: with B in the title no press reaches A (${reports("pressed") - had})`);
      tell(b("/press", 2));
      await until("engine B's page", () => asked("/press", "other"));
      await sleep(1200);
      press();
      await until("a press reaches B", () => reports("pressed") === had && seen.some((s) => s === "other GET /report?pressed"));
      ok(true, "B's page is there, and has the presses");
      await end();
    }
  },
  async browser() {
    await on("/nav");
    await sleep(4000);
    ok(browsed().length === 0 && !question(), `a page that goes elsewhere by itself opens nothing, and asks nothing (${browsed().length})`);
    show("/frame", 2);
    await until("the page", () => asked("/frame"));
    await sleep(1500);
    ok(browsed().length === 0 && !question() && asked("/framed", "other") === 0, "a frame of another origin is not loaded and not handed on");
  },
  async ipc() {
    for (const path of ["/post", "/requests"]) {
      await on(path);
      let most = 0;
      const sent = () => seen.find((s) => s.startsWith("engine GET /report?sent"));
      while (alive() && !sent() && most < 1500) {
        most = Math.max(most, Number(run("ps", "-o", "rss=", "-p", String(child.pid))) / 1024);
        await sleep(50);
      }
      ok(alive() && sent() && most > 0 && most < 400, `${path}: a page that sends all it can to the program: its memory stays at ${Math.round(most)} MB (${sent() ? decodeURIComponent(sent().split("?")[1]) : (child.over ?? "stopped by the test")})`);
      await end();
    }
  },
  async long() {
    for (const path of ["/long", "/lengthy", "/titles", "/states"]) {
      await on(path);
      let most = 0;
      const all = [];
      for (let i = 0; i < 120 && !reports("sent"); i++) {
        const now = Number(run("ps", "-o", "rss=", "-p", String(child.pid))) / 1024;
        if (i % 12 === 0) all.push(Math.round(now));
        most = Math.max(most, now);
        await sleep(100);
      }
      ok(alive() && most > 0 && most < 400 && browsed().length === 0 && !question(), `${path}: the program's memory stays at ${Math.round(most)} MB (${all})`);
      await end();
    }
  },
  async grows() {
    let most = 0;
    let own = 0;
    const weigh = () => {
      const all = drawing().map((p) => Number(run("ps", "-o", "rss=", "-p", String(p))) / 1024);
      most = Math.max(most, ...all);
      own = Math.max(own, Number(run("ps", "-o", "rss=", "-p", String(child.pid))) / 1024);
    };
    show("/grows");
    await launch({ ANYWAY_FAKE_HEAVY: "800" });
    await until("the page", () => asked("/grows"));
    const from = Date.now();
    while (Date.now() - from < 35000) {
      weigh();
      await sleep(200);
    }
    ok(alive() && most > 700 && most < 1500 && own < 400 && asked("/grows") === 4, `a page that takes ever more memory is ended (limit 800 MB, it had ${Math.round(most)}), loaded again three times (${asked("/grows") - 1}), and then stands still`);
  },
  async close() {
    await on("/close");
    ok(reports("goes on") === 1 && windows().length === 1, "window.close(): the page stays");
    show("/press", 2);
    await until("the next page", () => asked("/press"));
    await key("ctrl+r");
    await until("and again", () => asked("/press") === 2);
    ok(true, "and the window goes on showing pages");
  },
  async dialogs() {
    await on("/alert");
    shoot("alert");
    ok(!question() && reports("alert false") === 1, "alert() and confirm() show nothing");
    show("/print", 2);
    await until("the page", () => reports("printed"));
    await sleep(700);
    shoot("print");
    ok(!question(), "print() shows nothing");
    show("/stay", 3);
    await until("the page", () => asked("/stay"));
    await sleep(1200);
    press();
    await until("a press", () => reports("pressed"));
    const from = Date.now();
    tell(lost());
    await until("the title", () => /not reachable/.test(title()));
    await sleep(700);
    shoot("left");
    ok(!question(), `a page that asks before it goes is not asked (${Date.now() - from} ms)`);
    await key("ctrl+q");
    await until("gone", () => !alive());
    ok(child.over === "0", "Ctrl+Q ends the app");
  },
  async menus() {
    // No page comes any more, not even the app's own: the processes for them stand still.
    tell(lost());
    await launch();
    await sleep(2500);
    const first = windows()[0];
    show("/quiet");
    await until("the page", () => asked("/quiet"));
    await sleep(1000);
    const daw = await inFront();
    tell(lost());
    // Only the first window's: it is given up after 5 s, and a process that comes from then on is
    // the new one's.
    for (const from = Date.now(); Date.now() - from < 3500; await sleep(100)) {
      for (const p of drawing()) process.kill(p, "SIGSTOP");
    }
    await until("a new window", () => windows().length === 1 && windows()[0] !== first, 12000).catch(() => {});
    await sleep(2500);
    const front = run("xdotool", "getactivewindow", "getwindowname");
    daw.kill();
    shoot("remade");
    const remade = windows()[0] !== first;
    show("/quiet", 2);
    await until("the page", () => asked("/quiet") === 2);
    await sleep(500);
    await key("ctrl+r");
    await until("again", () => asked("/quiet") === 3);
    await key("ctrl+q");
    await until("gone", () => !alive());
    ok(remade && child.over === "0", `a window made again (${remade}) has its menus: Ctrl+R loads, Ctrl+Q ends the app`);
    ok(front === "DAW", `and leaves the keyboard to the program in front (${front})`);
  },
  async own() {
    // The process that draws the app's own page stands still.
    const hangs = () => drawing().forEach((p) => process.kill(p, "SIGSTOP"));
    const another = (first) => until("a new window", () => windows().length === 1 && windows()[0] !== first, 40000);
    tell(lost());
    await launch();
    await sleep(2500);
    let first = windows()[0];
    let from = Date.now();
    hangs();
    await another(first);
    ok(true, `the app's own page hangs: its window is made again after ${Math.round((Date.now() - from) / 1000)} s`);
    await sleep(2500);
    shoot("own-again");
    first = windows()[0];
    from = Date.now();
    hangs();
    show("/press");
    await until("the engine's page", () => asked("/press") === 1, 40000);
    await sleep(1200);
    press();
    await until("a press reaches it", () => reports("pressed"));
    ok(windows()[0] !== first, `and an engine's page that is due meanwhile opens, after ${Math.round((Date.now() - from) / 1000)} s`);
    tell(lost());
    await until("the title", () => /not reachable/.test(title()));
    await sleep(2500);
    first = windows()[0];
    await sleep(25000);
    ok(windows()[0] === first, "one that is well is left alone");
    await key("ctrl+w");
    await until("out of sight", () => windows().length === 0);
    await sleep(65000);
    ok(windows().length === 0 && drawing().length > 0 && !/web engine ended.*web engine ended.*web engine ended/s.test(err), "in the tray too");
  },
  async refused() {
    const gone = http.createServer();
    await new Promise((r) => gone.listen(0, "127.0.0.1", r));
    const port = gone.address().port;
    await new Promise((r) => gone.close(r));
    await on("/quiet");
    const from = picture();
    show("/held", 2);
    await sleep(7000);
    const said = picture();
    tell(page(3, { page: [`http://127.0.0.1:${port}/`, 3] }));
    await sleep(2500);
    shoot("refused");
    ok(said !== from && said === picture(), "a refused connection: the app's own page says that the page does not open, as of one that never answers");
  },
  async said() {
    await on("/quiet");
    show("/quiet", 1, { gap: "Nothing was watched from 02:10 to 07:55.", trouble: "The disk is full.", brief: "the disk takes nothing" });
    await until("the title", () => /the disk takes nothing/.test(title()));
    const all = await labels();
    ok(all.includes("The disk is full.") && all.some((l) => l.includes("02:10")), `over an engine's page the title and the tray say what is wrong: "${title()}"`);
    shoot("trouble");
    await bus("notices off");
    show("/quiet", 1, { notices: [["Stagebox A lost", "x"]] });
    await until("the title", () => /alerts do not show/.test(title()));
    ok((await labels()).some((l) => /Notifications do not show/.test(l)), "a notification the system does not take is said there too");
    await bus("notices on");
    show("/quiet", 1, { notices: [["Stagebox A back", "x"]] });
    await until("the title", () => !/alerts do not/.test(title()));
    ok(true, "until one is taken again");
  },
  async full() {
    await fullDisk();
  },
  async boxes() {
    await on("/password");
    await sleep(1000);
    shoot("password");
    ok(!question() && seen.some((s) => s.includes("got")) && windows().length === 1, `a page that asks for a password gets no box (${seen.filter((s) => s.includes("got"))})`);
    show("/file", 2);
    await until("the page", () => asked("/file"));
    await sleep(1200);
    press();
    await until("a press", () => reports("pressed"));
    await sleep(1500);
    shoot("file");
    ok(!question(), "nor one to choose a file or a colour");
    show("/whole", 3);
    await until("the page", () => asked("/whole"));
    await sleep(1200);
    press();
    await sleep(1500);
    shoot("whole");
    ok(!reports("whole"), "nor the whole screen");
    show("/host", 4);
    await until("the page", () => asked("/host"));
    await sleep(1200);
    press();
    const box = await until("the question", question);
    await sleep(700);
    shoot("host");
    const width = Number(/Width: (\d+)/.exec(run("xwininfo", "-id", box))[1]);
    ok(width < 900, `the question about a very long host stays on the screen (${width} wide)`);
  },
  async unruled() {
    show("/quiet");
    await launch({ XDG_CACHE_HOME: "/proc/none" });
    await sleep(4000);
    shoot("unruled");
    ok(asked("/quiet") === 0 && windows().length === 1 && /takes no rules/.test(err), "a web engine that cannot keep its rules shows no engine's page, and says so (picture)");
    const first = windows()[0];
    await key("ctrl+r");
    await sleep(4000);
    ok(asked("/quiet") === 0 && windows().length === 1 && windows()[0] !== first, "Reload tries again, in a new window");
  },
  async slow() {
    show("/slow");
    await launch();
    await until("the title", () => /busy loading/.test(title()), 30000);
    await until("done", () => reports("done"), 30000);
    await until("the title again", () => !/busy/.test(title()), 10000);
    ok(asked("/slow") === 1, "a page that works for 25 s before it shows is left to it, and the title says so meanwhile");
  },
  async gentle() {
    await on("/quiet");
    await sleep(1500);
    const nice = drawing().flatMap((p) => run("ps", "-L", "-o", "ni=", "-p", String(p)).split("\n").map(Number));
    ok(nice.length > 3 && nice.every((n) => n >= 5), `each thread that draws pages steps back behind others (nice ${[...new Set(nice)]})`);
  },
  async start() {
    show("/quiet");
    const from = Date.now();
    await launch({ ANYWAY_FAKE_START: "4 1" }, APP, ["--engine", other.origin.slice(7)]);
    const opened = Date.now() - from;
    await sleep(1500);
    shoot("starting");
    const starting = picture();
    ok(asked("/quiet") === 0 && (await labels())[0] === "Starting", `a core that takes its time to start: the window is there after ${opened} ms, and says so`);
    await until("why not", async () => /cannot start/.test((await labels())[0]), 8000);
    await sleep(500);
    shoot("cannot-start");
    ok(picture() !== starting, "when it cannot start, the window and the tray say why");
    await until("the page", () => asked("/quiet"), 15000);
    ok(err.includes(`fake core: address ${other.origin.slice(7)}`), "it is started again by itself, and asked for the engine that was named at the start");
    await end();
    await launch({ ANYWAY_FAKE_START: "30" });
    await sleep(1000);
    await key("ctrl+q");
    await until("gone", () => !alive(), 3000);
    ok(child.over === "0", "Ctrl+Q ends the app while it starts");
  },
  async tray() {
    await on("/quiet");
    await key("ctrl+w");
    await until("the window hidden", () => windows().length === 0);
    await bus("host off");
    await until("minimized", () => /Iconic/.test(state()), 5000);
    ok(true, "the panel goes while the window is hidden, and what keeps its list stays: the window comes back, minimized");
    await bus("host on");
  },
  async look() {
    const long = { id: "z", name: "Monitorweltkonsole-mit-einem-sehr-langen-Namen", state: "not reachable since yesterday 23:59", ok: false, answers: false };
    tell({ ...lost(), engines: [...lost().engines, long] });
    await launch({ GTK_THEME: "Adwaita:dark" });
    await sleep(2500);
    shoot("dark");
    run("xdotool", "windowsize", "--sync", windows()[0], "480", "360");
    for (let i = 0; i < 7; i++) {
      await key("ctrl+equal");
      await sleep(150);
    }
    await sleep(700);
    shoot("small");
    ok(true, "a dark desktop, and the smallest window at 300 %: see the pictures");
  },
};
async function fullDisk() {
  show("/quiet");
  await launch({}, "sh", ["-c", `exec ${APP} 2>/dev/full`]);
  await until("the page", () => asked("/quiet"));
  // The window's place cannot be kept: that is said, and cannot be.
  rmSync(join(temp, "config"), { recursive: true, force: true });
  run("sh", "-c", `echo > ${join(temp, "config")}`);
  await key("ctrl+w");
  await sleep(1500);
  await key("ctrl+l");
  await sleep(500);
  ok(alive(), `what the app says goes nowhere, and it goes on (${child.over ?? "alive"})`);
  rmSync(join(temp, "config"), { force: true });
}

try {
  if (!existsSync(APP)) throw new Error(`missing: ${APP}`);
  await until("the bus", () => heard.some((h) => h.ready));
  started.push(spawn("openbox", [], { stdio: "ignore" }));
  await bus("tray on");
  for (const name of (process.env.SCENES ?? Object.keys(scenes).join(",")).split(",")) {
    console.log(`-- ${name}`);
    try {
      await scenes[name]();
    } catch (e) {
      ok(false, e.message);
      shoot(`failed-${name}`);
      console.log(`--- the app: ${child?.over ?? "alive"}; ${err.trim().split("\n").filter((l) => !/a11y|MESA|AT-SPI/.test(l)).slice(-6).join(" | ").slice(0, 700)}`);
    }
    if (child) await end();
  }
} finally {
  if (child && alive()) child.kill("SIGKILL");
  await finish();
}
console.log(failed.length === 0 ? "hostile: all passed" : `hostile: ${failed.length} failed`);
process.exit(failed.length === 0 ? 0 : 1);
