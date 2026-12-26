// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore
// By hand only (taken from try/desktop-mac): what an engine's page can do to the app, on a hosted Mac. The app
// is a test build (fake-core) in its bundle, started by its program so that it has its environment.
// Usage: node packaging/macos/try/shell.mjs Anyway.app PICTURES
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
const [app, shots] = process.argv.slice(2);
const bin = join(app, "Contents/MacOS/anyway-desktop");
mkdirSync(shots, { recursive: true });
const temp = mkdtempSync(join(tmpdir(), "try-"));
const run = (c, ...a) => { const r = spawnSync(c, a, { encoding: "utf8", timeout: 15000 }); return `${r.stdout}${r.stderr}`.trim(); };
let n = 0;
const shot = (name) => run("screencapture", "-x", join(shots, `${String(n++).padStart(2, "0")}-${name}.png`));
const ok = (c, what) => console.log(`${c ? "ok  " : "FAIL"} ${what}`);
async function until(what, f, ms = 15000) { const e = Date.now() + ms; while (Date.now() < e) { if (await f()) return true; await sleep(200); } ok(false, `timed out: ${what}`); shot(`failed-${what.replace(/\W+/g, "-")}`); return false; }
const osa = (s) => run("osascript", "-e", s);
const ui = (s) => osa(`tell application "System Events" to tell process "anyway-desktop" to ${s}`);
const title = () => ui("get name of window 1");
const seen = [];
const P = {
  "/press": `<button style="position:fixed;inset:0;width:100%;height:100%;font-size:40px" onclick="rep('pressed')">MUTE</button>`,
  "/link": `<a style="position:fixed;inset:0;display:block;font-size:40px" href="https://example.com/${"long/".repeat(40)}">elsewhere</a>`,
  "/nav": `<script>let i=0;setInterval(()=>{location.href="https://anyway.audio/"+i++},300)</script>`,
  "/close": `<script>setTimeout(()=>{window.close();alert("x");rep("goes on "+confirm("y"));print();rep("printed")},300)</script>`,
  "/well": `<script>let t=0;setInterval(()=>rep("tick "+(++t)),5000);document.addEventListener("visibilitychange",()=>rep("vis "+document.visibilityState))</script>`,
  "/hang": `<script>setTimeout(()=>{for(;;);},5000)</script>`,
  "/secret-page": `<script>setTimeout(()=>fetch("/secret").then(async r=>rep("got "+r.status),()=>rep("got nothing")),300)</script>`,
  "/file": `<input type=file id=f><button style="position:fixed;inset:0;width:100%;height:100%" onclick="rep('file');f.click()">FILE</button>`,
  "/whole": `<button style="position:fixed;inset:0;width:100%;height:100%" onclick="document.documentElement.requestFullscreen().then(()=>rep('whole'),()=>rep('refused'))">WHOLE</button>`,
  "/states": `<script>setTimeout(async()=>{const big="x".repeat(1<<22);for(let i=0;i<300;i++){try{history.replaceState(null,"","#"+i+big)}catch{await new Promise(r=>setTimeout(r,1000))}await new Promise(r=>setTimeout(r,5))}rep("states over")},300)</script>`,
  "/ipc": `<script>setTimeout(async()=>{const big="x".repeat(1<<20);let n=0,all=[];const end=Date.now()+5000;const ways=[()=>window.ipc.postMessage(big),()=>window.webkit.messageHandlers.ipc.postMessage(big),()=>all.push(fetch("ipc://localhost/x",{method:"POST",body:big.repeat(8)}).catch(()=>{})),()=>all.push(fetch("tauri://localhost/index.html",{method:"POST",body:big.repeat(8)}).catch(()=>{}))];while(Date.now()<end){for(const w of ways)for(let i=0;i<10;i++)try{w();n++}catch{}await Promise.all(all.splice(0));await new Promise(r=>setTimeout(r))}rep("sent "+n)},300)</script>`,
};
const serve = (name) => new Promise((res) => { const s = http.createServer((q, a) => { seen.push(`${name} ${q.url}`); if (q.url.startsWith("/held")) return; if (q.url.startsWith("/rep")) return a.end(); if (q.url === "/secret") return a.writeHead(401, { "www-authenticate": 'Basic realm="Anyway needs your password"' }).end("no"); a.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><h1>${name} ${q.url}</h1><script>const rep=(t)=>fetch("/rep?"+encodeURIComponent(t))</script>${P[q.url] ?? ""}`); }); s.listen(0, "127.0.0.1", () => res(`http://127.0.0.1:${s.address().port}`)); });
const A = await serve("A"), B = await serve("B");
const script = join(temp, "core.json");
const tell = (s) => { writeFileSync(script + ".n", JSON.stringify(s)); renameSync(script + ".n", script); };
const engines = (b) => [{ id: "a", name: "Stagebox A", state: "ok", ok: true, answers: true, chosen: !b }, { id: "b", name: "Console B", state: "ok", ok: true, answers: true, chosen: b }];
const show = (path, visit, more = {}) => tell({ title: "Stagebox A", summary: "2 engines, all well", engines: engines(false), page: [A + path, visit], ...more });
const count = (s) => seen.filter((x) => x === s).length;
let child;
const env = { ...process.env, ANYWAY_FAKE_CORE: script };
const outFile = join(temp, "out.txt");
const said = () => existsSync(outFile) ? readFileSync(outFile, "utf8") : "";
const launch = () => { console.log("   open:", run("open", "--env", `ANYWAY_FAKE_CORE=${script}`, "--stdout", outFile, "--stderr", outFile, "-a", app)); child = { get pid() { return run("pgrep", "-x", "anyway-desktop").split("\n")[0]; }, get over() { return this.pid ? undefined : "gone"; }, kill() { run("kill", this.pid); } }; };
/** A real click, by a system event. */
const click = (x, y) => run("osascript", "-l", "JavaScript", "-e", `ObjC.import("CoreGraphics"); const p = $.CGPointMake(${x}, ${y}); for (const t of [$.kCGEventMouseMoved, $.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) { $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent(null, t, p, $.kCGMouseButtonLeft)); delay(0.1) } "clicked"`);
const sheet = () => ui("get name of every button of sheet 1 of window 1") + " | " + ui("get value of every static text of sheet 1 of window 1").slice(0, 400);
const press = () => { const [x, y, w, h] = ui("get {position, size} of window 1").split(",").map(Number); console.log("   press:", osa(`tell application "System Events" to click at {${Math.round(x + w / 2)}, ${Math.round(y + h / 2)}}`).slice(0, 120)); };
const drawing = () => run("pgrep", "-f", "com.apple.WebKit.WebContent").split("\n").filter(Boolean);

osa(`tell application "System Events" to tell appearance preferences to set dark mode to true`);
show("/press", 1); launch();
await until("first page", () => count("A /press"));
await sleep(3000); shot("first-start");
console.log("   the sheet:", ui("get name of every button of sheet 1 of window 1"), "|", ui("get value of every static text of sheet 1 of window 1"));
console.log("   ", ui(`click button "Continue" of sheet 1 of window 1`)); await sleep(3000); shot("system-question");
for (const t of [5000, 8000]) { await sleep(t); shot("system-question-later"); }
console.log("   who shows windows:", osa(`tell application "System Events" to get name of every process whose (count of windows) > 0`)); console.log("   notes:", said().trim());
const bar = ui("get name of every menu bar item of menu bar 1"); ok(/Anyway, File, Edit, Engine, View, Window, Help/.test(bar), `the app's own menu bar: ${bar}`); console.log("   Engine:", ui(`get name of every menu item of menu 1 of menu bar item "Engine" of menu bar 1`));
ui(`click (first menu item of menu 1 of menu bar item "Engine" of menu bar 1 whose name starts with "All engines")`); await sleep(1500); shot("engines-list"); show("/quiet", 90); osa(`tell application "System Events" to keystroke "r" using command down`); ok(await until("Cmd+R", () => count("A /quiet") > 0), "Cmd+R loads the page"); show("/press", 91); await sleep(2500);
press(); await sleep(700); ok(count("A /rep?pressed") > 0, "a press reaches the page");
const info = () => drawing().map((i) => run("ps", "-o", "pid=,nice=,pcpu=", "-p", i).replace(/\s+/g, " ").trim()).join(" | "); const busy = () => drawing().filter((i) => Number(run("ps", "-o", "pcpu=", "-p", i)) > 50);
console.log("   web processes (pid nice cpu):", info());
{ click(400, 300); await sleep(500); show("/secret-page", 100); await until("password page", () => seen.some((x) => x.startsWith("A /rep?got"))); await sleep(700); shot("password"); ok(/execution error/.test(ui("get name of sheet 1 of window 1")), "no box for a password: " + seen.filter((x) => x.startsWith("A /rep?got")));
  show("/file", 101); await until("file page", () => count("A /file")); await sleep(1000); { const [x, y] = ui("get position of window 1").split(",").map(Number); click(x + 300, y + 300); } await sleep(2000); shot("file"); ok(count("A /rep?file") > 0 && !/Open/.test(ui("get name of every window")), "no box for a file: " + ui("get name of every window"));
  show("/whole", 102); await until("whole page", () => count("A /whole")); await sleep(1000); { const [x, y] = ui("get position of window 1").split(",").map(Number); click(x + 300, y + 300); } await sleep(2000); shot("whole"); ok(count("A /rep?whole") === 0, "no full screen: " + seen.filter((x) => /whole|refused/.test(x)));
  show("/states", 103); await until("states page", () => count("A /states")); let m = 0; for (let i = 0; i < 100; i++) { m = Math.max(m, Number(run("ps", "-o", "rss=", "-p", String(child.pid))) / 1024); await sleep(100); } ok(m < 700, `addresses of 4 MB by history.replaceState: at most ${Math.round(m)} MB, loaded ${count("A /states")} times; every second after: ${await (async () => { const all = []; for (let i = 0; i < 12; i++) { all.push(Math.round(Number(run("ps", "-o", "rss=", "-p", String(child.pid))) / 1024)); await sleep(1000); } return all; })()}`); shot("states"); console.log("   notes:", said().trim());
  const from = count("A /press"); show("/press", 104); await until("back", () => count("A /press") > from); await sleep(1500); }
const p = drawing(); let loads = count("A /press"); for (const i of p) run("kill", "-9", i);
await sleep(1000); shot("web-process-ended"); await until("loaded again", () => count("A /press") > loads); await sleep(1000);
let had = count("A /rep?pressed"); press(); await sleep(700); ok(count("A /rep?pressed") > had, "loaded again after its process ended, and works");
had = count("A /rep?pressed");
const b = (path, v) => tell({ title: "Console B", summary: "2 engines", engines: engines(true), page: [B + path, v] });
b("/held", 1); await sleep(600); shot("on-the-way-to-B"); console.log("   title:", title());
for (let i = 0; i < 6; i++) { press(); await sleep(800); }
shot("B-does-not-open"); ok(count("A /rep?pressed") === had, "on the way to B no press reaches A");
b("/press", 2); await until("B", () => count("B /press")); await sleep(1000); press(); await sleep(700); ok(count("B /rep?pressed") > 0 && count("A /rep?pressed") === had, "B is there and has the presses");
show("/link", 3); await until("link page", () => count("A /link")); await sleep(1000); press(); await sleep(1500); shot("question-by-accessibility"); console.log("   the question:", sheet());
console.log("   ", ui(`click button "Do not open" of sheet 1 of window 1`)); await sleep(700);
press(); await sleep(1000); ok(/execution error/.test(ui("get name of sheet 1 of window 1")), "a press not known for one asks once a minute");
{ const [x, y] = ui("get position of window 1").split(",").map(Number); console.log("   ", click(x + 60, y + 60)); await sleep(1500); shot("question-by-mouse"); console.log("   the question:", sheet()); console.log("   ", ui(`click button "Do not open" of sheet 1 of window 1`)); await sleep(700); }
show("/nav", 4); await until("nav page", () => count("A /nav")); await sleep(3000); ok(!run("pgrep", "-x", "Safari") && !/sheet/.test(ui("get sheets of window 1")), "a page that goes elsewhere by itself opens and asks nothing");
show("/well", 11); await until("well page", () => count("A /well")); await sleep(1500);
{ const loads = count("A /well"); const ticks = () => seen.filter((x) => x.startsWith("A /rep?tick")).length; const t0 = ticks();
  console.log("   well page: loads", loads, "ticks", t0, "web processes", info());
  ui(`set value of attribute "AXMinimized" of window 1 to true`); await sleep(2000); shot("well-minimised");
  for (let i = 1; i <= 5; i++) { await sleep(30000); console.log(`   minimised ${i * 30} s: loads ${count("A /well")} ticks ${ticks() - t0} visibility ${seen.filter((x) => x.startsWith("A /rep?vis")).slice(-1)} title: ${title()} | ${info()}`); }
  ui(`set value of attribute "AXMinimized" of window 1 to false`); await sleep(2000); shot("well-back-from-minimised"); console.log("   back: title", title());
  osa(`tell application "System Events" to set visible of process "anyway-desktop" to false`); await sleep(2000);
  for (let i = 1; i <= 5; i++) { await sleep(30000); console.log(`   hidden ${i * 30} s: loads ${count("A /well")} ticks ${ticks() - t0} visibility ${seen.filter((x) => x.startsWith("A /rep?vis")).slice(-1)} | ${info()}`); }
  osa(`tell application "System Events" to set visible of process "anyway-desktop" to true`); await sleep(3000); shot("well-back-from-hidden"); console.log("   back: title", title(), "pid", child.pid);
  ok(count("A /well") === loads && child.over === undefined && !/stopped|stands still|did not answer/i.test(title()), `a well page hidden or minimised for 5 minutes (twice): loaded ${count("A /well")} times (was ${loads}), app ${child.over ?? "alive"}, title "${title()}", ticks ${ticks() - t0}`); }
show("/close", 5); await until("close page", () => seen.some((s) => s.startsWith("A /rep?printed"))); await sleep(700); shot("close-alert-print"); console.log("   ", seen.filter((s) => /goes%20on/.test(s)), title());
show("/ipc", 6); await until("ipc page", () => count("A /ipc")); let most = 0;
await until("ipc over", () => { most = Math.max(most, Number(run("ps", "-o", "rss=", "-p", String(child.pid))) / 1024); return most > 2000 || seen.some((s) => s.startsWith("A /rep?sent")); }, 40000);
ok(most < 500, `all a page can send to the program: its memory at most ${Math.round(most)} MB; ${seen.find((s) => s.startsWith("A /rep?sent"))}`);
show("/hang", 7); await until("hang page", () => count("A /hang")); { let most = 0; const t = Date.now(); while (Date.now() - t < 140000) { most = Math.max(most, busy().length); await sleep(1500); } shot("hang-stands-still"); await sleep(3000); ok(most <= 1 && busy().length === 0 && count("A /hang") === 4, `a page that hangs: at most ${most} process at full load, ${busy().length} at the end, loaded ${count("A /hang")} times; ${info()}`); }
osa(`tell application "System Events" to key code 48`); await sleep(400); shot("button"); osa(`tell application "System Events" to key code 49`); await sleep(9000); console.log("   after the button: loads", count("A /hang"), info());
show("/press", 8, { trouble: "The disk is full.", gap: "Nothing was watched from 02:10 to 07:55." }); await sleep(8000); console.log("   title:", title()); shot("trouble");
tell({ title: "A-very-long-name-of-an-engine-that-nobody-would-type-but-a-machine: not reachable", summary: "1 of 2 not reachable", problem: true, engines: [{ ...engines(false)[0], name: "A-very-long-name-of-an-engine-that-nobody", state: "does not answer since 18:37", ok: false, answers: false }, engines(false)[1]], say: ["A-very-long-name-of-an-engine-that-nobody-would-type-but-a-machine does not answer", "Since 18:37."], notices: [["Stagebox A does not answer", "Since 18:37."]] });
await sleep(4000); shot("lost-dark"); 
console.log("   sockets in /tmp:", run("sh", "-c", "ls /tmp | grep si.sock || echo none"), "; own:", run("sh", "-c", `ls -la "$HOME/Library/Application Support/audio.anyway.desktop"`));
const second = spawnSync(bin, ["--engine", "192.0.2.9:65000"], { env, encoding: "utf8", timeout: 15000 }); await sleep(1000);
ok(second.status === 0 && /address 192\.0\.2\.9:65000/.test(said()), `a second start ends (${second.status}) and gives its engine to the first`);
const quits = () => until("quit", () => child.over !== undefined, 6000);
console.log("   the app's menu:", ui(`click (first menu item of menu 1 of menu bar item 2 of menu bar 1 whose name starts with "Quit")`)); ok(await quits(), `Quit in the app's menu ends it (${child.over})`);
show("/hang", 9); { const was = count("A /hang"); launch(); await until("hang page at the next start", () => count("A /hang") > was); await sleep(9000); const left = drawing(); console.log("   hangs:", info()); ui(`click (first menu item of menu 1 of menu bar item 2 of menu bar 1 whose name starts with "Quit")`); await quits(); await sleep(3000); ok(left.every((i) => !run("ps", "-o", "comm=", "-p", i)), `quit while a page hangs: none of its ${left.length} processes is left`); }
show("/press", 10); launch(); await sleep(5000); shot("second-start");
const [ix, iy] = ui("get position of menu bar item 1 of menu bar 2").split(",").map(Number); console.log("   the icon at", ix, iy, click(ix + 12, iy + 12)); await sleep(1500); shot("tray-menu");
osa(`tell application "System Events" to keystroke "Quit"`); await sleep(500); shot("tray-menu-quit"); osa(`tell application "System Events" to key code 36`); ok(await quits(), `Quit in the menu bar icon's menu ends it (${child.over})`);
if (child.over === undefined) child.kill();
console.log("--- the app said:\n" + said().split("\n").slice(-25).join("\n"));
console.log(existsSync(script) ? "done" : "");
process.exit(0);
